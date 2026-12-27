//! Approved-render publishing handoffs, with opt-in delivery by the local
//! YouTube worker. OAuth credentials and outbound calls never enter this API.
use super::*;

#[derive(Clone, Debug, Serialize)]
struct PublishEntry {
    id: String,
    project_id: String,
    job_id: String,
    platform: String,
    title: String,
    description: String,
    scheduled_at: i64,
    status: String,
    error: Option<String>,
    published_url: Option<String>,
    #[serde(skip_serializing)]
    output_size: i64,
    #[serde(skip_serializing)]
    output_modified_ns: i64,
    created_at: i64,
    updated_at: i64,
    auto_youtube: bool,
    youtube_made_for_kids: Option<bool>,
    youtube_synthetic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    youtube_delivery: Option<String>,
}

#[derive(Deserialize)]
struct CreateEntry {
    platform: String,
    title: String,
    #[serde(default)]
    description: String,
    scheduled_at: i64,
    #[serde(default)]
    auto_youtube: bool,
    youtube_made_for_kids: Option<bool>,
    youtube_synthetic: Option<bool>,
}

#[derive(Deserialize)]
struct PublishedInput {
    url: String,
}

struct ApprovedRender {
    job_id: String,
    path: PathBuf,
    size: i64,
    modified_ns: i64,
}

const ENTRY_FIELDS: &str = "id,project_id,job_id,platform,title,description,scheduled_at,status,error,published_url,output_size,output_modified_ns,created_at,updated_at,auto_youtube,youtube_made_for_kids,youtube_synthetic";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{id}/publishing",
            get(list_entries).post(create_entry),
        )
        .route("/api/publishing/{id}/download", get(download))
        .route("/api/publishing/{id}/cancel", post(cancel))
        .route("/api/publishing/{id}/published", post(published))
}

fn epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

fn read_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<PublishEntry> {
    Ok(PublishEntry {
        id: row.get(0)?,
        project_id: row.get(1)?,
        job_id: row.get(2)?,
        platform: row.get(3)?,
        title: row.get(4)?,
        description: row.get(5)?,
        scheduled_at: row.get(6)?,
        status: row.get(7)?,
        error: row.get(8)?,
        published_url: row.get(9)?,
        output_size: row.get(10)?,
        output_modified_ns: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        auto_youtube: row.get::<_, i64>(14)? != 0,
        youtube_made_for_kids: row.get::<_, Option<i64>>(15)?.map(|v| v != 0),
        youtube_synthetic: row.get::<_, Option<i64>>(16)?.map(|v| v != 0),
        youtube_delivery: None,
    })
}

fn load_entry(db: &Connection, id: &str) -> Result<PublishEntry, ApiError> {
    db.query_row(
        &format!("SELECT {ENTRY_FIELDS} FROM publish_queue WHERE id=?1"),
        [id],
        read_entry,
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found("Publishing handoff not found"))
}

fn fingerprint(metadata: &fs::Metadata) -> Result<(i64, i64), ApiError> {
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(conflict("Approved render is missing or empty"));
    }
    let size = i64::try_from(metadata.len())
        .map_err(|_| conflict("Approved render is too large to track"))?;
    let modified_ns = metadata
        .modified()
        .map_err(|_| conflict("Cannot verify the approved render's file timestamp"))?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| conflict("Cannot verify the approved render's file timestamp"))?
        .as_nanos();
    let modified_ns = i64::try_from(modified_ns)
        .map_err(|_| conflict("Cannot verify the approved render's file timestamp"))?;
    Ok((size, modified_ns))
}

fn validate_asset(
    db: &Connection,
    project_id: &str,
    asset_id: &str,
    platform: &str,
    required_date: &str,
) -> Result<(), ApiError> {
    let rights: Option<(String, String, Option<String>, bool)> = db
        .query_row(
            "SELECT review_status,allowed_platforms,expiry_date,commercial_use_allowed FROM assets WHERE id=?1 AND project_id=?2",
            params![asset_id, project_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)),
        )
        .optional()?;
    let (status, platforms, expiry, commercial) =
        rights.ok_or_else(|| conflict("Timeline references a missing asset"))?;
    // Keep the existing YouTube-specific production gate; Instagram handoffs
    // additionally require Instagram clearance. Neither gate is relaxed.
    check_rights(&status, &platforms, expiry.as_deref(), commercial)?;
    check_rights_for_platform(&status, &platforms, expiry.as_deref(), commercial, platform)?;
    if let Some(date) = expiry {
        if !valid_date(&date) || date.as_str() < required_date {
            return Err(conflict("Asset permission expires before the planned publication date"));
        }
    }
    Ok(())
}

