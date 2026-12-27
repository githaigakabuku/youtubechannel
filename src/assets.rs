use crate::{ensure_project, now, valid_date, ApiError, AppState, Timeline};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use http_body::Body as HttpBody;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path as FsPath, PathBuf},
    process::Command,
};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub project_id: String,
    pub file_name: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub has_audio: bool,
    pub source: String,
    pub rights_basis: String,
    pub allowed_platforms: Vec<String>,
    pub commercial_use_allowed: bool,
    pub attribution_required: bool,
    pub permission_evidence: String,
    pub expiry_date: Option<String>,
    pub review_status: String,
}
#[derive(Deserialize)]
pub struct RightsUpdate {
    pub source: String,
    pub rights_basis: String,
    pub allowed_platforms: Vec<String>,
    pub commercial_use_allowed: bool,
    pub attribution_required: bool,
    pub permission_evidence: String,
    pub expiry_date: Option<String>,
    pub review_status: String,
}
const MAX_MEDIA_UPLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MEDIA_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "m4v", "mp3", "wav", "m4a", "aac",
];
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "mkv", "webm", "m4v"];

#[derive(Debug)]
pub(crate) struct MediaInfo {
    pub(crate) duration: f64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) has_audio: bool,
}
pub(crate) fn probe_media(path: &FsPath, file_name: &str) -> Result<MediaInfo, ApiError> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,width,height",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|_| ApiError::internal("FFprobe is unavailable; install FFmpeg and FFprobe"))?;
    if !output.status.success() {
        return Err(ApiError::bad(format!(
            "FFprobe could not inspect `{file_name}`. Check that it is a valid media file."
        )));
    }
    let meta: ProbeOutput = serde_json::from_slice(&output.stdout).map_err(|_| {
        ApiError::bad(format!(
            "FFprobe returned invalid metadata for `{file_name}`"
        ))
    })?;
    let duration = meta
        .format
        .and_then(|f| f.duration)
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| ApiError::bad(format!("`{file_name}` has no valid media duration")))?;
    let video = meta
        .streams
        .iter()
        .find(|x| x.codec_type.as_deref() == Some("video"));
    let (width, height) = video
        .map(|v| (v.width.unwrap_or(0), v.height.unwrap_or(0)))
        .unwrap_or((0, 0));
    let has_audio = meta
        .streams
        .iter()
        .any(|x| x.codec_type.as_deref() == Some("audio"));
    if video.is_none() && !has_audio {
        return Err(ApiError::bad(format!(
            "`{file_name}` contains no supported audio or video stream"
        )));
    }
    Ok(MediaInfo {
        duration,
        width,
        height,
        has_audio,
    })
}
pub(crate) fn supported_extension(name: &str, video_only: bool) -> bool {
    let ext = FsPath::new(name)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if video_only {
        VIDEO_EXTENSIONS.contains(&ext.as_str())
    } else {
        MEDIA_EXTENSIONS.contains(&ext.as_str())
    }
}
fn safe_upload_name(name: &str) -> String {
    let base = FsPath::new(name)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    cleaned.trim_matches('.').chars().take(100).collect()
}
#[derive(Deserialize)]
pub(crate) struct UploadQuery {
    filename: String,
}
async fn save_upload(
    body: Body,
    filename: &str,
    destination: &FsPath,
    video_only: bool,
) -> Result<(PathBuf, String), ApiError> {
    let original = safe_upload_name(filename);
    if original.is_empty() || !supported_extension(&original, video_only) {
        return Err(ApiError::bad(if video_only {
            "Style references must be video files"
        } else {
            "Choose a supported video or audio file"
        }));
    }
    tokio::fs::create_dir_all(destination).await?;
    let storage = destination.join(format!("{}-{original}", Uuid::new_v4()));
    let mut body = Box::pin(body);
    let mut file = tokio::fs::File::create(&storage).await?;
    let mut total = 0_u64;
    loop {
        let frame = std::future::poll_fn(|cx| body.as_mut().poll_frame(cx)).await;
        let Some(frame) = frame else { break };
        let frame = match frame {
            Ok(frame) => frame,
            Err(_) => {
                drop(file);
                let _ = tokio::fs::remove_file(&storage).await;
                return Err(ApiError::bad("Upload ended unexpectedly"));
            }
        };
        if let Ok(chunk) = frame.into_data() {
            total = total.saturating_add(chunk.len() as u64);
            if total > MAX_MEDIA_UPLOAD_BYTES {
                drop(file);
                let _ = tokio::fs::remove_file(&storage).await;
                return Err(ApiError::bad("Media uploads are limited to 512 MB"));
            }
            if let Err(error) = file.write_all(&chunk).await {
                drop(file);
                let _ = tokio::fs::remove_file(&storage).await;
                return Err(error.into());
            }
        }
    }
    file.flush().await?;
    drop(file);
    if total == 0 {
        let _ = tokio::fs::remove_file(&storage).await;
        return Err(ApiError::bad("The selected file is empty"));
    }
    Ok((storage, original))
}
pub(crate) fn allowed_asset_root(
    s: &AppState,
    project_id: &str,
    path: &FsPath,
) -> Result<bool, ApiError> {
    if trusted_local_roots(s)
        .iter()
        .any(|root| path.starts_with(root))
    {
        return Ok(true);
    }
    let project_assets = s.workspace("projects").join(project_id).join("assets");
    Ok(project_assets.exists() && path.starts_with(project_assets.canonicalize()?))
}

