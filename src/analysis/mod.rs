mod local;
mod provider;
mod transcribe;

use crate::{ApiError, AppState, Caption, OutputProfile, Segment, Timeline, TimelineStyle};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{id}/sources",
            get(list_sources).post(register_source),
        )
        .route("/api/sources/{id}/analyze", post(analyze_source))
        .route("/api/analysis-jobs/{id}", get(get_analysis_job))
        .route("/api/sources/{id}/candidates", get(list_candidates))
        .route("/api/candidates/{id}/use", post(use_candidate))
        .route("/api/sources/{id}/transcript", get(get_transcript))
        .route("/api/sources/{id}/preview", get(source_preview))
        .route("/api/local-media/roots", get(local_media_roots))
        .route("/api/local-media/{root_id}", get(local_media_folder))
        .route("/api/provider/openai", get(openai_status))
        .route("/api/provider/openai/check", post(check_openai))
}

#[derive(Serialize)]
struct LocalMediaRoot {
    id: String,
    label: String,
}
#[derive(Serialize)]
struct LocalMediaEntry {
    name: String,
    path: String,
}
#[derive(Serialize)]
struct LocalVideoEntry {
    name: String,
    path: String,
    size_bytes: u64,
}
#[derive(Serialize)]
struct LocalMediaFolder {
    current_path: String,
    directories: Vec<LocalMediaEntry>,
    videos: Vec<LocalVideoEntry>,
}
#[derive(Deserialize)]
struct FolderQuery {
    path: Option<String>,
}

async fn local_media_roots(
    State(s): State<AppState>,
) -> Result<Json<Vec<LocalMediaRoot>>, ApiError> {
    let inbox = s.workspace("inbox").canonicalize()?;
    let roots = crate::trusted_local_roots(&s);
    Ok(Json(
        roots
            .into_iter()
            .enumerate()
            .map(|(index, root)| {
                let label = if root == inbox {
                    "Workspace inbox".to_string()
                } else if std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(PathBuf::from)
                    .and_then(|home| home.join("Downloads").canonicalize().ok())
                    .as_ref()
                    == Some(&root)
                {
                    "Downloads".to_string()
                } else {
                    format!(
                        "Trusted folder: {}",
                        root.file_name().unwrap_or_default().to_string_lossy()
                    )
                };
                LocalMediaRoot {
                    id: format!("root-{index}"),
                    label,
                }
            })
            .collect(),
    ))
}

async fn local_media_folder(
    State(s): State<AppState>,
    Path(root_id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<FolderQuery>,
) -> Result<Json<LocalMediaFolder>, ApiError> {
    let index = root_id
        .strip_prefix("root-")
        .and_then(|value| value.parse::<usize>().ok())
        .ok_or_else(|| ApiError::bad("Unknown local media folder"))?;
    let roots = crate::trusted_local_roots(&s);
    let root = roots
        .get(index)
        .ok_or_else(|| ApiError::bad("Unknown local media folder"))?;
    let relative = query.path.unwrap_or_default();
    let relative_path = FsPath::new(&relative);
    if relative_path.is_absolute()
        || relative_path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(ApiError::bad("Folder path is outside the selected root"));
    }
    let directory = root.join(relative_path).canonicalize()?;
    if !directory.starts_with(root) || !directory.is_dir() {
        return Err(ApiError::bad("Folder path is outside the selected root"));
    }
    let mut directories = Vec::new();
    let mut videos = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(canonical) = path.canonicalize() else {
            continue;
        };
        if !canonical.starts_with(root) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if canonical.is_dir() {
            let rel = canonical.strip_prefix(root).unwrap_or(&canonical);
            directories.push(LocalMediaEntry {
                name,
                path: rel.to_string_lossy().to_string(),
            });
        } else if canonical.is_file() && crate::supported_extension(&name, true) {
            let size_bytes = fs::metadata(&canonical)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            videos.push(LocalVideoEntry {
                name,
                path: canonical.to_string_lossy().to_string(),
                size_bytes,
            });
        }
    }
    directories.sort_by_key(|a| a.name.to_lowercase());
    videos.sort_by_key(|a| a.name.to_lowercase());
    Ok(Json(LocalMediaFolder {
        current_path: relative,
        directories,
        videos,
    }))
}

