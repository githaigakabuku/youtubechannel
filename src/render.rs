use crate::{
    allowed_asset_root, check_rights, escape_filter_path, ApiError, AppState, Project, Timeline,
};
use rusqlite::{params, OptionalExtension};
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
    process::Command,
};
use uuid::Uuid;

pub(crate) fn safe_stem(title: &str) -> String {
    let stem: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else if c.is_whitespace() || c == '-' || c == '_' {
                '-'
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim_matches('-').to_string();
    if stem.is_empty() {
        "short".into()
    } else {
        stem.chars().take(48).collect()
    }
}
struct SourceRecord {
    path: String,
    review: String,
    platforms: String,
    expiry: Option<String>,
    has_audio: bool,
    commercial_use_allowed: bool,
    width: u32,
    height: u32,
}

struct TempArtifacts(Vec<PathBuf>);
impl Drop for TempArtifacts {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

// Decode a small amount before the desired source start, then trim in the
// filter graph. Input seeks can land between frames; every clip is still
// explicitly trimmed and rebased rather than letting concat inherit source PTS.
fn source_seek(source_in: f64) -> f64 {
    (source_in.floor() - 2.0).max(0.0)
}

// Conservative display-width estimates rather than byte lengths. In particular,
// a CJK glyph or a long unbroken token must not run off the 1080px canvas.
fn glyph_em(c: char) -> f64 {
    match c {
        ' ' => 0.40,
        'm' | 'w' | 'M' | 'W' | '@' => 1.05,
        c if c.is_ascii_uppercase() => 0.9,
        c if c.is_ascii_alphanumeric() => 0.7,
        c if c.is_ascii_punctuation() => 0.65,
        _ => 1.15,
    }
}

fn text_width(text: &str) -> f64 {
    text.chars().map(glyph_em).sum()
}

fn wrap_text(text: &str, font_size: u32, safe_width: f64) -> Vec<String> {
    // A narrower maximum than the usable safe area leaves room for font
    // metrics, text borders, and the right-hand Shorts controls.
    let max_width = safe_width / f64::from(font_size);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut width = 0.0;
    for word in text.split_whitespace() {
        let word_width = text_width(word);
        if !line.is_empty() && width + glyph_em(' ') + word_width > max_width {
            lines.push(std::mem::take(&mut line));
            width = 0.0;
        }
        if !line.is_empty() {
            line.push(' ');
            width += glyph_em(' ');
        }
        // Even URLs, CJK text without spaces and other unbroken tokens wrap.
        for c in word.chars() {
            let w = glyph_em(c);
            if !line.is_empty() && width + w > max_width {
                lines.push(std::mem::take(&mut line));
                width = 0.0;
            }
            line.push(c);
            width += w;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn fit_text(text: &str, preferred_size: u32, min_size: u32, safe_width: f64) -> (u32, Vec<String>) {
    let mut size = preferred_size;
    loop {
        let lines = wrap_text(text, size, safe_width);
        if lines.len() <= 3 || size <= min_size {
            return (size, lines);
        }
        size = size.saturating_sub(4).max(min_size);
    }
}

#[derive(Debug)]
struct CaptionPage {
    start: f64,
    end: f64,
    text: String,
    font_size: u32,
}

fn caption_pages(t: &Timeline) -> Vec<CaptionPage> {
    let mut sorted = t.captions.clone();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));

    // Preserve words in simultaneous cues, but never draw two independently
    // positioned captions at once. A newer cue supersedes an older one.
    let mut cues: Vec<crate::Caption> = Vec::new();
    for cue in sorted {
        if let Some(last) = cues.last_mut() {
            if last.start == cue.start {
                if last.text != cue.text {
                    last.text.push(' ');
                    last.text.push_str(&cue.text);
                }
                last.end = last.end.max(cue.end);
                continue;
            }
        }
        cues.push(cue);
    }

    let mut pages = Vec::new();
    for (i, cue) in cues.iter().enumerate() {
        let end = cues
            .get(i + 1)
            .map_or(cue.end, |next| cue.end.min(next.start));
        if end <= cue.start {
            continue;
        }
        let size = t.style.caption_size;
        let (font_size, lines) = fit_text(&cue.text, size, (size * 3 / 4).max(32), safe_width(t));
        let chunks: Vec<&[String]> = lines.chunks(3).collect();
        let page_count = chunks.len();
        for (page_i, chunk) in chunks.into_iter().enumerate() {
            let start = cue.start + (end - cue.start) * page_i as f64 / page_count as f64;
            let page_end = if page_i + 1 == page_count {
                end
            } else {
                cue.start + (end - cue.start) * (page_i + 1) as f64 / page_count as f64
            };
            pages.push(CaptionPage {
                start,
                end: page_end,
                text: chunk.join("\n"),
                font_size,
            });
        }
    }
    pages
}

fn safe_width(t: &Timeline) -> f64 {
    if t.output.width > t.output.height { 1580.0 } else { 740.0 }
}

const CHAPTER_SECONDS: u32 = 120;

// Re-use the ordinary renderer in bounded batches. Source offsets and cue
// times are independently intersected and rebased to each chapter's clock.
fn chapter(t: &Timeline, start: u32, end: u32) -> Timeline {
    let (lo, hi) = (f64::from(start), f64::from(end));
    let mut part = t.clone();
    part.output.duration_seconds = end - start;
    if start != 0 { part.hook.clear(); }
    part.segments = t.segments.iter().filter_map(|s| {
        let a = s.timeline_start.max(lo);
        let b = s.timeline_end.min(hi);
        if b <= a { return None; }
        let mut clip = s.clone();
        clip.source_in = s.source_in + a - s.timeline_start;
        clip.source_out = (s.source_in + b - s.timeline_start).min(s.source_out);
        clip.timeline_start = a - lo;
        clip.timeline_end = b - lo;
        Some(clip)
    }).collect();
    // Normalize overlapping and simultaneous cues on the original clock
    // before intersecting, otherwise superseded subtitles could reappear
    // at a chapter boundary.
    let mut sorted = t.captions.clone();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut cues: Vec<crate::Caption> = Vec::new();
    for c in sorted {
        if let Some(last) = cues.last_mut() {
            if last.start == c.start {
                if last.text != c.text { last.text.push(' '); last.text.push_str(&c.text); }
                last.end = last.end.max(c.end);
                continue;
            }
        }
        cues.push(c);
    }
    for i in 0..cues.len().saturating_sub(1) {
        let next = cues[i + 1].start;
        cues[i].end = cues[i].end.min(next);
    }
    part.captions = cues.iter().filter_map(|c| {
        let a = c.start.max(lo);
        let b = c.end.min(hi);
        if b <= a { return None; }
        let mut cue = c.clone();
        cue.start = a - lo;
        cue.end = b - lo;
        Some(cue)
    }).collect();
    part
}

pub(crate) fn render_to_file(
    s: &AppState,
    p: &Project,
    t: &Timeline,
    out: &FsPath,
) -> Result<(), ApiError> {
    if t.output.width <= t.output.height || t.output.duration_seconds <= CHAPTER_SECONDS {
        return render_part(s, p, t, out);
    }
    // Unique job directory, never reused across edits. All chapters must pass
    // the existing source rights checks before the final master is produced.
    let dir = s.workspace("temp").join(format!("documentary-{}", Uuid::new_v4()));
    fs::create_dir(&dir)?;
    let result = (|| {
        let mut concat = String::new();
        let mut start = 0;
        while start < t.output.duration_seconds {
            let end = (start + CHAPTER_SECONDS).min(t.output.duration_seconds);
            let name = format!("chapter-{start:04}.mp4");
            render_part(s, p, &chapter(t, start, end), &dir.join(&name))?;
            concat.push_str(&format!("file '{name}'\n"));
            start = end;
        }
        fs::write(dir.join("chapters.txt"), concat)?;
        let result = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "1", "-i"])
            .arg(dir.join("chapters.txt"))
            .args(["-c", "copy", "-t"])
            .arg(t.output.duration_seconds.to_string())
            .args(["-movflags", "+faststart"])
            .arg(out)
            .output()?;
        if !result.status.success() {
            return Err(ApiError::internal(format!("Documentary assembly failed: {}", String::from_utf8_lossy(&result.stderr).chars().take(500).collect::<String>())));
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(dir);
    result
}

fn render_part(
    s: &AppState,
    p: &Project,
    t: &Timeline,
    out: &FsPath,
) -> Result<(), ApiError> {
    let (width, height) = (t.output.width, t.output.height);
    let landscape = width > height;
    let mut temp_artifacts = TempArtifacts(Vec::new());
    let mut sources = Vec::new();
    for seg in &t.segments {
        let row: Option<SourceRecord> = s
            .db()?
            .query_row(
                "SELECT a.path,a.review_status,a.allowed_platforms,a.expiry_date,a.has_audio,a.commercial_use_allowed,a.width,a.height FROM assets a WHERE a.id=?1 AND a.project_id=?2",
                params![seg.asset_id, p.id],
                |r| Ok(SourceRecord { path:r.get(0)?, review:r.get(1)?, platforms:r.get(2)?, expiry:r.get(3)?, has_audio:r.get::<_,i64>(4)? != 0, commercial_use_allowed:r.get::<_,i64>(5)? != 0, width:r.get(6)?, height:r.get(7)? }),
            )
            .optional()?;
        let asset = row.ok_or_else(|| ApiError::bad("Timeline references an unknown asset"))?;
        check_rights(
            &asset.review,
            &asset.platforms,
            asset.expiry.as_deref(),
            asset.commercial_use_allowed,
        )?;
        if asset.width == 0 || asset.height == 0 {
            return Err(ApiError::bad(
                "Audio-only assets cannot be used as video clips",
            ));
        }
        let canonical = FsPath::new(&asset.path).canonicalize()?;
        if !allowed_asset_root(s, &p.id, &canonical)? {
            return Err(ApiError::bad(
                "Asset path is outside its configured workspace folder",
            ));
        }
        sources.push((canonical, seg.clone(), asset.has_audio));
    }
    let music = if let Some(asset_id) = &t.music_asset_id {
        let row:Option<(String,String,String,Option<String>,bool)>=s.db()?.query_row("SELECT path,review_status,allowed_platforms,expiry_date,commercial_use_allowed FROM assets WHERE id=?1 AND project_id=?2",params![asset_id,p.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get::<_,i64>(4)?!=0))).optional()?;
        let (path, status, platforms, expiry, commercial) =
            row.ok_or_else(|| ApiError::bad("Music asset is missing"))?;
        check_rights(&status, &platforms, expiry.as_deref(), commercial)?;
        let canonical = FsPath::new(&path).canonicalize()?;
        if !allowed_asset_root(s, &p.id, &canonical)? {
            return Err(ApiError::bad(
                "Music path is outside its configured workspace folder",
            ));
        }
        Some(canonical)
    } else {
        None
    };
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    for (path, seg, _) in &sources {
        let seek = source_seek(seg.source_in);
        let duration = (seg.timeline_end - seg.timeline_start).min(seg.source_out - seg.source_in);
        cmd.args([
            "-ss",
            &format!("{seek:.6}"),
            "-t",
            &format!("{:.6}", seg.source_in - seek + duration + 0.10),
            "-i",
        ])
        .arg(path);
    }
    let video_count = sources.len();
    if let Some(m) = &music {
        cmd.args(["-stream_loop", "-1", "-i"]).arg(m);
    }
    let mut filters = Vec::new();
    let mut concat_inputs = String::new();
    for (idx, (_, seg, has_audio)) in sources.iter().enumerate() {
        let dur = seg.timeline_end - seg.timeline_start;
        let start = seg.source_in - source_seek(seg.source_in);
        let source_dur = (seg.source_out - seg.source_in).min(dur);
        filters.push(format!("[{idx}:v:0]setpts=PTS-STARTPTS,trim=start={start:.6}:duration={source_dur:.6},setpts=PTS-STARTPTS,scale={width}:{height}:force_original_aspect_ratio=increase,crop={width}:{height},fps=30,setsar=1,tpad=stop_mode=clone:stop_duration=0.1,trim=duration={dur:.6},setpts=PTS-STARTPTS[clip_v{idx}]"));
        if *has_audio {
            let fades = if landscape { String::new() } else { format!(",afade=t=in:st=0:d=0.06,afade=t=out:st={:.6}:d=0.06", (dur-0.06).max(0.0)) };
            filters.push(format!(
                "[{idx}:a:0]asetpts=PTS-STARTPTS,atrim=start={start:.6}:duration={source_dur:.6},asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_rates=48000:channel_layouts=stereo,apad=pad_dur={dur:.6},atrim=duration={dur:.6}{fades}[clip_a{idx}]"
            ));
        } else {
            filters.push(format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={dur:.6},asetpts=PTS-STARTPTS[clip_a{idx}]"
            ));
        }
        concat_inputs.push_str(&format!("[clip_v{idx}][clip_a{idx}]"));
    }
    filters.push(format!(
        "{concat_inputs}concat=n={video_count}:v=1:a=1[vcat][acat]"
    ));

    let mut prior = "vcat".to_string();
    if !t.hook.trim().is_empty() {
        let hookfile = s.workspace("temp").join(format!("{}-hook.txt", Uuid::new_v4()));
        let (hook_size, hook_lines) = fit_text(&t.hook, if landscape { 64 } else { 76 }, 32, safe_width(t));
        temp_artifacts.0.push(hookfile.clone());
        fs::write(&hookfile, hook_lines.join("\n"))?;
        filters.push(format!("[vcat]drawtext=textfile='{}':expansion=none:fontcolor=white:fontsize={hook_size}:line_spacing=10:borderw=4:bordercolor=black@0.85:x=max(80\\,(w-100-text_w)/2):y=max(100\\,h*0.15-text_h/2):enable='gte(t,0)*lt(t,3)'[overlay_hook]",escape_filter_path(&hookfile)));
        prior = "overlay_hook".to_string();
    }
    let caption_color = format!("0x{}", &t.style.caption_color[1..]);
    let caption_y = match (landscape, t.style.caption_position.as_str()) {
        (true, "upper") => "h*0.22-text_h/2",
        (true, "center") => "h*0.50-text_h/2",
        (true, _) => "h*0.82-text_h/2",
        (false, "upper") => "h*0.39-text_h/2",
        (false, "center") => "h*0.53-text_h/2",
        (false, _) => "h*0.68-text_h/2",
    };
    for (i, cap) in caption_pages(t).iter().enumerate() {
        let file = s
            .workspace("temp")
            .join(format!("{}-caption-{i}.txt", Uuid::new_v4()));
        temp_artifacts.0.push(file.clone());
        fs::write(&file, &cap.text)?;
        let next = format!("overlay_caption{i}");
        filters.push(format!("[{prior}]drawtext=textfile='{}':expansion=none:fontcolor={caption_color}:fontsize={}:line_spacing=10:borderw=3:bordercolor=black@0.9:box=1:boxcolor=black@0.48:boxborderw=16:x=max(80\\,(w-100-text_w)/2):y={caption_y}:enable='gte(t,{:.6})*lt(t,{:.6})'[{next}]",escape_filter_path(&file),cap.font_size,cap.start,cap.end));
        prior = next;
    }
    let final_v = prior;
    let has_music = music.is_some();
    if has_music {
        let mi = video_count;
        filters.push(format!("[{mi}:a:0]volume=0.16,atrim=duration={},afade=t=in:st=0:d=0.4,afade=t=out:st={}:d=0.8[amusic]",t.output.duration_seconds,t.output.duration_seconds.saturating_sub(1)));
        filters
            .push("[acat][amusic]amix=inputs=2:duration=first:dropout_transition=2[aout]".into());
    } else {
        filters.push("[acat]anull[aout]".into());
    }
    let mut graph = filters.join(";");
    graph.push(';');
    graph.push_str(&format!("[{final_v}]null[vfinal]"));
    let graph_file = s.workspace("temp").join(format!("{}-filters.txt", Uuid::new_v4()));
    fs::write(&graph_file, graph)?;
    temp_artifacts.0.push(graph_file.clone());
    cmd.arg("-filter_complex_script")
        .arg(graph_file)
        .args(["-map", "[vfinal]", "-map", "[aout]", "-t"])
        .arg(t.output.duration_seconds.to_string())
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
        ])
        .arg(out);
    let result = cmd.output()?;
    if !result.status.success() {
        let msg = String::from_utf8_lossy(&result.stderr);
        let mut error = ApiError::internal(format!(
            "FFmpeg failed: {}",
            msg.chars().take(500).collect::<String>()
        ));
        error.exit_status = result.status.code();
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod documentary_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chapter_preserves_source_offsets_and_rebases_crossing_cues() {
        let timeline: Timeline = serde_json::from_value(json!({
            "version": 1, "project_id": "p", "hook": "Opening only",
            "output": {"width": 1920, "height": 1080, "fps": 30, "duration_seconds": 3600},
            "segments": [
                {"asset_id":"a","source_in":30,"source_out":180,"timeline_start":0,"timeline_end":150},
                {"asset_id":"b","source_in":600,"source_out":4050,"timeline_start":150,"timeline_end":3600}
            ],
            "captions": [
                {"text":"earlier","start":100,"end":140},
                {"text":"crossing","start":115,"end":125},
                {"text":"later","start":150,"end":155}
            ],
            "music_asset_id": null
        })).unwrap();
        let second = chapter(&timeline, 120, 240);
        assert_eq!(second.output.duration_seconds, 120);
        assert!(second.hook.is_empty());
        assert_eq!(second.segments[0].source_in, 150.0);
        assert_eq!(second.segments[0].timeline_end, 30.0);
        assert_eq!(second.segments[1].source_in, 600.0);
        assert_eq!(second.segments[1].source_out, 690.0);
        assert_eq!(second.captions.len(), 2);
        assert_eq!(second.captions[0].text, "crossing");
        assert_eq!(second.captions[0].start, 0.0);
        assert_eq!(second.captions[0].end, 5.0);
        assert_eq!(second.captions[1].start, 30.0);
        assert_eq!(chapter(&timeline, 3480, 3600).segments[0].source_out, 4050.0);
    }
}