fn validate_render(
    db: &Connection,
    s: &AppState,
    project_id: &str,
    platform: &str,
    scheduled_at: i64,
    expected: Option<&PublishEntry>,
) -> Result<ApprovedRender, ApiError> {
    let record: Option<(String, Option<String>, Option<String>, Option<String>)> = db
        .query_row(
            "SELECT status,approval_status,render_path,timeline_json FROM projects WHERE id=?1",
            [project_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let (status, approval, render_path, timeline_json) =
        record.ok_or_else(|| ApiError::not_found("Project not found"))?;
    if status != "approved" || approval.as_deref() != Some("approved") {
        return Err(conflict("Approve the current render before scheduling a handoff"));
    }
    let render_path = render_path.ok_or_else(|| conflict("Approved render is missing"))?;
    let timeline_json = timeline_json.ok_or_else(|| conflict("Project timeline is missing"))?;
    let timeline: Timeline = serde_json::from_str(&timeline_json)
        .map_err(|_| conflict("Current project timeline is invalid"))?;
    if timeline.project_id != project_id || timeline.segments.is_empty() {
        return Err(conflict("Current project timeline is invalid"));
    }
    let job: Option<(String, String)> = db.query_row(
        "SELECT id,render_config_json FROM jobs WHERE project_id=?1 AND output_path=?2 AND status='completed' AND approval_status='approved'",
        params![project_id,render_path],
        |r| Ok((r.get(0)?,r.get(1)?)),
    ).optional()?;
    let (job_id, render_config) =
        job.ok_or_else(|| conflict("The exact current render job must be completed and approved"))?;
    let rendered_timeline: serde_json::Value = serde_json::from_str(&render_config)
        .map_err(|_| conflict("Approved render configuration is invalid"))?;
    let current_timeline: serde_json::Value = serde_json::from_str(&timeline_json)
        .map_err(|_| conflict("Current project timeline is invalid"))?;
    if rendered_timeline != current_timeline {
        return Err(conflict("The timeline has changed since the approved render"));
    }

    let required_date = date_for_epoch(scheduled_at.max(epoch()) as u64);
    for segment in &timeline.segments {
        validate_asset(db, project_id, &segment.asset_id, platform, &required_date)?;
    }
    if let Some(music) = &timeline.music_asset_id {
        validate_asset(db, project_id, music, platform, &required_date)?;
    }

    let root = s
        .workspace("renders")
        .canonicalize()
        .map_err(|_| conflict("Render directory is missing"))?;
    let path = FsPath::new(&render_path)
        .canonicalize()
        .map_err(|_| conflict("Approved render file is missing"))?;
    if !path.starts_with(root)
        || path.extension().and_then(|e| e.to_str()) != Some("mp4")
    {
        return Err(conflict("Approved render must be an MP4 inside workspace/renders"));
    }
    let (size, modified_ns) = fingerprint(
        &fs::metadata(&path).map_err(|_| conflict("Approved render file is missing"))?,
    )?;
    if let Some(expected) = expected {
        if expected.job_id != job_id
            || expected.output_size != size
            || expected.output_modified_ns != modified_ns
        {
            return Err(conflict("Approved render has changed; review and schedule a new handoff"));
        }
    }
    Ok(ApprovedRender {
        job_id,
        path,
        size,
        modified_ns,
    })
}

fn revalidate(
    db: &Connection,
    s: &AppState,
    entry: &PublishEntry,
) -> Result<ApprovedRender, ApiError> {
    if entry.status != "scheduled" {
        return Err(conflict("Only scheduled handoffs may be delivered"));
    }
    match validate_render(
        db,
        s,
        &entry.project_id,
        &entry.platform,
        entry.scheduled_at,
        Some(entry),
    ) {
        Ok(render) => Ok(render),
        Err(e) if e.status != StatusCode::INTERNAL_SERVER_ERROR => {
            db.execute(
                "UPDATE publish_queue SET status='blocked',error=?1,updated_at=?2 WHERE id=?3 AND status='scheduled'",
                params![e.to_string(), epoch(), entry.id],
            )?;
            Err(e)
        }
        Err(e) => Err(e),
    }
}

async fn list_entries(
    State(s): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<PublishEntry>>, ApiError> {
    let db = s.db()?;
    let exists: i64 = db.query_row(
        "SELECT COUNT(*) FROM projects WHERE id=?1",
        [&project_id],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Err(ApiError::not_found("Project not found"));
    }
    let mut stmt = db.prepare(&format!(
        "SELECT {ENTRY_FIELDS} FROM publish_queue WHERE project_id=?1 ORDER BY scheduled_at,created_at"
    ))?;
    let rows = stmt.query_map([&project_id], read_entry)?;
    let mut entries = rows.collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    // The separate worker writes only sanitized state here, never OAuth tokens
    // or resumable session URLs. Ignore unavailable or malformed reports.
    let report = fs::read(s.workspace("jobs").join("youtube-status.json"))
        .ok().filter(|v| v.len() <= 1_048_576)
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok());
    for entry in &mut entries {
        if entry.status == "scheduled" {
            if let Err(e) = revalidate(&db, &s, entry) {
                if e.status == StatusCode::INTERNAL_SERVER_ERROR {
                    return Err(e);
                }
                *entry = load_entry(&db, &entry.id)?;
            }
        }
        if entry.auto_youtube {
            entry.youtube_delivery = report.as_ref()
                .and_then(|r| r.get(&entry.id))
                .and_then(|r| r.as_str())
                .filter(|v| ["uploading", "private", "scheduled_on_youtube", "published_verified", "canceled_on_youtube", "needs_review", "waiting_for_processing", "waiting_for_daily_slot", "missed_time", "error"].contains(v))
                .map(str::to_owned);
        }
    }
    Ok(Json(entries))
}

async fn create_entry(
    State(s): State<AppState>,
    Path(project_id): Path<String>,
    Json(input): Json<CreateEntry>,
) -> Result<(StatusCode, Json<PublishEntry>), ApiError> {
    if !["youtube", "instagram"].contains(&input.platform.as_str()) {
        return Err(ApiError::bad("Platform must be youtube or instagram"));
    }
    let title = input.title.trim();
    let description = input.description.trim();
    if title.is_empty() || title.chars().count() > 100 || title.chars().any(char::is_control) {
        return Err(ApiError::bad("Title must contain 1–100 characters without control characters"));
    }
    let limit = if input.platform == "instagram" { 2_200 } else { 5_000 };
    if description.chars().count() > limit
        || description.chars().any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return Err(ApiError::bad(format!("Description must contain at most {limit} characters")));
    }
    let stamp = epoch();
    if input.scheduled_at <= stamp || input.scheduled_at > 253_402_300_799 {
        return Err(ApiError::bad("Schedule must be a valid future UTC Unix timestamp in seconds"));
    }
    if input.auto_youtube && (input.platform != "youtube" || input.youtube_made_for_kids.is_none() || input.youtube_synthetic.is_none() || input.scheduled_at < stamp + 600) {
        return Err(ApiError::bad("Automatic YouTube delivery requires an explicit audience and synthetic-content choice and a release at least ten minutes away"));
    }

    let db = s.db()?;
    let render = validate_render(
        &db,
        &s,
        &project_id,
        &input.platform,
        input.scheduled_at,
        None,
    )?;
    let duplicates: i64 = db.query_row(
        "SELECT COUNT(*) FROM publish_queue WHERE job_id=?1 AND platform=?2 AND status IN ('scheduled','published')",
        params![render.job_id,input.platform],
        |r| r.get(0),
    )?;
    if duplicates != 0 {
        return Err(conflict("An active or published handoff already exists for this render and platform"));
    }
    let id = Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO publish_queue (id,project_id,job_id,platform,title,description,scheduled_at,status,output_size,output_modified_ns,created_at,updated_at,auto_youtube,youtube_made_for_kids,youtube_synthetic) VALUES (?1,?2,?3,?4,?5,?6,?7,'scheduled',?8,?9,?10,?10,?11,?12,?13)",
        params![id,project_id,render.job_id,input.platform,title,description,input.scheduled_at,render.size,render.modified_ns,stamp,input.auto_youtube,input.youtube_made_for_kids,input.youtube_synthetic],
    )?;
    Ok((StatusCode::CREATED, Json(load_entry(&db, &id)?)))
}

