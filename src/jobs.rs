use super::*;

pub(crate) async fn save_timeline(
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

#[derive(Serialize)]
pub(crate) struct Job {
    id: String,
    project_id: String,
    status: String,
    output_path: String,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_status: Option<i32>,
}
pub(crate) async fn render_project(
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
    let output = s.workspace("renders").join(format!(
        "{}-{job_id}.mp4",
        render::safe_stem(&project.title)
    ));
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
            render::render_to_file(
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

fn ensure_asset_right(s: &AppState, project_id: &str, asset_id: &str) -> Result<(), ApiError> {
    let record:Option<(String,String,Option<String>,bool)>=s.db()?.query_row("SELECT review_status,allowed_platforms,expiry_date,commercial_use_allowed FROM assets WHERE id=?1 AND project_id=?2",params![asset_id,project_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get::<_,i64>(3)?!=0))).optional()?;
    let (status, platforms, expiry, commercial) =
        record.ok_or_else(|| ApiError::bad("Timeline references an unknown asset"))?;
    check_rights(&status, &platforms, expiry.as_deref(), commercial)
}
pub(crate) fn valid_date(value: &str) -> bool {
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

pub(crate) async fn get_job(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Job>, ApiError> {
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
pub(crate) async fn list_jobs(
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
pub(crate) async fn preview(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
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
pub(crate) struct ApprovalInput {
    decision: String,
    note: String,
}
#[derive(Serialize)]
pub(crate) struct ApprovalResult {
    project_id: String,
    approval_status: String,
    approval_note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    export_path: Option<String>,
}
fn export_directory(s: &AppState) -> PathBuf {
    if let Ok(dir) = std::env::var("YOUCASH_EXPORT_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| PathBuf::from(home).join("Downloads"))
        .unwrap_or_else(|| s.workspace("exports"))
}
fn export_approved_render(
    s: &AppState,
    project: &Project,
    render: &FsPath,
    stamp: &str,
) -> Result<PathBuf, ApiError> {
    let dir = export_directory(s);
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!(
        "{}-{}-{}.mp4",
        render::safe_stem(&project.title),
        project.id.chars().take(8).collect::<String>(),
        stamp
    ));
    fs::copy(render, &file)?;
    Ok(file)
}
pub(crate) async fn approval(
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
        .clone()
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
    let stamp = now();
    let export_path = if input.decision == "approved" {
        Some(export_approved_render(&s, &p, &canonical, &stamp)?)
    } else {
        None
    };
    s.db()?.execute("UPDATE projects SET approval_status=?1,approval_note=?2,status=?3,updated_at=?4 WHERE id=?5",params![input.decision,input.note,if input.decision=="approved"{"approved"}else{"rejected"},stamp,id])?;
    s.db()?.execute("UPDATE jobs SET approval_status=?1,approval_note=?2 WHERE project_id=?3 AND output_path=?4",params![input.decision,input.note,id,path])?;
    Ok(Json(ApprovalResult {
        project_id: id,
        approval_status: input.decision,
        approval_note: input.note,
        export_path: export_path.map(|path| path.to_string_lossy().to_string()),
    }))
}
