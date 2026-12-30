//! Director Mode delegates to the existing local Python documentary producer.
//! Only fixed actions, UUID directories and JSON input can reach the worker.
use crate::{ApiError, AppState};
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{fs, io::Write, path::PathBuf, process::{Command, Stdio}};
use uuid::Uuid;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/production", get(production))
        .route("/api/director", get(list).post(create))
        .route("/api/director/{id}", get(detail))
        .route("/api/director/{id}/{action}", post(action))
        .route("/api/director/{id}/media/{kind}", get(media))
        .route("/api/director/{id}/thumb/{version}/{slot}", get(thumbnail))
        .layer(DefaultBodyLimit::max(1024 * 1024))
}

fn validate_id(id: &str) -> Result<(), ApiError> {
    if Uuid::parse_str(id).map(|u| u.to_string() == id).unwrap_or(false) {
        Ok(())
    } else {
        Err(ApiError::bad("Invalid director project ID"))
    }
}

async fn run(s: AppState, action: &'static str, id: Option<String>, input: Value)
    -> Result<Json<Value>, ApiError>
{
    if let Some(id) = id.as_deref() { validate_id(id)?; }
    let result = tokio::task::spawn_blocking(move || -> Result<Value, ApiError> {
        let script = s.root.join("scripts").join("director.py");
        let mut command = Command::new("python3");
        command.arg(script).arg(action).current_dir(s.root.as_path());
        if let Some(id) = id { command.arg("--id").arg(id); }
        let bytes = serde_json::to_vec(&input).map_err(|e| ApiError::bad(e.to_string()))?;
        if bytes.len() > 1024 * 1024 { return Err(ApiError::bad("Director request too large")); }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|_| ApiError::internal("Could not start local Python 3 director"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&bytes)?;
        }
        let out = child.wait_with_output()?;
        let value: Value = serde_json::from_slice(&out.stdout)
            .map_err(|_| ApiError::internal("Director worker returned an invalid response. Check Python and the configuration."))?;
        if !out.status.success() {
            return Err(ApiError::bad(value.get("error").and_then(Value::as_str).unwrap_or("Director operation failed")));
        }
        Ok(value)
    }).await.map_err(|_| ApiError::internal("Director request interrupted"))??;
    Ok(Json(result))
}

async fn production(State(s): State<AppState>) -> Result<Json<Value>, ApiError> {
    run(s, "production", None, json!({})).await
}

async fn list(State(s): State<AppState>) -> Result<Json<Value>, ApiError> {
    run(s, "list", None, json!({})).await
}
async fn create(State(s): State<AppState>, Json(input): Json<Value>) -> Result<Json<Value>, ApiError> {
    run(s, "create", None, input).await
}
async fn detail(State(s): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    run(s, "get", Some(id), json!({})).await
}
async fn action(State(s): State<AppState>, Path((id, action)): Path<(String, String)>,
    Json(input): Json<Value>) -> Result<Json<Value>, ApiError> {
    let fixed = match action.as_str() {
        "save" => "save",
        "save_plan" => "save_plan",
        "approve_plan" => "approve_plan",
        "research" => "research",
        "generate" => "generate",
        "preview" => "preview",
        "render" => "render",
        "register" => "register",
        "thumbnails" => "thumbnails",
        "select_thumbnail" => "select_thumbnail",
        "import_thumbnail_art" => "import_thumbnail_art",
        "clear_thumbnail_art" => "clear_thumbnail_art",
        _ => return Err(ApiError::bad("Unknown director action"))
    };
    run(s, fixed, Some(id), input).await
}

// Default generated masters are in the existing inbox. An external disk is
// an explicit administrator-selected root and is never created implicitly.
pub(crate) fn configured_root() -> Option<PathBuf> {
    std::env::var_os("YOUCASH_DIRECTOR_DIR").map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir()).and_then(|p| p.canonicalize().ok())
}
fn root(s: &AppState) -> Result<PathBuf, ApiError> {
    if std::env::var_os("YOUCASH_DIRECTOR_DIR").is_some() {
        return configured_root().ok_or_else(|| ApiError::bad("Director storage drive is not mounted"));
    }
    Ok(s.workspace("inbox").join("director").canonicalize()?)
}
async fn media(State(s): State<AppState>, Path((id, kind)): Path<(String, String)>,
               headers: HeaderMap) -> Result<Response, ApiError> {
    validate_id(&id)?;
    let root = root(&s)?;
    let dir = root.join(&id);
    if fs::symlink_metadata(&dir)?.file_type().is_symlink() || dir.canonicalize()?.parent() != Some(root.as_path()) {
        return Err(ApiError::bad("Invalid director directory"));
    }
    let dir = dir.canonicalize()?;
    let (name, ready) = match kind.as_str() {
        "preview" => ("preview.mp4", "preview_ready"),
        "master" => ("documentary.mp4", "render_ready"),
        _ => return Err(ApiError::bad("Unknown director media"))
    };
    let metadata: Value = serde_json::from_slice(&fs::read(dir.join("director.json"))?)
        .map_err(|_| ApiError::bad("Invalid director metadata"))?;
    if metadata.get(ready).and_then(Value::as_bool) != Some(true) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "No current video. Render it first."));
    }
    let file = dir.join("media").join(name).canonicalize()?;
    if !file.starts_with(&dir) || !file.is_file() {
        return Err(ApiError::bad("Media file is outside its director folder"));
    }
    crate::analysis::stream_media(file, headers).await
}

// Only the current generated set is served; never expose caller-supplied paths.
async fn thumbnail(State(s): State<AppState>, Path((id, version, slot)): Path<(String, String, u8)>)
    -> Result<Response, ApiError>
{
    validate_id(&id)?;
    validate_id(&version)?;
    if !(1..=3).contains(&slot) { return Err(ApiError::bad("Invalid thumbnail slot")); }
    let root = root(&s)?;
    let dir = root.join(&id);
    if fs::symlink_metadata(&dir)?.file_type().is_symlink() || dir.canonicalize()?.parent() != Some(root.as_path()) {
        return Err(ApiError::bad("Invalid director directory"));
    }
    let dir = dir.canonicalize()?;
    let metadata: Value = serde_json::from_slice(&fs::read(dir.join("director.json"))?)
        .map_err(|_| ApiError::bad("Invalid director metadata"))?;
    if metadata.pointer("/thumbnail_set/version").and_then(Value::as_str) != Some(version.as_str()) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "Thumbnail set changed. Reload Director."));
    }
    let file = dir.join("thumbnails").join(version).join(format!("thumbnail-{slot}.jpg")).canonicalize()?;
    if !file.starts_with(&dir) || !file.is_file() || fs::metadata(&file)?.len() > 2 * 1024 * 1024 {
        return Err(ApiError::bad("Invalid thumbnail image"));
    }
    let bytes = tokio::fs::read(file).await?;
    Ok(Response::builder().header("content-type","image/jpeg")
        .header("cache-control","no-store").body(axum::body::Body::from(bytes))
        .map_err(|e| ApiError::internal(e.to_string()))?)
}
