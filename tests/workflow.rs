use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{fs, process::Command};
use tempfile::tempdir;
use tower::ServiceExt;
use youcash::{app, AppState};

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    let body = if let Some(value) = body {
        request = request.header("content-type", "application/json");
        Body::from(value.to_string())
    } else {
        Body::empty()
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

async fn wait_for_job(app: &axum::Router, job_id: &str) -> Value {
    let mut job = Value::Null;
    for _ in 0..300 {
        let (_, next) = call(app, "GET", &format!("/api/jobs/{job_id}"), None).await;
        let running = matches!(
            next["status"].as_str(),
            Some("queued" | "validating" | "rendering")
        );
        job = next;
        if !running {
            return job;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    job
}

fn make_test_clip(path: &std::path::Path) {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=30:duration=20",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=20",
            "-shortest",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(path)
        .output()
        .expect("FFmpeg must be installed to run the full render test");
    assert!(
        output.status.success(),
        "test clip generation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn make_test_music(path: &std::path::Path) {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=220:sample_rate=48000:duration=20",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(path)
        .output()
        .expect("FFmpeg must be installed to create test music");
    assert!(
        output.status.success(),
        "test music generation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn create_scan_rights_render_preview_and_approval_work_end_to_end() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for directory in ["inbox", "projects", "renders", "temp"] {
        fs::create_dir_all(root.join("workspace").join(directory)).unwrap();
    }
    let clip = root.join("workspace/inbox/authorized-test.mp4");
    make_test_clip(&clip);
    let state = AppState::open(root).unwrap();
    let application = app(state);
    let (status, workspace) = call(&application, "GET", "/api/workspace", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(workspace["disk_usage_bytes"].as_u64().unwrap() > 0);
    assert!(workspace["recent_jobs"].as_array().unwrap().is_empty());
    let (status, health) = call(&application, "GET", "/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");
    let (status, _) = call(&application, "GET", "/", None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, project) = call(
        &application,
        "POST",
        "/api/projects",
        Some(json!({"title":"A local test short","target_duration":20})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["id"].as_str().unwrap().to_owned();

    let (status, invalid) = call(
        &application,
        "POST",
        "/api/projects",
        Some(json!({"title":"Bad duration","target_duration":5})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(invalid["error"].as_str().unwrap().contains("20 and 180"));

    let (status, assets) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/assets/scan"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(assets.as_array().unwrap().len(), 1);
    let asset = &assets[0];
    let asset_id = asset["id"].as_str().unwrap().to_owned();
    assert_eq!(asset["width"], 320);
    assert_eq!(asset["height"], 240);
    assert_eq!(asset["review_status"], "unresolved");
    let (preview_status, _) = call(
        &application,
        "GET",
        &format!("/api/assets/{asset_id}/preview"),
        None,
    )
    .await;
    assert_eq!(
        preview_status,
        StatusCode::OK,
        "local source clips must be previewable in the asset library"
    );
    let corrupt = root.join("workspace/inbox/corrupt.mp4");
    fs::write(&corrupt, b"not a real video").unwrap();
    let (status, scan_error) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/assets/scan"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(scan_error["error"]
        .as_str()
        .unwrap()
        .contains("corrupt.mp4"));
    fs::remove_file(corrupt).unwrap();

    let timeline = json!({
        "version":1,"project_id":project_id,
        "output":{"width":1080,"height":1920,"fps":30,"duration_seconds":20},
        "hook":"POV: the story begins here.",
        "segments":[{"asset_id":asset_id,"source_in":0.0,"source_out":20.0,"timeline_start":0.0,"timeline_end":20.0}],
        "captions":[{"text":"An original caption","start":4.0,"end":7.0}],"music_asset_id":null
    });
    let mut invalid_timeline = timeline.clone();
    invalid_timeline["segments"][0]["timeline_start"] = json!(0.5);
    let (status, invalid) = call(
        &application,
        "PUT",
        &format!("/api/projects/{project_id}/timeline"),
        Some(invalid_timeline),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(invalid["error"].as_str().unwrap().contains("continuous"));
    let (status, _) = call(
        &application,
        "PUT",
        &format!("/api/projects/{project_id}/timeline"),
        Some(timeline.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, blocked_job) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/render"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let blocked_job_id = blocked_job["id"].as_str().unwrap();
    let blocked_job = wait_for_job(&application, blocked_job_id).await;
    assert_eq!(blocked_job["status"], "failed");
    assert!(blocked_job["error"]
        .as_str()
        .unwrap()
        .contains("not approved"));

    let (status, _) = call(
        &application,
        "PUT",
        &format!("/api/assets/{asset_id}/rights"),
        Some(json!({
            "source":"A third-party clip","rights_basis":"licensed","allowed_platforms":["youtube"],
            "commercial_use_allowed":true,"attribution_required":false,"permission_evidence":"",
            "expiry_date":null,"review_status":"approved"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "licensed footage needs evidence before approval"
    );

    let (status, _) = call(&application, "PUT", &format!("/api/assets/{asset_id}/rights"), Some(json!({
        "source":"Original synthetic test footage","rights_basis":"original","allowed_platforms":["youtube"],
        "commercial_use_allowed":true,"attribution_required":false,"permission_evidence":"creator-owned",
        "expiry_date":null,"review_status":"approved"
    }))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, saved) = call(
        &application,
        "PUT",
        &format!("/api/projects/{project_id}/timeline"),
        Some(timeline.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["hook"], "POV: the story begins here.");

    let (status, queued) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/render"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let job_id = queued["id"].as_str().unwrap();
    let job = wait_for_job(&application, job_id).await;
    assert_eq!(job["status"], "completed", "render error: {}", job["error"]);
    let output = job["output_path"].as_str().unwrap();
    assert!(std::path::Path::new(output).is_file());

    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,width,height",
            "-of",
            "json",
            output,
        ])
        .output()
        .unwrap();
    assert!(probe.status.success());
    let metadata: Value = serde_json::from_slice(&probe.stdout).unwrap();
    assert_eq!(metadata["streams"][0]["width"], 1080);
    assert_eq!(metadata["streams"][0]["height"], 1920);
    assert!(
        metadata["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap()
            >= 19.9
    );

    let (status, _) = call(
        &application,
        "GET",
        &format!("/api/projects/{project_id}/preview"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "unapproved local render must be previewable for human review"
    );
    let (status, _) = call(&application,"PUT",&format!("/api/assets/{asset_id}/rights"),Some(json!({
        "source":"Original synthetic test footage","rights_basis":"original","allowed_platforms":["youtube"],
        "commercial_use_allowed":true,"attribution_required":false,"permission_evidence":"creator-owned",
        "expiry_date":null,"review_status":"rejected"
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/approval"),
        Some(json!({"decision":"approved","note":"rights changed after render"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "approval must re-check current asset rights"
    );
    let (status, _) = call(&application,"PUT",&format!("/api/assets/{asset_id}/rights"),Some(json!({
        "source":"Original synthetic test footage","rights_basis":"original","allowed_platforms":["youtube"],
        "commercial_use_allowed":true,"attribution_required":false,"permission_evidence":"creator-owned",
        "expiry_date":null,"review_status":"approved"
    }))).await;
    assert_eq!(status, StatusCode::OK);

    let (status, decision) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/approval"),
        Some(json!({"decision":"approved","note":"Watched and checked test output"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(decision["approval_status"], "approved");

    let music_path = root.join("workspace/inbox/original-music.wav");
    make_test_music(&music_path);
    let (_, rescanned) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/assets/scan"),
        None,
    )
    .await;
    let music = rescanned
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["file_name"] == "original-music.wav")
        .unwrap();
    let music_id = music["id"].as_str().unwrap();
    let (status,_)=call(&application,"PUT",&format!("/api/assets/{music_id}/rights"),Some(json!({
        "source":"Original synthetic music","rights_basis":"original","allowed_platforms":["youtube"],
        "commercial_use_allowed":true,"attribution_required":false,"permission_evidence":"creator-owned",
        "expiry_date":null,"review_status":"approved"
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let previous_output = output.to_owned();
    let mut music_timeline = timeline.clone();
    music_timeline["music_asset_id"] = json!(music_id);
    let (status, _) = call(
        &application,
        "PUT",
        &format!("/api/projects/{project_id}/timeline"),
        Some(music_timeline),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        std::path::Path::new(&previous_output).is_file(),
        "editing a revision must retain the previous output"
    );
    let (_, queued_with_music) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/render"),
        None,
    )
    .await;
    let music_job = wait_for_job(&application, queued_with_music["id"].as_str().unwrap()).await;
    assert_eq!(
        music_job["status"], "completed",
        "music render error: {}",
        music_job["error"]
    );
    assert_ne!(
        music_job["output_path"], previous_output,
        "each render must have a unique output path"
    );
    let audio_probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name",
            "-of",
            "json",
            music_job["output_path"].as_str().unwrap(),
        ])
        .output()
        .unwrap();
    let audio_metadata: Value = serde_json::from_slice(&audio_probe.stdout).unwrap();
    assert!(audio_metadata["streams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|stream| stream["codec_type"] == "audio" && stream["codec_name"] == "aac"));
    let (status, second_decision) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/approval"),
        Some(json!({"decision":"approved","note":"Reviewed the music revision"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_decision["approval_status"], "approved");

    let reopened = app(AppState::open(root).unwrap());
    let (status, persisted) = call(
        &reopened,
        "GET",
        &format!("/api/projects/{project_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(persisted["approval_status"], "approved");
    assert_eq!(persisted["timeline"]["project_id"], project_id);
    assert_eq!(persisted["timeline"]["music_asset_id"], music_id);
    let (_, summary) = call(&application, "GET", "/api/workspace", None).await;
    assert!(summary["recent_jobs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|job| job["status"] == "completed"));
    let (status,_)=call(&application,"PUT",&format!("/api/assets/{asset_id}/rights"),Some(json!({
        "source":"Original synthetic test footage","rights_basis":"original","allowed_platforms":["youtube"],
        "commercial_use_allowed":true,"attribution_required":false,"permission_evidence":"creator-owned",
        "expiry_date":null,"review_status":"rejected"
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let (_, revoked) = call(
        &application,
        "GET",
        &format!("/api/projects/{project_id}"),
        None,
    )
    .await;
    assert!(
        revoked["approval_status"].is_null(),
        "changing rights must invalidate prior approval"
    );
}
