use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{fs, path::Path, time::{SystemTime, UNIX_EPOCH}};
use tower::ServiceExt;
use youcash::{app, AppState};

fn epoch() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

// Seed only the trusted, completed render records for focused queue tests.
// The existing workflow tests independently exercise the actual FFmpeg renderer.
fn seed(root: &Path) {
    AppState::open(root).unwrap();
    let output = root.join("workspace/renders/approved.mp4");
    fs::write(&output, b"test-approved-render-artifact").unwrap();
    let timeline = json!({
        "version": 1,
        "project_id": "project",
        "output": {"width":1080,"height":1920,"fps":30,"duration_seconds":20},
        "hook":"Original test hook",
        "segments":[{"asset_id":"asset","source_in":0.0,"source_out":20.0,"timeline_start":0.0,"timeline_end":20.0}],
        "captions":[],"music_asset_id":null
    }).to_string();
    let db = Connection::open(root.join("workspace/youcash.db")).unwrap();
    db.execute(
        "INSERT INTO projects (id,title,channel_profile,status,target_duration,timeline_json,render_path,approval_status,created_at,updated_at) VALUES ('project','A short','pov_story','approved',20,?1,?2,'approved','1','1')",
        params![timeline, output.to_string_lossy()],
    ).unwrap();
    db.execute(
        "INSERT INTO assets (id,project_id,file_name,path,duration,width,height,has_audio,source,rights_basis,allowed_platforms,commercial_use_allowed,review_status) VALUES ('asset','project','source.mp4','unused',20,1080,1920,1,'Original footage','original',?1,1,'approved')",
        [r#"["youtube"]"#],
    ).unwrap();
    db.execute(
        "INSERT INTO jobs (id,project_id,status,output_path,started_at,finished_at,render_config_json,approval_status) VALUES ('job','project','completed',?1,'1','1',?2,'approved')",
        params![output.to_string_lossy(), timeline],
    ).unwrap();
}

async fn call(router: &axum::Router, method: &str, uri: &str, data: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match data {
        Some(data) => {
            builder = builder.header("content-type", "application/json");
            Body::from(data.to_string())
        }
        None => Body::empty(),
    };
    let response = router.clone().oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn payload(platform: &str, scheduled_at: i64) -> Value {
    json!({
        "platform":platform, "title":"Test short", "description":"Original story",
        "scheduled_at":scheduled_at
    })
}

#[tokio::test]
async fn manual_queue_requires_exact_approval_platform_rights_and_future_date() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let router = app(AppState::open(dir.path()).unwrap());
    let endpoint = "/api/projects/project/publishing";
    let future = epoch() + 2 * 86_400;
    assert_eq!(call(&router,"POST",endpoint,Some(payload("instagram",future))).await.0,StatusCode::BAD_REQUEST);
    assert_eq!(call(&router,"POST",endpoint,Some(payload("youtube",epoch()-1))).await.0,StatusCode::BAD_REQUEST);
    let db = Connection::open(dir.path().join("workspace/youcash.db")).unwrap();
    db.execute("UPDATE assets SET expiry_date='2000-01-01' WHERE id='asset'",[]).unwrap();
    assert_ne!(call(&router,"POST",endpoint,Some(payload("youtube",future))).await.0,StatusCode::CREATED);
    // Valid today but not through the requested future publication date.
    db.execute("UPDATE assets SET expiry_date='9998-12-31' WHERE id='asset'",[]).unwrap();
    assert_eq!(call(&router,"POST",endpoint,Some(payload("youtube",253_402_300_799))).await.0,StatusCode::CONFLICT);
    db.execute("UPDATE assets SET expiry_date=NULL WHERE id='asset'",[]).unwrap();
    db.execute("UPDATE jobs SET approval_status=NULL WHERE id='job'",[]).unwrap();
    assert_eq!(call(&router,"POST",endpoint,Some(payload("youtube",future))).await.0,StatusCode::CONFLICT);
    db.execute("UPDATE jobs SET approval_status='approved' WHERE id='job'",[]).unwrap();

    let (status, entry) = call(&router,"POST",endpoint,Some(payload("youtube",future))).await;
    assert_eq!(status,StatusCode::CREATED,"{entry}");
    assert_eq!(entry["job_id"], "job");
    assert_eq!(entry["status"], "scheduled");
    assert_eq!(entry["auto_youtube"], false);
    let entry_id = entry["id"].as_str().unwrap();
    assert_eq!(call(&router,"POST",endpoint,Some(payload("youtube",future))).await.0,StatusCode::CONFLICT);
    let response = router.clone().oneshot(
        Request::builder().uri(format!("/api/publishing/{entry_id}/download")).body(Body::empty()).unwrap()
    ).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    assert_eq!(response.headers()["content-disposition"],"attachment; filename=\"approved-render.mp4\"");
    assert_eq!(response.into_body().collect().await.unwrap().to_bytes().as_ref(),b"test-approved-render-artifact");

    let router = app(AppState::open(dir.path()).unwrap());
    let (_, entries) = call(&router,"GET",endpoint,None).await;
    assert_eq!(entries[0]["id"],entry_id);
    db.execute("UPDATE projects SET approval_status=NULL,status='rendered' WHERE id='project'",[]).unwrap();
    let (_, entries) = call(&router,"GET",endpoint,None).await;
    assert_eq!(entries[0]["status"],"blocked");
    assert_eq!(call(&router,"GET",&format!("/api/publishing/{entry_id}/download"),None).await.0,StatusCode::CONFLICT);
    let (_, canceled) = call(&router,"POST",&format!("/api/publishing/{entry_id}/cancel"),Some(json!({}))).await;
    assert_eq!(canceled["status"],"canceled");
}

#[tokio::test]
async fn automatic_youtube_is_explicit_and_keeps_approval_gate() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let router = app(AppState::open(dir.path()).unwrap());
    let endpoint = "/api/projects/project/publishing";
    let future = epoch() + 86_400;
    let mut auto = payload("youtube", future);
    auto["auto_youtube"] = json!(true);
    assert_eq!(call(&router,"POST",endpoint,Some(auto.clone())).await.0,StatusCode::BAD_REQUEST);
    auto["youtube_made_for_kids"] = json!(false);
    auto["youtube_synthetic"] = json!(true);
    auto["scheduled_at"] = json!(epoch()+120);
    assert_eq!(call(&router,"POST",endpoint,Some(auto.clone())).await.0,StatusCode::BAD_REQUEST);
    auto["scheduled_at"] = json!(future);
    let (status, entry) = call(&router,"POST",endpoint,Some(auto)).await;
    assert_eq!(status,StatusCode::CREATED,"{entry}");
    assert_eq!(entry["auto_youtube"], true);
    assert_eq!(entry["youtube_made_for_kids"], false);
    assert_eq!(entry["youtube_synthetic"], true);
    assert_eq!(entry["status"], "scheduled");
    let (_, entries) = call(&router,"GET",endpoint,None).await;
    assert_eq!(entries[0]["auto_youtube"], true);
    assert!(entries[0].get("youtube_delivery").is_none());
}

