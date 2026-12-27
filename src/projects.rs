use crate::{now, ApiError, AppState, Timeline};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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

pub(crate) async fn create_project(
    State(s): State<AppState>,
    Json(input): Json<CreateProject>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    let title = input.title.trim();
    if title.is_empty() || title.len() > 120 {
        return Err(ApiError::bad("Title must contain 1–120 characters"));
    }
    let max_duration = if input.channel_profile == "documentary" { 3600 } else { 180 };
    if !(20..=max_duration).contains(&input.target_duration) {
        return Err(ApiError::bad(
            format!("Target duration must be between 20 and {max_duration} seconds"),
        ));
    }
    let id = Uuid::new_v4().to_string();
    let stamp = now();
    s.db()?.execute("INSERT INTO projects (id,title,channel_profile,status,target_duration,created_at,updated_at) VALUES (?1,?2,?3,'draft',?4,?5,?5)", params![id,title,input.channel_profile,input.target_duration,stamp])?;
    let project = load_project(&s, &id)?;
    Ok((StatusCode::CREATED, Json(project)))
}
pub(crate) async fn list_projects(
    State(s): State<AppState>,
) -> Result<Json<Vec<Project>>, ApiError> {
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
pub(crate) async fn get_project(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Project>, ApiError> {
    Ok(Json(load_project(&s, &id)?))
}
pub(crate) fn load_project(s: &AppState, id: &str) -> Result<Project, ApiError> {
    let db = s.db()?;
    let row = db.query_row("SELECT id,title,channel_profile,status,target_duration,timeline_json,render_path,approval_status,approval_note,created_at,updated_at FROM projects WHERE id=?1", [id], |r| {
        let timeline: Option<String> = r.get(5)?;
        Ok(Project { id:r.get(0)?, title:r.get(1)?, channel_profile:r.get(2)?, status:r.get(3)?, target_duration:r.get(4)?, timeline: timeline.and_then(|v| serde_json::from_str(&v).ok()), render_path:r.get(6)?, approval_status:r.get(7)?, approval_note:r.get(8)?, created_at:r.get(9)?, updated_at:r.get(10)? })
    }).optional()?.ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(row)
}
pub(crate) fn ensure_project(s: &AppState, id: &str) -> Result<(), ApiError> {
    load_project(s, id).map(|_| ())
}