async fn cancel(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<PublishEntry>, ApiError> {
    let db = s.db()?;
    let entry = load_entry(&db, &id)?;
    if !["scheduled", "blocked"].contains(&entry.status.as_str()) {
        return Err(conflict("Only scheduled or blocked handoffs can be canceled"));
    }
    db.execute(
        "UPDATE publish_queue SET status='canceled',error=NULL,updated_at=?1 WHERE id=?2",
        params![epoch(),id],
    )?;
    Ok(Json(load_entry(&db, &id)?))
}

fn valid_published_url(url: &str, platform: &str) -> bool {
    if url.len() > 2_048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    // No outbound network calls. Recognize only standard platform video links;
    // never treat a URL from the user as an upload result verified by the app.
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    let id_ok = |id: &str| {
        !id.is_empty()
            && id.len() <= 128
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let path_only = path.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    match (platform, host) {
        ("youtube", "youtu.be") => id_ok(path_only),
        ("youtube", "www.youtube.com" | "youtube.com" | "m.youtube.com") => {
            if let Some(id) = path_only.strip_prefix("shorts/") {
                id_ok(id)
            } else if let Some(query) = path.strip_prefix("watch?") {
                query.split('#').next().unwrap_or("").split('&').any(|p| p.strip_prefix("v=").is_some_and(id_ok))
            } else {
                false
            }
        }
        ("instagram", "www.instagram.com" | "instagram.com") => {
            path_only.strip_prefix("reel/").or_else(|| path_only.strip_prefix("p/")).is_some_and(id_ok)
        }
        _ => false,
    }
}

async fn published(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<PublishedInput>,
) -> Result<Json<PublishEntry>, ApiError> {
    let db = s.db()?;
    let entry = load_entry(&db, &id)?;
    let url = input.url.trim();
    if !valid_published_url(url, &entry.platform) {
        return Err(ApiError::bad("Enter a valid HTTPS video link on the selected platform"));
    }
    revalidate(&db, &s, &entry)?;
    db.execute(
        "UPDATE publish_queue SET status='published',published_url=?1,error=NULL,updated_at=?2 WHERE id=?3 AND status='scheduled'",
        params![url,epoch(),id],
    )?;
    Ok(Json(load_entry(&db, &id)?))
}

async fn download(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let file = {
        let db = s.db()?;
        let entry = load_entry(&db, &id)?;
        let render = revalidate(&db, &s, &entry)?;
        let file = fs::File::open(render.path)
            .map_err(|_| conflict("Approved render file is missing"))?;
        let (size, modified_ns) = fingerprint(
            &file.metadata().map_err(|_| conflict("Cannot verify the render file"))?,
        )?;
        if size != render.size || modified_ns != render.modified_ns {
            db.execute(
                "UPDATE publish_queue SET status='blocked',error='Render file changed',updated_at=?1 WHERE id=?2 AND status='scheduled'",
                params![epoch(),id],
            )?;
            return Err(conflict("Render file changed before delivery"));
        }
        file
    };
    let stream = tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file));
    Ok((
        [
            (header::CONTENT_TYPE, "video/mp4"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"approved-render.mp4\""),
            (header::CACHE_CONTROL, "no-store"),
        ],
        axum::body::Body::from_stream(stream),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_links_are_platform_specific_https_video_urls() {
        assert!(valid_published_url("https://www.youtube.com/watch?v=abc_DEF-1", "youtube"));
        assert!(valid_published_url("https://youtu.be/abcDEF?si=example", "youtube"));
        assert!(valid_published_url("https://www.youtube.com/shorts/abc", "youtube"));
        assert!(valid_published_url("https://www.instagram.com/reel/a-b_C/", "instagram"));
        for (url, platform) in [
            ("http://youtube.com/watch?v=abc", "youtube"),
            ("https://youtube.com.evil.test/watch?v=abc", "youtube"),
            ("https://youtu.be/abc", "instagram"),
            ("https://instagram.com/", "instagram"),
            ("https://www.youtube.com/watch?v=", "youtube"),
            ("https://www.youtube.com/@name", "youtube"),
            ("https://www.instagram.com/reel/a b", "instagram"),
        ] {
            assert!(!valid_published_url(url, platform), "{url}");
        }
    }
}
