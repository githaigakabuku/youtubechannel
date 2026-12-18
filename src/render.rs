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

pub(crate) fn render_to_file(
    s: &AppState,
    p: &Project,
    t: &Timeline,
    out: &FsPath,
) -> Result<(), ApiError> {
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
        cmd.args([
            "-ss",
            &format!("{:.3}", seg.source_in),
            "-t",
            &format!("{:.3}", seg.source_out - seg.source_in),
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
        filters.push(format!("[{idx}:v:0]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,fps=30,setsar=1,trim=duration={dur:.3},setpts=PTS-STARTPTS[v{idx}]"));
        if *has_audio {
            filters.push(format!(
                "[{idx}:a:0]aresample=48000,atrim=duration={dur:.3},asetpts=PTS-STARTPTS,afade=t=in:st=0:d=0.06,afade=t=out:st={:.3}:d=0.06[a{idx}]",(dur-0.06).max(0.0)
            ));
        } else {
            filters.push(format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={dur:.3}[a{idx}]"
            ));
        }
        concat_inputs.push_str(&format!("[v{idx}][a{idx}]"));
    }
    filters.push(format!(
        "{concat_inputs}concat=n={video_count}:v=1:a=1[vcat][acat]"
    ));
    let hookfile = s
        .workspace("temp")
        .join(format!("{}-hook.txt", Uuid::new_v4()));
    fs::write(&hookfile, &t.hook)?;
    let mut vf=format!("[vcat]drawtext=textfile='{}':expansion=none:fontcolor=black:fontsize=76:line_spacing=10:box=1:boxcolor=white:boxborderw=20:x=(w-text_w)/2:y=h*0.12:enable='between(t,0,3)'[v0]",escape_filter_path(&hookfile));
    let mut prior = "v0".to_string();
    let caption_color = format!("0x{}", &t.style.caption_color[1..]);
    let caption_y = match t.style.caption_position.as_str() {
        "upper" => "h*0.38",
        "center" => "h*0.52",
        _ => "h*0.68",
    };
    for (i, cap) in t.captions.iter().enumerate() {
        let file = s
            .workspace("temp")
            .join(format!("{}-caption-{i}.txt", Uuid::new_v4()));
        fs::write(&file, &cap.text)?;
        temp_artifacts.0.push(file.clone());
        let next = format!("v{}", i + 1);
        let glow = format!("v{}glow", i + 1);
        vf.push_str(&format!(";[{prior}]drawtext=textfile='{}':expansion=none:fontcolor={caption_color}:fontsize={}:line_spacing=8:borderw=9:bordercolor=0xB44CFF@0.92:box=1:boxcolor=black@0.34:boxborderw=16:x=(w-text_w)/2:y={caption_y}:enable='between(t,{:.3},{:.3})'[{glow}];[{glow}]drawtext=textfile='{}':expansion=none:fontcolor={caption_color}:fontsize={}:line_spacing=8:borderw=2:bordercolor=0x00E5FF:box=1:boxcolor=black@0.34:boxborderw=16:x=(w-text_w)/2:y={caption_y}:enable='between(t,{:.3},{:.3})'[{next}]",escape_filter_path(&file),t.style.caption_size,cap.start,cap.end,escape_filter_path(&file),t.style.caption_size,cap.start,cap.end));
        prior = next;
    }
    let final_v = prior;
    let has_music = music.is_some();
    if has_music {
        let mi = video_count;
        filters.push(format!("[{mi}:a:0]volume=0.12,adelay=3000|3000,atrim=duration={},asetpts=PTS-STARTPTS,afade=t=in:st=3:d=0.4,afade=t=out:st={}:d=0.8[amusic]",t.output.duration_seconds,t.output.duration_seconds.saturating_sub(1).max(3)));
        filters
            .push("[acat][amusic]amix=inputs=2:duration=first:dropout_transition=2[aout]".into());
    } else {
        filters.push("[acat]anull[aout]".into());
    }
    filters.push(vf);
    let mut graph = filters.join(";");
    graph.push(';');
    graph.push_str(&format!("[{final_v}]null[vfinal]"));
    cmd.arg("-filter_complex")
        .arg(graph)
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
