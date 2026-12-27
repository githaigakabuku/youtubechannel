use axum::{
    extract::{DefaultBodyLimit, Path, State},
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
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
mod analysis;
mod assets;
mod director;
mod jobs;
mod projects;
mod publishing;
mod render;
mod timeline;
pub(crate) use assets::{
    allowed_asset_root, asset_preview, get_style_reference, list_assets, media_content_type,
    probe_media, scan_assets, style_reference_preview, supported_extension, trusted_local_roots,
    update_rights, upload_asset, upload_style_reference,
};
pub use assets::{Asset, RightsUpdate};
pub(crate) use jobs::{
    approval, get_job, list_jobs, preview, render_project, save_timeline, valid_date,
};
pub(crate) use projects::{
    create_project, ensure_project, get_project, list_projects, load_project,
};
pub use projects::{CreateProject, Project};
pub use timeline::{validate_timeline, Caption, OutputProfile, Segment, Timeline, TimelineStyle};

#[derive(Clone)]
pub struct AppState {
    pub(crate) db: Arc<Mutex<Connection>>,
    pub(crate) root: Arc<PathBuf>,
    pub(crate) analysis_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) openai_config: Arc<Mutex<Option<ProviderConfig>>>,
}

pub(crate) struct ProviderConfig {
    pub(crate) api_key: String,
    pub(crate) model: String,
    pub(crate) max_cost_usd: f64,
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
        db.execute_batch(include_str!("../migrations/0002_long_source.sql"))?;
        ensure_column(&db, "jobs", "exit_status", "INTEGER")?;
        ensure_column(&db, "jobs", "approval_status", "TEXT")?;
        ensure_column(&db, "jobs", "approval_note", "TEXT")?;
        ensure_column(
            &db,
            "analysis_jobs",
            "ranking_mode",
            "TEXT NOT NULL DEFAULT 'local'",
        )?;
        db.execute_batch(include_str!("../migrations/0003_publish_queue.sql"))?;
        // Existing plans remain manual; auto delivery requires explicit opt-in.
        ensure_column(&db, "publish_queue", "auto_youtube", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(&db, "publish_queue", "youtube_made_for_kids", "INTEGER")?;
        ensure_column(&db, "publish_queue", "youtube_synthetic", "INTEGER")?;
        let recovery_time = now();
        db.execute(
            "UPDATE analysis_jobs SET state='queued',updated_at=?1 WHERE state='running'",
            [&recovery_time],
        )?;
        db.execute("UPDATE jobs SET status='failed',error='Render interrupted by server restart',finished_at=?1 WHERE status IN ('queued','validating','rendering')",[&recovery_time])?;
        db.execute(
            "UPDATE projects SET status='draft',updated_at=?1 WHERE status='rendering'",
            [&recovery_time],
        )?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            root: Arc::new(root),
            analysis_slots: Arc::new(tokio::sync::Semaphore::new(1)),
            openai_config: Arc::new(Mutex::new(None)),
        })
    }

    pub(crate) fn db(&self) -> Result<std::sync::MutexGuard<'_, Connection>, ApiError> {
        self.db
            .lock()
            .map_err(|_| ApiError::internal("Database lock was poisoned"))
    }

    pub(crate) fn workspace(&self, name: &str) -> PathBuf {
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
    analysis::resume_queued(state.clone());
    Router::new()
        .route("/health", get(health))
        .route("/api/workspace", get(workspace_summary))
        .route("/api/projects", get(list_projects).post(create_project))
        .route("/api/projects/{id}", get(get_project))
        .route("/api/projects/{id}/assets", get(list_assets))
        .route("/api/projects/{id}/assets/scan", post(scan_assets))
        .route("/api/projects/{id}/assets/upload", post(upload_asset))
        .merge(analysis::router())
        .merge(director::router())
        .merge(publishing::router())
        .route(
            "/api/projects/{id}/style-reference",
            get(get_style_reference).post(upload_style_reference),
        )
        .route(
            "/api/projects/{id}/style-reference/preview",
            get(style_reference_preview),
        )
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
        .layer(DefaultBodyLimit::max(513 * 1024 * 1024))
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
    pub(crate) exit_status: Option<i32>,
}
impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            exit_status: None,
        }
    }
    pub(crate) fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
    pub(crate) fn internal(message: impl Into<String>) -> Self {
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

pub(crate) fn now() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string()
}
pub(crate) fn current_date() -> String {
    date_for_epoch(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
}
pub(crate) fn date_for_epoch(seconds: u64) -> String {
    let days = seconds / 86_400;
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

pub(crate) fn check_rights(
    status: &str,
    platforms: &str,
    expiry: Option<&str>,
    commercial: bool,
) -> Result<(), ApiError> {
    check_rights_for_platform(status, platforms, expiry, commercial, "youtube")
}
pub(crate) fn check_rights_for_platform(
    status: &str,
    platforms: &str,
    expiry: Option<&str>,
    commercial: bool,
    platform: &str,
) -> Result<(), ApiError> {
    if status != "approved" {
        return Err(ApiError::bad(format!(
            "Asset rights are not approved: {status}"
        )));
    }
    let allowed: Vec<String> = serde_json::from_str(platforms).unwrap_or_default();
    if !allowed.iter().any(|p| p == platform) {
        let label = if platform == "youtube" {
            "YouTube"
        } else {
            platform
        };
        return Err(ApiError::bad(format!("Asset is not cleared for {label}")));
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
pub(crate) fn escape_filter_path(path: &FsPath) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace(':', "\\:")
        .replace('\'', "\\'")
        .replace(',', "\\,")
}

pub mod anyhow_free {
    pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
}