#[tokio::test]
async fn manual_receipt_does_not_upload_and_detects_changed_artifact() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let router = app(AppState::open(dir.path()).unwrap());
    let endpoint = "/api/projects/project/publishing";
    let future = epoch() + 2 * 86_400;
    let (_, entry) = call(&router,"POST",endpoint,Some(payload("youtube",future))).await;
    let id = entry["id"].as_str().unwrap();
    let published_endpoint = format!("/api/publishing/{id}/published");
    assert_eq!(call(&router,"POST",&published_endpoint,Some(json!({"url":"https://example.com/a"}))).await.0,StatusCode::BAD_REQUEST);
    let (_, published) = call(&router,"POST",&published_endpoint,Some(json!({"url":"https://youtu.be/abc_DEF"}))).await;
    assert_eq!(published["status"],"published");
    assert_eq!(published["published_url"],"https://youtu.be/abc_DEF");
    assert_eq!(call(&router,"POST",endpoint,Some(payload("youtube",future))).await.0,StatusCode::CONFLICT);
    let db = Connection::open(dir.path().join("workspace/youcash.db")).unwrap();
    db.execute("UPDATE assets SET allowed_platforms=?1 WHERE id='asset'", [r#"["youtube","instagram"]"#]).unwrap();
    let (status, entry) = call(&router,"POST",endpoint,Some(payload("instagram",future))).await;
    assert_eq!(status,StatusCode::CREATED,"{entry}");
    let id = entry["id"].as_str().unwrap();
    fs::write(dir.path().join("workspace/renders/approved.mp4"), b"changed").unwrap();
    assert_eq!(call(&router,"GET",&format!("/api/publishing/{id}/download"),None).await.0,StatusCode::CONFLICT);
    let (_, entries) = call(&router,"GET",endpoint,None).await;
    assert!(entries.as_array().unwrap().iter().any(|e| e["id"]==id && e["status"]=="blocked"));
}