pub(crate) fn trusted_local_roots(s: &AppState) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(inbox) = s.workspace("inbox").canonicalize() {
        roots.push(inbox);
    }

    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let downloads = std::env::var_os("XDG_DOWNLOAD_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.starts_with("~/") || path.starts_with("$HOME/") {
                let prefix = if path.starts_with("~/") {
                    "~/"
                } else {
                    "$HOME/"
                };
                home.as_ref()
                    .map(|home| home.join(path.strip_prefix(prefix).unwrap_or(&path)))
                    .unwrap_or(path)
            } else {
                path
            }
        })
        .or_else(|| home.map(|home| home.join("Downloads")));
    if let Some(downloads) = downloads {
        if let Ok(downloads) = downloads.canonicalize() {
            if downloads.is_dir() && !roots.contains(&downloads) {
                roots.push(downloads);
            }
        }
    }

    if let Some(director) = crate::director::configured_root() {
        if !roots.contains(&director) { roots.push(director); }
    }

    if let Some(configured) = std::env::var_os("YOUCASH_SOURCE_DIRS") {
        for root in std::env::split_paths(&configured) {
            if let Ok(root) = root.canonicalize() {
                if root.is_dir() && !roots.contains(&root) {
                    roots.push(root);
                }
            }
        }
    }
    roots
}
pub(crate) async fn scan_assets(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Asset>>, ApiError> {
    ensure_project(&s, &id)?;
    let inbox = s.workspace("inbox").canonicalize()?;
    let mut files: Vec<PathBuf> = fs::read_dir(&inbox)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && supported_extension(&p.to_string_lossy(), false))
        .collect();
    files.sort();
    for path in files {
        let canonical = path.canonicalize()?;
        if !canonical.starts_with(&inbox) {
            continue;
        }
        let file_name = canonical
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let media = probe_media(&canonical, &file_name)?;
        let asset_id = Uuid::new_v4().to_string();
        s.db()?.execute("INSERT OR IGNORE INTO assets (id,project_id,file_name,path,duration,width,height,has_audio) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",params![asset_id,id,file_name,canonical.to_string_lossy(),media.duration,media.width,media.height,media.has_audio])?;
    }
    list_assets_inner(&s, &id).map(Json)
}
pub(crate) async fn upload_asset(
    State(s): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> Result<(StatusCode, Json<Asset>), ApiError> {
    ensure_project(&s, &project_id)?;
    let destination = s.workspace("projects").join(&project_id).join("assets");
    let (path, file_name) = save_upload(body, &query.filename, &destination, false).await?;
    let media = match probe_media(&path, &file_name) {
        Ok(info) => info,
        Err(error) => {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
    };
    let asset_id = Uuid::new_v4().to_string();
    let source = "Uploaded from local device; record rights before render";
    if let Err(error)=s.db()?.execute("INSERT INTO assets (id,project_id,file_name,path,duration,width,height,has_audio,source) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![asset_id,project_id,file_name,path.to_string_lossy(),media.duration,media.width,media.height,media.has_audio,source]){let _=fs::remove_file(&path);return Err(error.into());}
    let assets = list_assets_inner(&s, &project_id)?;
    let asset = assets
        .into_iter()
        .find(|asset| asset.id == asset_id)
        .ok_or_else(|| ApiError::internal("Uploaded asset was not saved"))?;
    Ok((StatusCode::CREATED, Json(asset)))
}

#[derive(Serialize, Deserialize, Clone)]
struct StyleReport {
    duration_seconds: f64,
    resolution: String,
    scene_changes: Vec<f64>,
    average_shot_seconds: f64,
    caption_samples: Vec<String>,
    analysis_note: String,
}
#[derive(Serialize)]
pub(crate) struct StyleReference {
    file_name: String,
    report: StyleReport,
}
pub(crate) async fn get_style_reference(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Option<StyleReference>>, ApiError> {
    ensure_project(&s, &id)?;
    let row: Option<(String, String)> = s
        .db()?
        .query_row(
            "SELECT file_name,report_json FROM style_references WHERE project_id=?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(Json(row.map(|(file_name, json)| StyleReference {
        file_name,
        report: serde_json::from_str(&json).unwrap_or(StyleReport {
            duration_seconds: 0.0,
            resolution: "unknown".into(),
            scene_changes: vec![],
            average_shot_seconds: 0.0,
            caption_samples: vec![],
            analysis_note: "Could not read analysis".into(),
        }),
    })))
}
pub(crate) async fn upload_style_reference(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> Result<(StatusCode, Json<StyleReference>), ApiError> {
    ensure_project(&s, &id)?;
    let dir = s.workspace("projects").join(&id).join("references");
    let (path, file_name) = save_upload(body, &query.filename, &dir, true).await?;
    let info = match probe_media(&path, &file_name) {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_file(&path);
            return Err(e);
        }
    };
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-i"])
        .arg(&path)
        .args([
            "-vf",
            "select='gt(scene,0.30)',showinfo",
            "-an",
            "-f",
            "null",
            "-",
        ])
        .output();
    let mut scene_changes = Vec::new();
    if let Ok(out) = output {
        let log = String::from_utf8_lossy(&out.stderr);
        for marker in log.split("pts_time:").skip(1) {
            if let Some(value) = marker
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
            {
                if value.is_finite() && value > 0.0 && value < info.duration {
                    scene_changes.push(value);
                }
            }
        }
    }
    scene_changes.sort_by(f64::total_cmp);
    scene_changes.dedup_by(|a, b| (*a - *b).abs() < 0.15);
    let shots = scene_changes.len() + 1;
    let caption_samples = analyze_caption_samples(&path, info.duration);
    let report=StyleReport{duration_seconds:info.duration,resolution:if info.width>0{format!("{} × {}",info.width,info.height)}else{"unknown".into()},average_shot_seconds:info.duration/shots as f64,scene_changes,caption_samples,analysis_note:"Scene changes and sample caption text are detected locally. Caption color is left for you to choose after checking the reference preview; reference footage is not available as render footage.".into()};
    let json = serde_json::to_string(&report).map_err(|e| ApiError::bad(e.to_string()))?;
    s.db()?.execute("INSERT INTO style_references (id,project_id,file_name,path,report_json,created_at) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(project_id) DO UPDATE SET file_name=excluded.file_name,path=excluded.path,report_json=excluded.report_json,created_at=excluded.created_at",params![Uuid::new_v4().to_string(),id,file_name,path.to_string_lossy(),json,now()])?;
    Ok((
        StatusCode::CREATED,
        Json(StyleReference { file_name, report }),
    ))
}
fn analyze_caption_samples(path: &FsPath, duration: f64) -> Vec<String> {
    if !Command::new("tesseract")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return vec![];
    }
    let mut samples = Vec::new();
    for fraction in [0.2_f64, 0.4, 0.6, 0.8] {
        let timestamp = duration * fraction;
        let Ok(frame) = Command::new("ffmpeg")
            .args(["-v", "error", "-ss"])
            .arg(timestamp.to_string())
            .arg("-i")
            .arg(path)
            .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
            .output()
        else {
            continue;
        };
        if !frame.status.success() || frame.stdout.is_empty() {
            continue;
        }
        let Ok(mut ocr) = Command::new("tesseract")
            .args(["stdin", "stdout", "--psm", "6"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            break;
        };
        if let Some(mut stdin) = ocr.stdin.take() {
            if stdin.write_all(&frame.stdout).is_err() {
                continue;
            }
        }
        if let Ok(result) = ocr.wait_with_output() {
            let text = String::from_utf8_lossy(&result.stdout)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if result.status.success() && text.chars().count() > 2 {
                samples.push(format!("~{timestamp:.1}s: {text}"));
            }
        }
    }
    samples
}
pub(crate) async fn style_reference_preview(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let path: String = s
        .db()?
        .query_row(
            "SELECT path FROM style_references WHERE project_id=?1",
            [&id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("No style reference uploaded"))?;
    let canonical = FsPath::new(&path).canonicalize()?;
    let root = s
        .workspace("projects")
        .join(&id)
        .join("references")
        .canonicalize()?;
    if !canonical.starts_with(root) {
        return Err(ApiError::bad(
            "Reference path is outside the project folder",
        ));
    }
    let file = tokio::fs::File::open(&canonical).await?;
    let stream = tokio_util::io::ReaderStream::new(file);
    Ok((
        [
            (header::CONTENT_TYPE, media_content_type(&canonical)?),
            (header::CONTENT_DISPOSITION, "inline"),
        ],
        axum::body::Body::from_stream(stream),
    )
        .into_response())
}

#[derive(Deserialize)]
struct ProbeOutput {
    format: Option<ProbeFormat>,
    #[serde(default)]
    streams: Vec<ProbeStream>,
}
#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}
#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}
pub(crate) async fn list_assets(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Asset>>, ApiError> {
    ensure_project(&s, &id)?;
    Ok(Json(list_assets_inner(&s, &id)?))
}
fn list_assets_inner(s: &AppState, id: &str) -> Result<Vec<Asset>, ApiError> {
    let db = s.db()?;
    let mut q=db.prepare("SELECT id,project_id,file_name,duration,width,height,has_audio,source,rights_basis,allowed_platforms,commercial_use_allowed,attribution_required,permission_evidence,expiry_date,review_status FROM assets WHERE project_id=?1 ORDER BY file_name")?;
    let rows = q.query_map([id], |r| {
        let p: String = r.get(9)?;
        Ok(Asset {
            id: r.get(0)?,
            project_id: r.get(1)?,
            file_name: r.get(2)?,
            duration: r.get(3)?,
            width: r.get(4)?,
            height: r.get(5)?,
            has_audio: r.get::<_, i64>(6)? != 0,
            source: r.get(7)?,
            rights_basis: r.get(8)?,
            allowed_platforms: serde_json::from_str(&p).unwrap_or_default(),
            commercial_use_allowed: r.get::<_, i64>(10)? != 0,
            attribution_required: r.get::<_, i64>(11)? != 0,
            permission_evidence: r.get(12)?,
            expiry_date: r.get(13)?,
            review_status: r.get(14)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}
pub(crate) async fn update_rights(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(r): Json<RightsUpdate>,
) -> Result<Json<Asset>, ApiError> {
    if ![
        "original",
        "licensed",
        "written_permission",
        "public_domain",
        "review_commentary",
        "unresolved",
    ]
    .contains(&r.rights_basis.as_str())
    {
        return Err(ApiError::bad("Unsupported rights_basis"));
    }
    if !["approved", "review_required", "rejected", "unresolved"]
        .contains(&r.review_status.as_str())
    {
        return Err(ApiError::bad("Unsupported review_status"));
    }
    if r.source.trim().is_empty() {
        return Err(ApiError::bad(
            "Record the asset source or licence reference",
        ));
    }
    if r.review_status == "approved" && r.rights_basis == "unresolved" {
        return Err(ApiError::bad(
            "An unresolved rights basis cannot be approved",
        ));
    }
    if r.review_status == "approved"
        && r.rights_basis != "original"
        && r.permission_evidence.trim().is_empty()
    {
        return Err(ApiError::bad(
            "Add permission or human review evidence before approving this asset",
        ));
    }
    if r.expiry_date
        .as_deref()
        .is_some_and(|date| !valid_date(date))
    {
        return Err(ApiError::bad("Expiry date must be a valid YYYY-MM-DD date"));
    }
    let p =
        serde_json::to_string(&r.allowed_platforms).map_err(|e| ApiError::bad(e.to_string()))?;
    let changed=s.db()?.execute("UPDATE assets SET source=?1,rights_basis=?2,allowed_platforms=?3,commercial_use_allowed=?4,attribution_required=?5,permission_evidence=?6,expiry_date=?7,review_status=?8 WHERE id=?9",params![r.source,r.rights_basis,p,r.commercial_use_allowed,r.attribution_required,r.permission_evidence,r.expiry_date,r.review_status,id])?;
    if changed == 0 {
        return Err(ApiError::not_found("Asset not found"));
    }
    invalidate_asset_approvals(&s, &id)?;
    let db = s.db()?;
    let row=db.query_row("SELECT id,project_id,file_name,duration,width,height,has_audio,source,rights_basis,allowed_platforms,commercial_use_allowed,attribution_required,permission_evidence,expiry_date,review_status FROM assets WHERE id=?1",[id],|r|{let p:String=r.get(9)?;Ok(Asset{id:r.get(0)?,project_id:r.get(1)?,file_name:r.get(2)?,duration:r.get(3)?,width:r.get(4)?,height:r.get(5)?,has_audio:r.get::<_,i64>(6)?!=0,source:r.get(7)?,rights_basis:r.get(8)?,allowed_platforms:serde_json::from_str(&p).unwrap_or_default(),commercial_use_allowed:r.get::<_,i64>(10)?!=0,attribution_required:r.get::<_,i64>(11)?!=0,permission_evidence:r.get(12)?,expiry_date:r.get(13)?,review_status:r.get(14)?})})?;
    Ok(Json(row))
}

pub(crate) fn media_content_type(path: &FsPath) -> Result<&'static str, ApiError> {
    match path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" => Ok("video/mp4"),
        "mov" => Ok("video/quicktime"),
        "mkv" => Ok("video/x-matroska"),
        "webm" => Ok("video/webm"),
        "m4v" => Ok("video/x-m4v"),
        "mp3" => Ok("audio/mpeg"),
        "wav" => Ok("audio/wav"),
        "m4a" => Ok("audio/mp4"),
        "aac" => Ok("audio/aac"),
        _ => Err(ApiError::bad("Unsupported preview format")),
    }
}
pub(crate) async fn asset_preview(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let row: Option<(String, String)> = s
        .db()?
        .query_row(
            "SELECT project_id,path FROM assets WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (project_id, path) = row.ok_or_else(|| ApiError::not_found("Asset not found"))?;
    let canonical = FsPath::new(&path).canonicalize()?;
    if !allowed_asset_root(&s, &project_id, &canonical)? {
        return Err(ApiError::bad(
            "Asset path is outside its configured workspace folder",
        ));
    }
    let content_type = media_content_type(&canonical)?;
    let file = tokio::fs::File::open(canonical).await?;
    let stream = ReaderStream::new(file);
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_DISPOSITION, "inline"),
        ],
        axum::body::Body::from_stream(stream),
    )
        .into_response())
}

fn invalidate_asset_approvals(s: &AppState, asset_id: &str) -> Result<(), ApiError> {
    let projects: Vec<(String, Option<String>, Option<String>)> = {
        let db = s.db()?;
        let mut q = db.prepare("SELECT id,timeline_json,render_path FROM projects")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let db = s.db()?;
    for (project_id, timeline_json, render_path) in projects {
        let Some(json) = timeline_json else { continue };
        let Ok(timeline) = serde_json::from_str::<Timeline>(&json) else {
            continue;
        };
        let used = timeline
            .segments
            .iter()
            .any(|segment| segment.asset_id == asset_id)
            || timeline.music_asset_id.as_deref() == Some(asset_id);
        if used {
            db.execute("UPDATE projects SET approval_status=NULL,approval_note=NULL,status=CASE WHEN render_path IS NULL THEN 'draft' ELSE 'rendered' END,updated_at=?1 WHERE id=?2",params![now(),project_id])?;
            if let Some(path) = render_path {
                db.execute("UPDATE jobs SET approval_status=NULL,approval_note=NULL WHERE project_id=?1 AND output_path=?2",params![project_id,path])?;
            }
        }
    }
    Ok(())
}
