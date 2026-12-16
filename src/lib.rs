use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct AppState {
    db: Arc<Mutex<Connection>>,
    root: Arc<PathBuf>,
}

impl AppState {
    pub fn open(root: impl AsRef<FsPath>) -> anyhow_free::Result<Self> {
        let root = root.as_ref().canonicalize()?;
        for dir in ["inbox", "projects", "renders", "temp"] {
            fs::create_dir_all(root.join("workspace").join(dir))?;
        }
        let db_path = root.join("workspace").join("youcash.db");
        let db = Connection::open(db_path)?;
        db.execute_batch(include_str!("../migrations/0001_initial.sql"))?;
        ensure_column(&db, "jobs", "exit_status", "INTEGER")?;
        ensure_column(&db, "jobs", "approval_status", "TEXT")?;
        ensure_column(&db, "jobs", "approval_note", "TEXT")?;
        let recovery_time = now();
        db.execute("UPDATE jobs SET status='failed',error='Render interrupted by server restart',finished_at=?1 WHERE status IN ('queued','validating','rendering')",[&recovery_time])?;
        db.execute(
            "UPDATE projects SET status='draft',updated_at=?1 WHERE status='rendering'",
            [&recovery_time],
        )?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            root: Arc::new(root),
        })
    }

    fn db(&self) -> Result<std::sync::MutexGuard<'_, Connection>, ApiError> {
        self.db
            .lock()
            .map_err(|_| ApiError::internal("Database lock was poisoned"))
    }

    fn workspace(&self, name: &str) -> PathBuf {
        self.root.join("workspace").join(name)
    }
}

fn ensure_column(
    db: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> rusqlite::Result<()> {
    let mut statement = db.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !columns.iter().any(|name| name == column) {
        db.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))?;
    }
    Ok(())
}
fn ensure_no_active_job(s: &AppState, project_id: &str) -> Result<(), ApiError> {
    let active:i64=s.db()?.query_row("SELECT COUNT(*) FROM jobs WHERE project_id=?1 AND status IN ('queued','validating','rendering')",[project_id],|r|r.get(0))?;
    if active > 0 {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Wait for the active render job to finish before editing or rendering again",
        ));
    }
    Ok(())
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/workspace", get(workspace_summary))
        .route("/api/projects", get(list_projects).post(create_project))
        .route("/api/projects/{id}", get(get_project))
        .route("/api/projects/{id}/assets", get(list_assets))
        .route("/api/projects/{id}/assets/scan", post(scan_assets))
        .route("/api/assets/{id}/rights", put(update_rights))
        .route("/api/assets/{id}/preview", get(asset_preview))
        .route("/api/projects/{id}/timeline", put(save_timeline))
        .route("/api/projects/{id}/render", post(render_project))
        .route("/api/jobs/{id}", get(get_job))
        .route("/api/projects/{id}/jobs", get(list_jobs))
        .route("/api/projects/{id}/preview", get(preview))
        .route("/api/projects/{id}/approval", post(approval))
        .route("/static/app.css", get(stylesheet))
        .route("/static/app.js", get(script))
        .route("/", get(index))
        .with_state(state)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
}
async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        service: "youcash",
    })
}
async fn index() -> Html<&'static str> {
    Html(include_str!("../web/index.html"))
}
async fn stylesheet() -> axum::response::Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../web/app.css"),
    )
        .into_response()
}
async fn script() -> axum::response::Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../web/app.js"),
    )
        .into_response()
}

