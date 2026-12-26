use super::update_stage;
use crate::AppState;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, process::Command};

const CHUNK_MS: i64 = 10 * 60 * 1000;
const OVERLAP_MS: i64 = 2 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TranscriptSegment {
    start_ms: i64,
    end_ms: i64,
    text: String,
    words_json: Option<String>,
}
#[derive(Deserialize)]
struct WhisperOutput {
    #[serde(default)]
    segments: Vec<WhisperSegment>,
}
#[derive(Deserialize)]
struct WhisperSegment {
    start: f64,
    end: f64,
    text: String,
    words: Option<Vec<serde_json::Value>>,
}

pub(super) fn transcribe_source(
    s: &AppState,
    job_id: &str,
    source_id: &str,
    path: &Path,
    duration_ms: i64,
    job_dir: &Path,
) -> Result<(), String> {
    if duration_ms <= 0 {
        return Err("Source has no valid duration".into());
    }
    let chunks = ((duration_ms + CHUNK_MS - 1) / CHUNK_MS) as u32;
    // Cached transcripts are enough for re-ranking, even if Whisper is no
    // longer installed. Only incomplete chunks need the model or CLI.
    let cached: u32 = s.db().map_err(|e| e.to_string())?.query_row(
        "SELECT COUNT(*) FROM transcription_chunks WHERE source_id=?1 AND chunk_index>=0 AND chunk_index<?2",
        params![source_id, chunks],
        |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if cached == chunks {
        return Ok(());
    }
    let model = std::env::var("YOUCASH_WHISPER_MODEL").unwrap_or_else(|_| "base".into());
    let whisper_bin = std::env::var("YOUCASH_WHISPER_BIN").unwrap_or_else(|_| "whisper".into());
    let model_dir = std::env::var_os("WHISPER_MODEL_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| std::path::PathBuf::from(home).join(".cache/whisper"))
        })
        .ok_or("Set WHISPER_MODEL_DIR to the cached Whisper model folder")?;
    if !model_dir.join(format!("{model}.pt")).exists() {
        return Err(format!("Whisper model `{model}` is not cached at {}; install/cache the model while online before running offline",model_dir.display()));
    }
    for index in 0..chunks {
        let exists:bool=s.db().map_err(|e|e.to_string())?.query_row("SELECT EXISTS(SELECT 1 FROM transcription_chunks WHERE source_id=?1 AND chunk_index=?2)",params![source_id,index],|r|r.get(0)).map_err(|e|e.to_string())?;
        if exists {
            continue;
        }
        let core_start = index as i64 * CHUNK_MS;
        let core_end = (core_start + CHUNK_MS).min(duration_ms);
        let extract_start = (core_start - OVERLAP_MS).max(0);
        let extract_end = (core_end + OVERLAP_MS).min(duration_ms);
        let audio = job_dir.join("chunks").join(format!("audio-{index:04}.wav"));
        let output = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
            .arg(format!("{:.3}", extract_start as f64 / 1000.0))
            .arg("-i")
            .arg(path)
            .args(["-t"])
            .arg(format!(
                "{:.3}",
                (extract_end - extract_start) as f64 / 1000.0
            ))
            .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
            .arg(&audio)
            .output()
            .map_err(|e| format!("Could not start FFmpeg audio extraction: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "FFmpeg audio chunk {} failed: {}",
                index + 1,
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(400)
                    .collect::<String>()
            ));
        }
        let whisper_output = Command::new(&whisper_bin)
            .arg(&audio)
            .args(["--model", &model, "--model_dir"])
            .arg(&model_dir)
            .args(["--device", "cpu", "--output_dir"])
            .arg(audio.parent().unwrap_or(job_dir))
            .args([
                "--output_format",
                "json",
                "--word_timestamps",
                "--fp16",
                "False",
                "--threads",
                "4",
                "--verbose",
                "False",
            ])
            .output()
            .map_err(|e| format!("Could not start local Whisper (`{whisper_bin}`): {e}"))?;
        if !whisper_output.status.success() {
            let _ = fs::remove_file(&audio);
            return Err(format!(
                "Whisper chunk {} failed: {}",
                index + 1,
                String::from_utf8_lossy(&whisper_output.stderr)
                    .chars()
                    .take(500)
                    .collect::<String>()
            ));
        }
        let json_path = audio.with_extension("json");
        let bytes = fs::read(&json_path)
            .map_err(|e| format!("Whisper did not create its JSON transcript: {e}"))?;
        let raw: WhisperOutput = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Whisper returned invalid JSON: {e}"))?;
        let mut segments = Vec::new();
        for item in raw.segments {
            if !item.start.is_finite() || !item.end.is_finite() || item.end <= item.start {
                continue;
            }
            let start = extract_start + (item.start * 1000.0).round() as i64;
            let end = extract_start + (item.end * 1000.0).round() as i64;
            let midpoint = start + (end - start) / 2;
            if midpoint < core_start || midpoint >= core_end && index + 1 < chunks {
                continue;
            }
            let text = item.text.trim().to_string();
            if text.is_empty() {
                continue;
            }
            segments.push(TranscriptSegment {
                start_ms: start.max(0),
                end_ms: end.min(duration_ms),
                text,
                words_json: item
                    .words
                    .map(|words| normalized_words_json(words, extract_start)),
            });
        }
        let packed = serde_json::to_string(&segments).map_err(|e| e.to_string())?;
        let mut db = s.db().map_err(|e| e.to_string())?;
        let tx = db.transaction().map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO transcription_chunks (source_id,chunk_index,start_ms,end_ms,segments_json,completed_at) VALUES (?1,?2,?3,?4,?5,?6)",params![source_id,index,core_start,core_end,packed,crate::now()]).map_err(|e|e.to_string())?;
        for segment in &segments {
            tx.execute("INSERT OR IGNORE INTO transcript_segments (source_id,start_ms,end_ms,text,words_json) VALUES (?1,?2,?3,?4,?5)",params![source_id,segment.start_ms,segment.end_ms,segment.text,segment.words_json]).map_err(|e|e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        drop(db);
        let _ = fs::remove_file(&audio);
        let _ = fs::remove_file(&json_path);
        update_stage(
            s,
            job_id,
            "transcribing",
            ((index + 1) as f64 / chunks as f64) * 0.85,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn normalized_words_json(words: Vec<serde_json::Value>, offset_ms: i64) -> String {
    let normalized: Vec<serde_json::Value> = words
        .into_iter()
        .filter_map(|word| {
            let start = word.get("start")?.as_f64()?;
            let end = word.get("end")?.as_f64()?;
            let text = word.get("word")?.as_str()?.trim();
            if !start.is_finite() || !end.is_finite() || end <= start || text.is_empty() {
                return None;
            }
            Some(serde_json::json!({
                "start_ms": offset_ms + (start * 1000.0).round() as i64,
                "end_ms": offset_ms + (end * 1000.0).round() as i64,
                "word": text,
            }))
        })
        .collect();
    serde_json::to_string(&normalized).unwrap_or_else(|_| "[]".into())
}