#[derive(Deserialize)]
struct OpenAiCheckRequest {
    api_key: String,
    model: Option<String>,
    max_cost_usd: f64,
}
#[derive(Serialize)]
struct OpenAiStatus {
    configured: bool,
    model: Option<String>,
    max_cost_usd: Option<f64>,
}
async fn openai_status(State(s): State<AppState>) -> Result<Json<OpenAiStatus>, ApiError> {
    let config = s
        .openai_config
        .lock()
        .map_err(|_| ApiError::internal("Provider settings lock was poisoned"))?;
    let env_key_configured = std::env::var("OPENAI_API_KEY")
        .ok()
        .is_some_and(|value| !value.trim().is_empty());
    let model = config
        .as_ref()
        .map(|value| value.model.clone())
        .or_else(|| {
            std::env::var("OPENAI_MODEL")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .or_else(|| Some("gpt-6.2-sol".into()));
    let max_cost_usd = config.as_ref().map(|value| value.max_cost_usd).or_else(|| {
        std::env::var("YOUCASH_AI_MAX_COST_USD")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
    });
    let configured = config.is_some() || (env_key_configured && max_cost_usd.is_some());
    Ok(Json(OpenAiStatus {
        configured,
        model,
        max_cost_usd,
    }))
}
async fn check_openai(
    State(s): State<AppState>,
    Json(input): Json<OpenAiCheckRequest>,
) -> Result<Json<OpenAiStatus>, ApiError> {
    let key = input.api_key.trim();
    if key.is_empty() || key.len() > 512 {
        return Err(ApiError::bad("Paste a valid OpenAI API key"));
    }
    if !input.max_cost_usd.is_finite() || input.max_cost_usd <= 0.0 {
        return Err(ApiError::bad(
            "Set a positive maximum AI cost per analysis job",
        ));
    }
    let model = input.model.unwrap_or_else(|| "gpt-6.2-sol".into());
    if model.trim().is_empty() || model.len() > 100 {
        return Err(ApiError::bad("Enter a valid model name"));
    }
    let model = model.trim().to_owned();
    let key_for_check = key.to_string();
    let model_for_check = model.clone();
    tokio::task::spawn_blocking(move || {
        provider::test_openai_connection(&key_for_check, &model_for_check)
    })
    .await
    .map_err(|error| ApiError::internal(format!("Connection test worker stopped: {error}")))?
    .map_err(|error| ApiError::bad(error.to_string()))?;
    let mut config = s
        .openai_config
        .lock()
        .map_err(|_| ApiError::internal("Provider settings lock was poisoned"))?;
    *config = Some(crate::ProviderConfig {
        api_key: key.to_string(),
        model: model.clone(),
        max_cost_usd: input.max_cost_usd,
    });
    Ok(Json(OpenAiStatus {
        configured: true,
        model: Some(model),
        max_cost_usd: Some(input.max_cost_usd),
    }))
}

#[derive(Deserialize)]
struct RegisterSource {
    path: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: String,
    pub project_id: String,
    pub asset_id: String,
    pub file_name: String,
    pub duration_ms: i64,
    pub width: u32,
    pub height: u32,
    pub file_size: u64,
    pub created_at: String,
    pub analysis_job_id: Option<String>,
    pub analysis_state: Option<String>,
    pub analysis_error: Option<String>,
}
#[derive(Serialize)]
struct AnalysisJob {
    id: String,
    source_id: String,
    state: String,
    stage: String,
    mode: String,
    progress: f64,
    error: Option<String>,
    created_at: String,
    updated_at: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub source_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub score: f64,
    pub why_watch: String,
    pub hook: String,
    pub context_needed: String,
    pub status: String,
    pub provider: String,
    pub created_at: String,
}

fn allowed_source_path(s: &AppState, input: &str) -> Result<PathBuf, ApiError> {
    let path = FsPath::new(input).canonicalize()?;
    if !path.is_file() {
        return Err(ApiError::bad("Choose an existing local video file"));
    }
    let roots = crate::trusted_local_roots(s);
    if roots.iter().any(|root| path.starts_with(root)) {
        return Ok(path);
    }
    Err(ApiError::bad(
        "Source path must be inside workspace/inbox, Downloads, or a directory listed in YOUCASH_SOURCE_DIRS",
    ))
}

async fn register_source(
    State(s): State<AppState>,
    Path(project_id): Path<String>,
    Json(input): Json<RegisterSource>,
) -> Result<(StatusCode, Json<Source>), ApiError> {
    crate::ensure_project(&s, &project_id)?;
    let path = allowed_source_path(&s, &input.path)?;
    let file_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    if !crate::supported_extension(&file_name, true) {
        return Err(ApiError::bad(
            "Source video must be MP4, MOV, MKV, WebM, or M4V",
        ));
    }
    let media = crate::probe_media(&path, &file_name)?;
    if media.width == 0 || media.height == 0 {
        return Err(ApiError::bad("Source must contain a video stream"));
    }
    if !media.has_audio {
        return Err(ApiError::bad(
            "Source video must contain an audio track for transcription",
        ));
    }
    let metadata = fs::metadata(&path)?;
    let modified = metadata
        .modified()
        .unwrap_or(UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()?;
    if !probe.status.success() {
        return Err(ApiError::bad(
            "FFprobe could not inspect the selected source",
        ));
    }
    let probe_json = String::from_utf8(probe.stdout).map_err(|e| ApiError::bad(e.to_string()))?;
    let source_id = Uuid::new_v4().to_string();
    let db = s.db()?;
    db.execute("INSERT OR IGNORE INTO assets (id,project_id,file_name,path,duration,width,height,has_audio,source) VALUES (?1,?2,?3,?4,?5,?6,?7,1,'Registered long source; rights review required')",params![Uuid::new_v4().to_string(),project_id,file_name,path.to_string_lossy(),media.duration,media.width,media.height])?;
    let asset_id: String = db.query_row(
        "SELECT id FROM assets WHERE project_id=?1 AND path=?2",
        params![project_id, path.to_string_lossy()],
        |r| r.get(0),
    )?;
    db.execute("INSERT INTO sources (id,project_id,asset_id,path,file_name,duration_ms,width,height,file_size,modified_at,probe_json,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",params![source_id,project_id,asset_id,path.to_string_lossy(),file_name,(media.duration*1000.0).round() as i64,media.width,media.height,i64::try_from(metadata.len()).map_err(|_|ApiError::bad("Source file is too large to register"))?,modified,probe_json,crate::now()])?;
    let source = source_by_id(&db, &source_id)?;
    Ok((StatusCode::CREATED, Json(source)))
}

fn source_by_id(db: &rusqlite::Connection, id: &str) -> Result<Source, ApiError> {
    db.query_row("SELECT s.id,s.project_id,s.asset_id,s.file_name,s.duration_ms,s.width,s.height,s.file_size,s.created_at,(SELECT id FROM analysis_jobs j WHERE j.source_id=s.id ORDER BY created_at DESC,rowid DESC LIMIT 1),(SELECT state FROM analysis_jobs j WHERE j.source_id=s.id ORDER BY created_at DESC,rowid DESC LIMIT 1),(SELECT error FROM analysis_jobs j WHERE j.source_id=s.id ORDER BY created_at DESC,rowid DESC LIMIT 1) FROM sources s WHERE s.id=?1",[id],|r|Ok(Source{id:r.get(0)?,project_id:r.get(1)?,asset_id:r.get(2)?,file_name:r.get(3)?,duration_ms:r.get(4)?,width:r.get(5)?,height:r.get(6)?,file_size:r.get::<_,i64>(7)?.max(0) as u64,created_at:r.get(8)?,analysis_job_id:r.get(9)?,analysis_state:r.get(10)?,analysis_error:r.get(11)?})).optional()?.ok_or_else(||ApiError::not_found("Source not found"))
}
async fn list_sources(
    State(s): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<Source>>, ApiError> {
    crate::ensure_project(&s, &project_id)?;
    let ids: Vec<String> = {
        let db = s.db()?;
        let mut q =
            db.prepare("SELECT id FROM sources WHERE project_id=?1 ORDER BY created_at DESC")?;
        let rows = q.query_map([&project_id], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let db = s.db()?;
    Ok(Json(
        ids.iter()
            .map(|id| source_by_id(&db, id))
            .collect::<Result<Vec<_>, _>>()?,
    ))
}

#[derive(Deserialize)]
struct AnalyzeRequest {
    mode: Option<String>,
}

async fn analyze_source(
    State(s): State<AppState>,
    Path(source_id): Path<String>,
    input: Option<Json<AnalyzeRequest>>,
) -> Result<(StatusCode, Json<AnalysisJob>), ApiError> {
    // The free local mode is the default even when a paid provider is configured.
    let mode = input
        .and_then(|Json(request)| request.mode)
        .unwrap_or_else(|| "local".into());
    if !matches!(mode.as_str(), "local" | "openai") {
        return Err(ApiError::bad("Analysis mode must be local or openai"));
    }
    let job_id = {
        let mut db = s.db()?;
        let tx = db.transaction()?;
        let project_id: String = tx
            .query_row(
                "SELECT project_id FROM sources WHERE id=?1",
                [&source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| ApiError::not_found("Source not found"))?;
        let active: i64 = tx.query_row(
            "SELECT COUNT(*) FROM analysis_jobs WHERE project_id=?1 AND state IN ('queued','running')",
            [&project_id],
            |r| r.get(0),
        )?;
        if active > 0 {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "This project already has an active analysis job",
            ));
        }
        let old: Option<(String, String, String)> = tx.query_row(
            "SELECT id,state,ranking_mode FROM analysis_jobs WHERE source_id=?1 ORDER BY created_at DESC,rowid DESC LIMIT 1",
            [&source_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional()?;
        let job_id = match old {
            Some((id, state, old_mode))
                if (state == "awaiting_provider" || state == "failed") && old_mode == mode =>
            {
                tx.execute(
                    "UPDATE analysis_jobs SET state='queued',error=NULL,updated_at=?1 WHERE id=?2",
                    params![crate::now(), id],
                )?;
                id
            }
            _ => {
                let id = Uuid::new_v4().to_string();
                let now = crate::now();
                tx.execute(
                    "INSERT INTO analysis_jobs (id,project_id,source_id,state,stage,progress,created_at,updated_at,ranking_mode) VALUES (?1,?2,?3,'queued','queued',0,?4,?4,?5)",
                    params![id, project_id, source_id, now, mode],
                )?;
                id
            }
        };
        tx.commit()?;
        job_id
    };
    let job = analysis_job(&s, &job_id)?;
    schedule(s.clone(), job_id);
    Ok((StatusCode::ACCEPTED, Json(job)))
}

fn analysis_job(s: &AppState, id: &str) -> Result<AnalysisJob, ApiError> {
    s.db()?.query_row(
        "SELECT id,source_id,state,stage,ranking_mode,progress,error,created_at,updated_at FROM analysis_jobs WHERE id=?1",
        [id],
        |r| Ok(AnalysisJob {
            id: r.get(0)?,
            source_id: r.get(1)?,
            state: r.get(2)?,
            stage: r.get(3)?,
            mode: r.get(4)?,
            progress: r.get(5)?,
            error: r.get(6)?,
            created_at: r.get(7)?,
            updated_at: r.get(8)?,
        }),
    ).optional()?.ok_or_else(|| ApiError::not_found("Analysis job not found"))
}

async fn get_analysis_job(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<AnalysisJob>, ApiError> {
    Ok(Json(analysis_job(&s, &id)?))
}

async fn list_candidates(
    State(s): State<AppState>,
    Path(source_id): Path<String>,
) -> Result<Json<Vec<Candidate>>, ApiError> {
    let db = s.db()?;
    let mut q=db.prepare("SELECT id,source_id,start_ms,end_ms,score,why_watch,hook,context_needed,status,provider,created_at FROM candidates WHERE source_id=?1 AND analysis_job_id=(SELECT id FROM analysis_jobs WHERE source_id=?1 AND state='completed' ORDER BY created_at DESC,rowid DESC LIMIT 1) ORDER BY score DESC,start_ms")?;
    let rows = q
        .query_map([source_id], |r| {
            Ok(Candidate {
                id: r.get(0)?,
                source_id: r.get(1)?,
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
                score: r.get(4)?,
                why_watch: r.get(5)?,
                hook: r.get(6)?,
                context_needed: r.get(7)?,
                status: r.get(8)?,
                provider: r.get(9)?,
                created_at: r.get(10)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct UseCandidateRequest {
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    duration_seconds: Option<u32>,
}
#[derive(Deserialize)]
struct TimedWord {
    start_ms: i64,
    end_ms: i64,
    word: String,
}
async fn use_candidate(
    State(s): State<AppState>,
    Path(candidate_id): Path<String>,
    Json(input): Json<UseCandidateRequest>,
) -> Result<Json<Timeline>, ApiError> {
    let (project_id, source_id, asset_id, suggested_start, suggested_end, hook): (
        String,
        String,
        String,
        i64,
        i64,
        String,
    ) = s.db()?.query_row(
        "SELECT so.project_id,c.source_id,so.asset_id,c.start_ms,c.end_ms,c.hook FROM candidates c JOIN sources so ON so.id=c.source_id WHERE c.id=?1",
        [&candidate_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    ).optional()?.ok_or_else(|| ApiError::not_found("Candidate not found"))?;
    crate::ensure_no_active_job(&s, &project_id)?;
    let start_ms = input.start_ms.unwrap_or(suggested_start);
    let end_ms = input.end_ms.unwrap_or(suggested_end);
    if start_ms < suggested_start || end_ms > suggested_end || end_ms <= start_ms {
        return Err(ApiError::bad(
            "Edited candidate bounds must stay inside the suggested moment",
        ));
    }
    let max_duration = ((end_ms - start_ms) / 1000) as u32;
    let duration = input
        .duration_seconds
        .unwrap_or(max_duration)
        .min(max_duration);
    if !(20..=180).contains(&duration) {
        return Err(ApiError::bad(
            "Selected moment must provide at least 20 seconds for a Short",
        ));
    }
    let source_duration: i64 = s.db()?.query_row(
        "SELECT duration_ms FROM sources WHERE id=?1",
        [&source_id],
        |r| r.get(0),
    )?;
    if start_ms < 0 || end_ms > source_duration || start_ms + duration as i64 * 1000 > end_ms {
        return Err(ApiError::bad(
            "Candidate bounds exceed the source or chosen Short duration",
        ));
    }
    let clip_start = start_ms as f64 / 1000.0;
    let clip_end = clip_start + duration as f64;
    let clip_end_ms = start_ms + duration as i64 * 1000;
    let raw_captions: Vec<(i64, i64, String, Option<String>)> = {
        let db = s.db()?;
        let mut query = db.prepare(
            "SELECT start_ms,end_ms,text,words_json FROM transcript_segments WHERE source_id=?1 AND end_ms>?2 AND start_ms<?3 ORDER BY start_ms",
        )?;
        let rows = query.query_map(params![source_id, start_ms, clip_end_ms], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let mut word_cues: Vec<(i64, i64, String)> = Vec::new();
    for (caption_start, caption_end, text, words_json) in raw_captions {
        let words = words_json
            .as_deref()
            .and_then(|json| serde_json::from_str::<Vec<TimedWord>>(json).ok())
            .unwrap_or_default();
        if words.is_empty() {
            let words: Vec<&str> = text.split_whitespace().collect();
            let count = words.len() as i64;
            for (index, word) in words.iter().enumerate() {
                let span = caption_end - caption_start;
                let a = caption_start + span * index as i64 / count;
                let b = caption_start + span * (index as i64 + 1) / count;
                word_cues.push((a, b, (*word).to_owned()));
            }
        } else {
            word_cues.extend(words.into_iter().map(|word| {
                (word.start_ms, word.end_ms, word.word)
            }));
        }
    }
    let captions = caption_cues(word_cues, start_ms, clip_end_ms);
    let mut project = crate::load_project(&s, &project_id)?;
    project.target_duration = duration;
    let timeline = Timeline {
        version: 1,
        project_id: project_id.clone(),
        output: OutputProfile {
            width: 1080,
            height: 1920,
            fps: 30,
            duration_seconds: duration,
        },
        hook: if hook.trim().is_empty() {
            "POV: Watch this moment.".into()
        } else {
            hook.chars().take(100).collect()
        },
        segments: vec![Segment {
            asset_id,
            source_in: clip_start,
            source_out: clip_end,
            timeline_start: 0.0,
            timeline_end: duration as f64,
        }],
        captions,
        music_asset_id: None,
        style: TimelineStyle::default(),
    };
    crate::validate_timeline(&timeline, &project).map_err(ApiError::bad)?;
    let json = serde_json::to_string(&timeline).map_err(|e| ApiError::bad(e.to_string()))?;
    let db = s.db()?;
    db.execute("UPDATE projects SET target_duration=?1,timeline_json=?2,status='draft',render_path=NULL,approval_status=NULL,approval_note=NULL,updated_at=?3 WHERE id=?4",params![duration,json,crate::now(),project_id])?;
    db.execute("UPDATE candidates SET status=CASE WHEN id=?1 THEN 'selected' WHEN analysis_job_id=(SELECT analysis_job_id FROM candidates WHERE id=?1) AND status='selected' THEN 'proposed' ELSE status END WHERE source_id=?2",params![candidate_id,source_id])?;
    Ok(Json(timeline))
}
// Keep only words belonging to the chosen cut; overlay at most four words at a
// time and start a new caption after a pause. Timing without word-level data is
// an approximation that remains editable in the existing timeline.
fn caption_cues(
    mut words: Vec<(i64, i64, String)>,
    start_ms: i64,
    end_ms: i64,
) -> Vec<Caption> {
    words.retain(|(start, end, text)| {
        let midpoint = *start + (*end - *start) / 2;
        *end > *start
            && midpoint >= start_ms
            && midpoint < end_ms
            && !text.trim().is_empty()
    });
    words.sort_by_key(|word| (word.0, word.1));
    words.dedup();
    let mut captions: Vec<Caption> = Vec::new();
    let mut index = 0;
    let mut last_end = start_ms;
    while index < words.len() {
        let start = words[index].0.max(start_ms).max(last_end);
        let mut end = words[index].1.min(end_ms);
        let mut text: String = words[index].2.chars().take(180).collect();
        let mut next = index + 1;
        while next < words.len() && next < index + 4 {
            let (word_start, word_end, word_text) = &words[next];
            if *word_start > end + 1200
                || text.chars().count() + 1 + word_text.chars().count() > 180
            {
                break;
            }
            text.push(' ');
            text.push_str(word_text.trim());
            end = end.max((*word_end).min(end_ms));
            next += 1;
        }
        if end > start {
            captions.push(Caption {
                text: text.trim().to_owned(),
                start: (start - start_ms) as f64 / 1000.0,
                end: (end - start_ms) as f64 / 1000.0,
            });
            last_end = end;
        }
        index = next;
    }
    captions
}

#[cfg(test)]
mod caption_tests {
    use super::*;

    #[test]
    fn captions_stay_inside_the_cut_and_split_on_pauses() {
        let words = vec![
            (0, 600, "before".to_string()),
            (1100, 1400, "first".to_string()),
            (1400, 2000, "answer".to_string()),
            (4500, 5100, "later".to_string()),
            (6000, 7000, "after".to_string()),
        ];
        let captions = caption_cues(words, 1000, 5500);
        assert_eq!(captions.len(), 2);
        assert_eq!(captions[0].text, "first answer");
        assert_eq!(captions[1].text, "later");
        assert!(captions.iter().all(|cue| cue.start >= 0.0 && cue.end <= 4.5));
    }
}

#[derive(Deserialize)]
struct TranscriptPage {
    offset: Option<u32>,
    limit: Option<u32>,
}
#[derive(Serialize)]
struct TranscriptSegment {
    start_ms: i64,
    end_ms: i64,
    text: String,
}
async fn get_transcript(
    State(s): State<AppState>,
    Path(source_id): Path<String>,
    axum::extract::Query(page): axum::extract::Query<TranscriptPage>,
) -> Result<Json<Vec<TranscriptSegment>>, ApiError> {
    let offset = page.offset.unwrap_or(0);
    let limit = page.limit.unwrap_or(500).clamp(1, 1000);
    let db = s.db()?;
    let mut q=db.prepare("SELECT start_ms,end_ms,text FROM transcript_segments WHERE source_id=?1 ORDER BY start_ms LIMIT ?2 OFFSET ?3")?;
    let rows = q
        .query_map(params![source_id, limit, offset], |r| {
            Ok(TranscriptSegment {
                start_ms: r.get(0)?,
                end_ms: r.get(1)?,
                text: r.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(rows))
}

async fn source_preview(
    State(s): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let path: String = s
        .db()?
        .query_row("SELECT path FROM sources WHERE id=?1", [&id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| ApiError::not_found("Source not found"))?;
    let canonical = FsPath::new(&path).canonicalize()?;
    if !source_path_allowed(&s, &canonical)? {
        return Err(ApiError::bad(
            "Source path is outside configured media roots",
        ));
    }
    stream_media(canonical, headers).await
}

pub(crate) async fn stream_media(canonical: PathBuf, headers: HeaderMap) -> Result<Response, ApiError> {
    let size = fs::metadata(&canonical)?.len();
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (start, end, status) = parse_range(range, size)?;
    let length = end - start + 1;
    let mut file = tokio::fs::File::open(&canonical).await?;
    file.seek(SeekFrom::Start(start)).await?;
    let body = Body::from_stream(ReaderStream::new(file.take(length)));
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, crate::media_content_type(&canonical)?)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, length);
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    response
        .body(body)
        .map_err(|e| ApiError::internal(e.to_string()))
}
fn parse_range(range: Option<&str>, size: u64) -> Result<(u64, u64, StatusCode), ApiError> {
    if size == 0 {
        return Err(ApiError::bad("Source file is empty"));
    }
    let Some(value) = range else {
        return Ok((0, size - 1, StatusCode::OK));
    };
    let range = value
        .strip_prefix("bytes=")
        .ok_or_else(|| ApiError::bad("Invalid byte range"))?;
    let (start, end) = range
        .split_once('-')
        .ok_or_else(|| ApiError::bad("Invalid byte range"))?;
    let start = if start.is_empty() {
        0
    } else {
        start
            .parse::<u64>()
            .map_err(|_| ApiError::bad("Invalid byte range"))?
    };
    let end = if end.is_empty() {
        size - 1
    } else {
        end.parse::<u64>()
            .map_err(|_| ApiError::bad("Invalid byte range"))?
            .min(size - 1)
    };
    if start > end || start >= size {
        return Err(ApiError::bad("Byte range is outside the source file"));
    }
    Ok((start, end, StatusCode::PARTIAL_CONTENT))
}
fn source_path_allowed(s: &AppState, path: &FsPath) -> Result<bool, ApiError> {
    Ok(crate::trusted_local_roots(s)
        .iter()
        .any(|root| path.starts_with(root)))
}

pub fn resume_queued(s: AppState) {
    let ids: Vec<String> = {
        let Ok(db) = s.db() else { return };
        let Ok(mut q) =
            db.prepare("SELECT id FROM analysis_jobs WHERE state='queued' ORDER BY created_at")
        else {
            return;
        };
        let Ok(rows) = q.query_map([], |r| r.get(0)) else {
            return;
        };
        rows.filter_map(Result::ok).collect()
    };
    for id in ids {
        schedule(s.clone(), id);
    }
}
fn schedule(s: AppState, id: String) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move{let Ok(_permit)=s.analysis_slots.clone().acquire_owned().await else{return};let claim=s.clone();let job_id=id.clone();let claimed=tokio::task::spawn_blocking(move||claim.db().map(|db|db.execute("UPDATE analysis_jobs SET state='running',stage=CASE WHEN stage='queued' THEN 'transcribing' ELSE stage END,updated_at=?1 WHERE id=?2 AND state='queued'",params![crate::now(),job_id]).unwrap_or(0)>0).unwrap_or(false)).await.unwrap_or(false);if !claimed{return;}let worker=s.clone();let task_id=id.clone();let result=tokio::task::spawn_blocking(move||run_job(&worker,&task_id)).await;match result{Ok(Ok(WorkerOutcome::Complete))=>{let _=s.db().and_then(|db|db.execute("UPDATE analysis_jobs SET state='completed',stage='completed',progress=1,error=NULL,finished_at=?1,updated_at=?1 WHERE id=?2",params![crate::now(),id]).map_err(Into::into));},Ok(Ok(WorkerOutcome::AwaitingProvider(message)))=>{let _=s.db().and_then(|db|db.execute("UPDATE analysis_jobs SET state='awaiting_provider',stage='candidate_discovery',error=?1,updated_at=?2 WHERE id=?3",params![message,crate::now(),id]).map_err(Into::into));},Ok(Err(error))=>{let _=s.db().and_then(|db|db.execute("UPDATE analysis_jobs SET state='failed',error=?1,updated_at=?2,finished_at=?2 WHERE id=?3",params![error,crate::now(),id]).map_err(Into::into));},Err(error)=>{let _=s.db().and_then(|db|db.execute("UPDATE analysis_jobs SET state='failed',error=?1,updated_at=?2,finished_at=?2 WHERE id=?3",params![format!("Analysis worker stopped: {error}"),crate::now(),id]).map_err(Into::into));}}});
    }
}

enum WorkerOutcome {
    Complete,
    AwaitingProvider(String),
}
fn run_job(s: &AppState, job_id: &str) -> Result<WorkerOutcome, String> {
    let source: (String, String, i64, i64, String) = s.db().map_err(|e| e.to_string())?.query_row(
        "SELECT so.path,so.id,so.duration_ms,so.file_size,j.ranking_mode FROM sources so JOIN analysis_jobs j ON j.source_id=so.id WHERE j.id=?1",
        [job_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    ).map_err(|e| e.to_string())?;
    let path = FsPath::new(&source.0)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !source_path_allowed(s, &path).map_err(|e| e.to_string())? {
        return Err("Source path is no longer inside an allowed media root".into());
    }
    let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() != source.3 as u64 {
        return Err(
            "Source file changed after registration; register it again before analysis".into(),
        );
    }
    let free = available_space(&s.workspace(""));
    if free.is_some_and(|bytes| bytes < 1024 * 1024 * 1024) {
        return Err("At least 1 GB of free space is required to start analysis".into());
    }
    let job_dir = s.workspace("jobs").join(job_id);
    fs::create_dir_all(job_dir.join("chunks")).map_err(|e| e.to_string())?;
    update_stage(s, job_id, "transcribing", 0.0).map_err(|e| e.to_string())?;
    transcribe::transcribe_source(s, job_id, &source.1, &path, source.2, &job_dir)
        .map_err(|e| e.to_string())?;
    update_stage(s, job_id, "candidate_discovery", 0.9).map_err(|e| e.to_string())?;
    if source.4 == "local" {
        local::discover_candidates(s, job_id, &source.1)?;
        return Ok(WorkerOutcome::Complete);
    }
    if source.4 != "openai" {
        return Err("Unsupported analysis mode".into());
    }
    match provider::discover_candidates(s, job_id, &source.1, &job_dir) {
        Ok(()) => Ok(WorkerOutcome::Complete),
        Err(provider::ProviderError::NotConfigured) => Ok(WorkerOutcome::AwaitingProvider(
            "Transcript is ready. Select free local mode, or configure OpenAI and explicitly retry paid ranking."
                .into(),
        )),
        Err(error) => Err(error.to_string()),
    }
}
fn available_space(path: &FsPath) -> Option<u64> {
    let output = Command::new("df").args(["-Pk"]).arg(path).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().last()?;
    let available = line.split_whitespace().nth(3)?.parse::<u64>().ok()?;
    Some(available.saturating_mul(1024))
}
fn update_stage(s: &AppState, id: &str, stage: &str, progress: f64) -> rusqlite::Result<usize> {
    s.db.lock()
        .map_err(|_| rusqlite::Error::InvalidQuery)?
        .execute(
            "UPDATE analysis_jobs SET stage=?1,progress=?2,updated_at=?3 WHERE id=?4",
            params![stage, progress, crate::now(), id],
        )
}