#[derive(Serialize)]
struct RecentJob {
    id: String,
    title: String,
    status: String,
    started_at: String,
    finished_at: Option<String>,
    error: Option<String>,
    approval_status: Option<String>,
}
#[derive(Serialize)]
struct WorkspaceSummary {
    disk_usage_bytes: u64,
    unresolved_assets: u64,
    recent_jobs: Vec<RecentJob>,
}
async fn workspace_summary(State(s): State<AppState>) -> Result<Json<WorkspaceSummary>, ApiError> {
    let disk_usage_bytes = directory_size(&s.workspace(""))?;
    let (unresolved_assets, recent_jobs) = {
        let db = s.db()?;
        let pending: i64 = db.query_row(
            "SELECT COUNT(*) FROM assets WHERE review_status!='approved'",
            [],
            |r| r.get(0),
        )?;
        let mut q=db.prepare("SELECT j.id,p.title,j.status,j.started_at,j.finished_at,j.error,j.approval_status FROM jobs j JOIN projects p ON p.id=j.project_id ORDER BY j.started_at DESC LIMIT 5")?;
        let rows = q.query_map([], |r| {
            Ok(RecentJob {
                id: r.get(0)?,
                title: r.get(1)?,
                status: r.get(2)?,
                started_at: r.get(3)?,
                finished_at: r.get(4)?,
                error: r.get(5)?,
                approval_status: r.get(6)?,
            })
        })?;
        (pending.max(0) as u64, rows.collect::<Result<Vec<_>, _>>()?)
    };
    Ok(Json(WorkspaceSummary {
        disk_usage_bytes,
        unresolved_assets,
        recent_jobs,
    }))
}
fn directory_size(path: &FsPath) -> Result<u64, ApiError> {
    let mut total = 0_u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_file() {
            total = total.saturating_add(metadata.len());
        } else if metadata.is_dir() {
            total = total.saturating_add(directory_size(&entry.path())?);
        }
    }
    Ok(total)
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
    exit_status: Option<i32>,
}
impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            exit_status: None,
        }
    }
    fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
    fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ApiError {}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            [(header::CONTENT_TYPE, "application/json")],
            Json(ErrorBody {
                error: self.message,
            }),
        )
            .into_response()
    }
}
#[derive(Serialize)]
struct ErrorBody {
    error: String,
}
impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        Self::internal(e.to_string())
    }
}
impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        Self::bad(e.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub channel_profile: String,
    pub status: String,
    pub target_duration: u32,
    pub timeline: Option<Timeline>,
    pub render_path: Option<String>,
    pub approval_status: Option<String>,
    pub approval_note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Deserialize)]
pub struct CreateProject {
    pub title: String,
    #[serde(default = "default_profile")]
    pub channel_profile: String,
    pub target_duration: u32,
}
fn default_profile() -> String {
    "pov_story".into()
}
fn now() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string()
}
fn current_date() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400;
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}")
}

async fn create_project(
    State(s): State<AppState>,
    Json(input): Json<CreateProject>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    let title = input.title.trim();
    if title.is_empty() || title.len() > 120 {
        return Err(ApiError::bad("Title must contain 1–120 characters"));
    }
    if !(20..=180).contains(&input.target_duration) {
        return Err(ApiError::bad(
            "Target duration must be between 20 and 180 seconds",
        ));
    }
    let id = Uuid::new_v4().to_string();
    let stamp = now();
    s.db()?.execute("INSERT INTO projects (id,title,channel_profile,status,target_duration,created_at,updated_at) VALUES (?1,?2,?3,'draft',?4,?5,?5)", params![id,title,input.channel_profile,input.target_duration,stamp])?;
    let project = load_project(&s, &id)?;
    Ok((StatusCode::CREATED, Json(project)))
}
async fn list_projects(State(s): State<AppState>) -> Result<Json<Vec<Project>>, ApiError> {
    let ids: Vec<String> = {
        let db = s.db()?;
        let mut q = db.prepare("SELECT id FROM projects ORDER BY updated_at DESC")?;
        let values = q
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        values
    };
    ids.iter()
        .map(|id| load_project(&s, id))
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
}
async fn get_project(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Project>, ApiError> {
    Ok(Json(load_project(&s, &id)?))
}
fn load_project(s: &AppState, id: &str) -> Result<Project, ApiError> {
    let db = s.db()?;
    let row = db.query_row("SELECT id,title,channel_profile,status,target_duration,timeline_json,render_path,approval_status,approval_note,created_at,updated_at FROM projects WHERE id=?1", [id], |r| {
        let timeline: Option<String> = r.get(5)?;
        Ok(Project { id:r.get(0)?, title:r.get(1)?, channel_profile:r.get(2)?, status:r.get(3)?, target_duration:r.get(4)?, timeline: timeline.and_then(|v| serde_json::from_str(&v).ok()), render_path:r.get(6)?, approval_status:r.get(7)?, approval_note:r.get(8)?, created_at:r.get(9)?, updated_at:r.get(10)? })
    }).optional()?.ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(row)
}
fn ensure_project(s: &AppState, id: &str) -> Result<(), ApiError> {
    load_project(s, id).map(|_| ())
}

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
async fn scan_assets(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Asset>>, ApiError> {
    ensure_project(&s, &id)?;
    let inbox = s.workspace("inbox").canonicalize()?;
    let mut files: Vec<PathBuf> = fs::read_dir(&inbox)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| {
                        matches!(
                            x.to_ascii_lowercase().as_str(),
                            "mp4" | "mov" | "mkv" | "webm" | "m4v" | "mp3" | "wav" | "m4a" | "aac"
                        )
                    })
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    for path in files {
        let canonical = path.canonicalize()?;
        if !canonical.starts_with(&inbox) {
            continue;
        }
        let filename = canonical
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration:stream=codec_type,width,height",
                "-of",
                "json",
            ])
            .arg(&canonical)
            .output()
            .map_err(|_| {
                ApiError::internal("FFprobe is unavailable; install FFmpeg and FFprobe")
            })?;
        if !output.status.success() {
            return Err(ApiError::bad(format!(
                "FFprobe could not inspect `{filename}`. Check that it is a valid media file."
            )));
        }
        let meta: ProbeOutput = serde_json::from_slice(&output.stdout).map_err(|_| {
            ApiError::bad(format!(
                "FFprobe returned invalid metadata for `{filename}`"
            ))
        })?;
        let duration = meta
            .format
            .and_then(|f| f.duration)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| ApiError::bad(format!("`{filename}` has no valid media duration")))?;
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
                "`{filename}` contains no supported audio or video stream"
            )));
        }
        let asset_id = Uuid::new_v4().to_string();
        s.db()?.execute("INSERT OR IGNORE INTO assets (id,project_id,file_name,path,duration,width,height,has_audio) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)", params![asset_id,id,filename,canonical.to_string_lossy(),duration,width,height,has_audio])?;
    }
    list_assets_inner(&s, &id).map(Json)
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
async fn list_assets(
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
async fn update_rights(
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

async fn asset_preview(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let path: Option<String> = s
        .db()?
        .query_row("SELECT path FROM assets WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    let path = path.ok_or_else(|| ApiError::not_found("Asset not found"))?;
    let canonical = FsPath::new(&path).canonicalize()?;
    if !canonical.starts_with(s.workspace("inbox").canonicalize()?) {
        return Err(ApiError::bad("Asset path is outside workspace/inbox"));
    }
    let content_type = match canonical
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "m4v" => "video/x-m4v",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        _ => return Err(ApiError::bad("Unsupported preview format")),
    };
    let file = tokio::fs::File::open(canonical).await?;
    let stream = tokio_util::io::ReaderStream::new(file);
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Timeline {
    pub version: u32,
    pub project_id: String,
    pub output: OutputProfile,
    pub hook: String,
    pub segments: Vec<Segment>,
    #[serde(default)]
    pub captions: Vec<Caption>,
    pub music_asset_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputProfile {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_seconds: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub asset_id: String,
    pub source_in: f64,
    pub source_out: f64,
    pub timeline_start: f64,
    pub timeline_end: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Caption {
    pub text: String,
    pub start: f64,
    pub end: f64,
}
async fn save_timeline(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(t): Json<Timeline>,
) -> Result<Json<Timeline>, ApiError> {
    let project = load_project(&s, &id)?;
    ensure_no_active_job(&s, &id)?;
    validate_timeline(&t, &project).map_err(ApiError::bad)?;
    for seg in &t.segments {
        let found: Option<String> = s
            .db()?
            .query_row(
                "SELECT id FROM assets WHERE id=?1 AND project_id=?2",
                params![seg.asset_id, id],
                |r| r.get(0),
            )
            .optional()?;
        if found.is_none() {
            return Err(ApiError::bad(format!(
                "Asset {} is not in this project",
                seg.asset_id
            )));
        }
        let source_duration: f64 = s.db()?.query_row(
            "SELECT duration FROM assets WHERE id=?1",
            [&seg.asset_id],
            |r| r.get(0),
        )?;
        if seg.source_out > source_duration + 0.05 {
            return Err(ApiError::bad(format!(
                "Clip ends after source asset {}",
                seg.asset_id
            )));
        }
    }
    if let Some(music) = &t.music_asset_id {
        let found: Option<String> = s
            .db()?
            .query_row(
                "SELECT id FROM assets WHERE id=?1 AND project_id=?2",
                params![music, id],
                |r| r.get(0),
            )
            .optional()?;
        if found.is_none() {
            return Err(ApiError::bad("Music asset is not in this project"));
        }
    }
    let serialized = serde_json::to_string(&t).map_err(|e| ApiError::bad(e.to_string()))?;
    s.db()?.execute("UPDATE projects SET timeline_json=?1,updated_at=?2,approval_status=NULL,approval_note=NULL,render_path=NULL,status='draft' WHERE id=?3",params![serialized,now(),id])?;
    Ok(Json(t))
}
pub fn validate_timeline(t: &Timeline, p: &Project) -> Result<(), String> {
    if t.version != 1 {
        return Err("Timeline version must be 1".into());
    }
    if t.project_id != p.id {
        return Err("Timeline project_id does not match".into());
    }
    if (t.output.width, t.output.height, t.output.fps) != (1080, 1920, 30) {
        return Err("MVP output must be 1080×1920 at 30 fps".into());
    }
    if !(20..=180).contains(&t.output.duration_seconds)
        || t.output.duration_seconds != p.target_duration
    {
        return Err("Timeline duration must match the 20–180 second project duration".into());
    }
    if t.hook.trim().is_empty() || t.hook.chars().count() > 100 {
        return Err("Hook must contain 1–100 characters".into());
    }
    if t.segments.is_empty() {
        return Err("Add at least one video segment".into());
    }
    let mut last = 0.0_f64;
    for seg in &t.segments {
        if !seg.source_in.is_finite()
            || !seg.source_out.is_finite()
            || !seg.timeline_start.is_finite()
            || !seg.timeline_end.is_finite()
        {
            return Err("Segment times must be finite numbers".into());
        }
        if seg.source_in < 0.0
            || seg.source_out <= seg.source_in
            || seg.timeline_start < 0.0
            || seg.timeline_end <= seg.timeline_start
        {
            return Err("Segment time ranges must be positive and ordered".into());
        }
        if seg.source_out - seg.source_in + 0.05 < seg.timeline_end - seg.timeline_start {
            return Err("Segment timeline duration cannot exceed its source duration".into());
        }
        if (seg.timeline_start - last).abs() > 0.001 {
            return Err("Segments must be ordered, continuous and cover the full video".into());
        }
        if seg.timeline_end > t.output.duration_seconds as f64 {
            return Err("Segment exceeds project duration".into());
        }
        last = seg.timeline_end;
    }
    if (last - t.output.duration_seconds as f64).abs() > 0.05 {
        return Err("Video segments must cover the full target duration".into());
    }
    for c in &t.captions {
        if c.text.trim().is_empty()
            || c.text.chars().count() > 180
            || !c.start.is_finite()
            || !c.end.is_finite()
            || c.start < 0.0
            || c.end <= c.start
            || c.end > t.output.duration_seconds as f64
        {
            return Err("Caption text or timing is invalid".into());
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Job {
    id: String,
    project_id: String,
    status: String,
    output_path: String,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_status: Option<i32>,
}
async fn render_project(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<Job>), ApiError> {
    let project = load_project(&s, &id)?;
    ensure_no_active_job(&s, &id)?;
    let timeline = project
        .timeline
        .clone()
        .ok_or_else(|| ApiError::bad("Save a valid timeline before rendering"))?;
    validate_timeline(&timeline, &project).map_err(ApiError::bad)?;
    let job_id = Uuid::new_v4().to_string();
    let stamp = now();
    let output = s
        .workspace("renders")
        .join(format!("{}-{job_id}.mp4", safe_stem(&project.title)));
    s.db()?.execute(
        "INSERT INTO jobs (id,project_id,status,output_path,started_at,render_config_json) VALUES (?1,?2,'queued',?3,?4,?5)",
        params![job_id,id,output.to_string_lossy(),stamp,serde_json::to_string(&timeline).map_err(|e|ApiError::bad(e.to_string()))?],
    )?;
    s.db()?.execute(
        "UPDATE projects SET status='rendering',updated_at=?1 WHERE id=?2",
        params![stamp, id],
    )?;
    let worker_state = s.clone();
    let worker_project = project.clone();
    let worker_timeline = timeline.clone();
    let worker_id = job_id.clone();
    let worker_project_id = id.clone();
    let worker_output = output.clone();
    tokio::spawn(async move {
        if let Ok(db) = worker_state.db() {
            let _ = db.execute(
                "UPDATE jobs SET status='validating' WHERE id=?1",
                [&worker_id],
            );
        }
        if let Ok(db) = worker_state.db() {
            let _ = db.execute(
                "UPDATE jobs SET status='rendering' WHERE id=?1",
                [&worker_id],
            );
        }
        let render_state = worker_state.clone();
        let render_project = worker_project.clone();
        let render_timeline = worker_timeline.clone();
        let render_output = worker_output.clone();
        let result = tokio::task::spawn_blocking(move || {
            render_to_file(
                &render_state,
                &render_project,
                &render_timeline,
                &render_output,
            )
        })
        .await
        .map_err(|e| ApiError::internal(format!("Render worker stopped: {e}")))
        .and_then(|r| r);
        let (status, error, exit_status) = match result {
            Ok(()) => ("completed", None, Some(0)),
            Err(e) => ("failed", Some(e.to_string()), e.exit_status),
        };
        let finished = now();
        if let Ok(db) = worker_state.db() {
            let _ = db.execute(
                "UPDATE jobs SET status=?1,error=?2,finished_at=?3,exit_status=?4 WHERE id=?5",
                params![status, error, finished, exit_status, worker_id],
            );
            if status == "completed" {
                let _=db.execute("UPDATE projects SET status='rendered',render_path=?1,approval_status=NULL,approval_note=NULL,updated_at=?2 WHERE id=?3",params![worker_output.to_string_lossy(),finished,worker_project_id]);
            } else {
                let _ = db.execute(
                    "UPDATE projects SET status='draft',updated_at=?1 WHERE id=?2",
                    params![finished, worker_project_id],
                );
                let _ = fs::remove_file(&worker_output);
            }
        }
    });
    let job = Job {
        id: job_id,
        project_id: id,
        status: "queued".into(),
        output_path: output.to_string_lossy().to_string(),
        error: None,
        exit_status: None,
    };
    Ok((StatusCode::ACCEPTED, Json(job)))
}
fn safe_stem(title: &str) -> String {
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

fn render_to_file(s: &AppState, p: &Project, t: &Timeline, out: &FsPath) -> Result<(), ApiError> {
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
        let inbox = s.workspace("inbox").canonicalize()?;
        if !canonical.starts_with(&inbox) {
            return Err(ApiError::bad("Asset path is outside workspace/inbox"));
        }
        sources.push((canonical, seg.clone(), asset.has_audio));
    }
    let music = if let Some(asset_id) = &t.music_asset_id {
        let row:Option<(String,String,String,Option<String>,bool)>=s.db()?.query_row("SELECT path,review_status,allowed_platforms,expiry_date,commercial_use_allowed FROM assets WHERE id=?1 AND project_id=?2",params![asset_id,p.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get::<_,i64>(4)?!=0))).optional()?;
        let (path, status, platforms, expiry, commercial) =
            row.ok_or_else(|| ApiError::bad("Music asset is missing"))?;
        check_rights(&status, &platforms, expiry.as_deref(), commercial)?;
        let canonical = FsPath::new(&path).canonicalize()?;
        if !canonical.starts_with(&s.workspace("inbox").canonicalize()?) {
            return Err(ApiError::bad("Music path is outside workspace/inbox"));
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
    let mut vf=format!("[vcat]drawtext=textfile='{}':expansion=none:fontcolor=white:fontsize=76:line_spacing=10:borderw=4:bordercolor=black@0.85:x=(w-text_w)/2:y=h*0.30:enable='between(t,0,3)'[v0]",escape_filter_path(&hookfile));
    let mut prior = "v0".to_string();
    for (i, cap) in t.captions.iter().enumerate() {
        let file = s
            .workspace("temp")
            .join(format!("{}-caption-{i}.txt", Uuid::new_v4()));
        fs::write(&file, &cap.text)?;
        temp_artifacts.0.push(file.clone());
        let next = format!("v{}", i + 1);
        vf.push_str(&format!(";[{prior}]drawtext=textfile='{}':expansion=none:fontcolor=white:fontsize=58:line_spacing=8:borderw=3:bordercolor=black@0.9:box=1:boxcolor=black@0.34:boxborderw=16:x=(w-text_w)/2:y=h*0.68:enable='between(t,{:.3},{:.3})'[{next}]",escape_filter_path(&file),cap.start,cap.end));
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
fn ensure_asset_right(s: &AppState, project_id: &str, asset_id: &str) -> Result<(), ApiError> {
    let record:Option<(String,String,Option<String>,bool)>=s.db()?.query_row("SELECT review_status,allowed_platforms,expiry_date,commercial_use_allowed FROM assets WHERE id=?1 AND project_id=?2",params![asset_id,project_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get::<_,i64>(3)?!=0))).optional()?;
    let (status, platforms, expiry, commercial) =
        record.ok_or_else(|| ApiError::bad("Timeline references an unknown asset"))?;
    check_rights(&status, &platforms, expiry.as_deref(), commercial)
}
fn valid_date(value: &str) -> bool {
    let mut parts = value.split('-');
    let (Some(year_text), Some(month_text), Some(day_text), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if year_text.len() != 4
        || month_text.len() != 2
        || day_text.len() != 2
        || !year_text.bytes().all(|b| b.is_ascii_digit())
        || !month_text.bytes().all(|b| b.is_ascii_digit())
        || !day_text.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let Ok(year) = year_text.parse::<i32>() else {
        return false;
    };
    let Ok(month) = month_text.parse::<u32>() else {
        return false;
    };
    let Ok(day) = day_text.parse::<u32>() else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    day >= 1 && day <= max
}

fn check_rights(
    status: &str,
    platforms: &str,
    expiry: Option<&str>,
    commercial: bool,
) -> Result<(), ApiError> {
    if status != "approved" {
        return Err(ApiError::bad(format!(
            "Asset rights are not approved: {status}"
        )));
    }
    let allowed: Vec<String> = serde_json::from_str(platforms).unwrap_or_default();
    if !allowed.iter().any(|p| p == "youtube") {
        return Err(ApiError::bad("Asset is not cleared for YouTube"));
    }
    if !commercial {
        return Err(ApiError::bad(
            "Asset permission does not allow commercial use",
        ));
    }
    if let Some(date) = expiry {
        let today = current_date();
        if date < today.as_str() {
            return Err(ApiError::bad("Asset permission has expired"));
        }
    }
    Ok(())
}
fn escape_filter_path(path: &FsPath) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace(':', "\\:")
        .replace('\'', "\\'")
        .replace(',', "\\,")
}
async fn get_job(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Job>, ApiError> {
    let db = s.db()?;
    let row = db
        .query_row(
            "SELECT id,project_id,status,output_path,error,exit_status FROM jobs WHERE id=?1",
            [id],
            |r| {
                Ok(Job {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    status: r.get(2)?,
                    output_path: r.get(3)?,
                    error: r.get(4)?,
                    exit_status: r.get(5)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("Render job not found"))?;
    Ok(Json(row))
}
async fn list_jobs(
    State(s): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<Job>>, ApiError> {
    ensure_project(&s, &project_id)?;
    let db = s.db()?;
    let mut q=db.prepare("SELECT id,project_id,status,output_path,error,exit_status FROM jobs WHERE project_id=?1 ORDER BY started_at DESC")?;
    let rows = q.query_map([project_id], |r| {
        Ok(Job {
            id: r.get(0)?,
            project_id: r.get(1)?,
            status: r.get(2)?,
            output_path: r.get(3)?,
            error: r.get(4)?,
            exit_status: r.get(5)?,
        })
    })?;
    Ok(Json(rows.collect::<Result<Vec<_>, _>>()?))
}
async fn preview(State(s): State<AppState>, Path(id): Path<String>) -> Result<Response, ApiError> {
    let p = load_project(&s, &id)?;
    let path = p
        .render_path
        .ok_or_else(|| ApiError::not_found("No render found"))?;
    let canonical = FsPath::new(&path).canonicalize()?;
    if !canonical.starts_with(s.workspace("renders").canonicalize()?) {
        return Err(ApiError::bad("Render path is outside workspace/renders"));
    }
    let file = tokio::fs::File::open(canonical).await?;
    let stream = tokio_util::io::ReaderStream::new(file);
    Ok((
        [
            (header::CONTENT_TYPE, "video/mp4"),
            (header::CONTENT_DISPOSITION, "inline"),
        ],
        axum::body::Body::from_stream(stream),
    )
        .into_response())
}
#[derive(Deserialize)]
struct ApprovalInput {
    decision: String,
    note: String,
}
#[derive(Serialize)]
struct ApprovalResult {
    project_id: String,
    approval_status: String,
    approval_note: String,
}
async fn approval(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<ApprovalInput>,
) -> Result<Json<ApprovalResult>, ApiError> {
    if !["approved", "rejected"].contains(&input.decision.as_str()) {
        return Err(ApiError::bad("decision must be approved or rejected"));
    }
    let p = load_project(&s, &id)?;
    let path = p
        .render_path
        .ok_or_else(|| ApiError::bad("Render the project before recording a decision"))?;
    let canonical = FsPath::new(&path).canonicalize()?;
    if !canonical.starts_with(s.workspace("renders").canonicalize()?) {
        return Err(ApiError::bad("Render path is outside workspace/renders"));
    }
    if !canonical.is_file() {
        return Err(ApiError::bad("Rendered file is missing"));
    }
    if input.decision == "approved" {
        let timeline = p
            .timeline
            .as_ref()
            .ok_or_else(|| ApiError::bad("Project timeline is missing"))?;
        for segment in &timeline.segments {
            ensure_asset_right(&s, &id, &segment.asset_id)?;
        }
        if let Some(music) = &timeline.music_asset_id {
            ensure_asset_right(&s, &id, music)?;
        }
    }
    s.db()?.execute("UPDATE projects SET approval_status=?1,approval_note=?2,status=?3,updated_at=?4 WHERE id=?5",params![input.decision,input.note,if input.decision=="approved"{"approved"}else{"rejected"},now(),id])?;
    s.db()?.execute("UPDATE jobs SET approval_status=?1,approval_note=?2 WHERE project_id=?3 AND output_path=?4",params![input.decision,input.note,id,path])?;
    Ok(Json(ApprovalResult {
        project_id: id,
        approval_status: input.decision,
        approval_note: input.note,
    }))
}

pub mod anyhow_free {
    pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
}
