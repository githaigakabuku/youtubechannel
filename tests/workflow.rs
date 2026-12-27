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

async fn upload_file(app: &axum::Router, uri: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/octet-stream")
                .body(Body::from(bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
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
async fn trusted_folder_browser_lists_videos_and_rejects_parent_traversal() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for directory in ["inbox", "projects", "renders", "temp"] {
        fs::create_dir_all(root.join("workspace").join(directory)).unwrap();
    }
    let clips = root.join("workspace/inbox/clips");
    fs::create_dir_all(&clips).unwrap();
    fs::write(clips.join("selected.mp4"), b"video fixture").unwrap();
    let application = app(AppState::open(root).unwrap());

    let (status, roots) = call(&application, "GET", "/api/local-media/roots", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(roots[0]["id"], "root-0");
    assert_eq!(roots[0]["label"], "Workspace inbox");

    let (status, folder) = call(
        &application,
        "GET",
        "/api/local-media/root-0?path=clips",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(folder["current_path"], "clips");
    assert_eq!(folder["videos"][0]["name"], "selected.mp4");
    assert_eq!(
        folder["videos"][0]["path"],
        clips.join("selected.mp4").to_string_lossy().as_ref()
    );

    let (status, error) = call(&application, "GET", "/api/local-media/root-0?path=..", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(error["error"].as_str().unwrap().contains("outside"));

    let (status, provider) = call(&application, "GET", "/api/provider/openai", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(provider.get("api_key").is_none());
}

#[tokio::test]
async fn project_uploads_and_style_references_stay_separate() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for directory in ["inbox", "projects", "renders", "temp"] {
        fs::create_dir_all(root.join("workspace").join(directory)).unwrap();
    }
    let local = root.join("local-source.mp4");
    make_test_clip(&local);
    let bytes = fs::read(local).unwrap();
    let application = app(AppState::open(root).unwrap());
    let (status, project) = call(
        &application,
        "POST",
        "/api/projects",
        Some(json!({"title":"Upload test","target_duration":20})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = project["id"].as_str().unwrap();
    let (status, asset) = upload_file(
        &application,
        &format!("/api/projects/{id}/assets/upload?filename=local%20clip.mp4"),
        bytes.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(asset["file_name"], "local_clip.mp4");
    assert_eq!(asset["review_status"], "unresolved");
    let (status, _) = call(
        &application,
        "GET",
        &format!("/api/assets/{}/preview", asset["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, reference) = upload_file(
        &application,
        &format!("/api/projects/{id}/style-reference?filename=trend.mp4"),
        bytes,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(reference["report"]["resolution"], "320 × 240");
    assert!(reference["report"]["duration_seconds"].as_f64().unwrap() > 19.0);
    let (status, listed) = call(
        &application,
        "GET",
        &format!("/api/projects/{id}/assets"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        listed.as_array().unwrap().len(),
        1,
        "a style reference must not become renderable project footage"
    );
    let (status, preview) = call(
        &application,
        "GET",
        &format!("/api/projects/{id}/style-reference/preview"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview, Value::Null);
}

#[tokio::test]
async fn one_minute_edit_accepts_three_clipped_story_beats() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for directory in ["inbox", "projects", "renders", "temp"] {
        fs::create_dir_all(root.join("workspace").join(directory)).unwrap();
    }
    make_test_clip(&root.join("workspace/inbox/one-minute-source.mp4"));
    let application = app(AppState::open(root).unwrap());
    let (status, project) = call(
        &application,
        "POST",
        "/api/projects",
        Some(json!({"title":"One minute format","target_duration":60})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = project["id"].as_str().unwrap();
    let (status, assets) = call(
        &application,
        "POST",
        &format!("/api/projects/{id}/assets/scan"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let asset = assets[0]["id"].as_str().unwrap();
    let (status, saved) = call(
        &application,
        "PUT",
        &format!("/api/projects/{id}/timeline"),
        Some(json!({
            "version":1,"project_id":id,"output":{"width":1080,"height":1920,"fps":30,"duration_seconds":60},
            "hook":"A choice changed everything.","music_asset_id":null,"captions":[],
            "segments":[
                {"asset_id":asset,"source_in":0,"source_out":20,"timeline_start":0,"timeline_end":20},
                {"asset_id":asset,"source_in":0,"source_out":20,"timeline_start":20,"timeline_end":40},
                {"asset_id":asset,"source_in":0,"source_out":20,"timeline_start":40,"timeline_end":60}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a one-minute sequence should save");
    assert_eq!(saved["segments"].as_array().unwrap().len(), 3);
    assert_eq!(saved["output"]["duration_seconds"], 60);
}

#[tokio::test]
async fn long_source_registers_previews_and_transcribes_resumably() {
    struct RestoreEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);
    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            for (key, value) in self.0.drain(..) {
                if let Some(value) = value {
                    std::env::set_var(key, value);
                } else {
                    std::env::remove_var(key);
                }
            }
        }
    }
    let temp = tempdir().unwrap();
    let root = temp.path();
    for directory in ["inbox", "projects", "renders", "temp"] {
        fs::create_dir_all(root.join("workspace").join(directory)).unwrap();
    }
    let source_path = root.join("workspace/inbox/long-source.mp4");
    make_test_clip(&source_path);
    let fake_model = root.join("fake-models");
    fs::create_dir_all(&fake_model).unwrap();
    fs::write(fake_model.join("base.pt"), b"mock-cache-marker").unwrap();
    let fake_whisper = root.join("fake-whisper");
    fs::write(
        &fake_whisper,
        "#!/bin/sh\ninput=\"$1\"\nout=\"${input%.wav}.json\"\nprintf '%s' '{\"segments\":[{\"start\":0.0,\"end\":6.0,\"text\":\"Why does a traffic jam form even when there is no accident? Imagine three cars on the same road.\",\"words\":[]},{\"start\":6.0,\"end\":13.0,\"text\":\"When one slows down the next driver reacts, and that small change travels backward through the line.\",\"words\":[]},{\"start\":13.0,\"end\":20.0,\"text\":\"A wider following distance can smooth the flow. This is the practical explanation for a traffic wave.\",\"words\":[]}]}' > \"$out\"\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&fake_whisper, fs::Permissions::from_mode(0o755)).unwrap();
    let keys = [
        "OPENAI_API_KEY",
        "WHISPER_MODEL_DIR",
        "YOUCASH_WHISPER_BIN",
        "YOUCASH_WHISPER_MODEL",
    ];
    let _restore = RestoreEnv(
        keys.into_iter()
            .map(|key| (key, std::env::var_os(key)))
            .collect(),
    );
    std::env::set_var("OPENAI_API_KEY", "");
    std::env::set_var("WHISPER_MODEL_DIR", &fake_model);
    std::env::set_var("YOUCASH_WHISPER_BIN", &fake_whisper);
    std::env::set_var("YOUCASH_WHISPER_MODEL", "base");

    let application = app(AppState::open(root).unwrap());
    let (status, project) = call(
        &application,
        "POST",
        "/api/projects",
        Some(json!({"title":"Long source","target_duration":30})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["id"].as_str().unwrap();
    let (status, source) = call(
        &application,
        "POST",
        &format!("/api/projects/{project_id}/sources"),
        Some(json!({"path":source_path})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let source_id = source["id"].as_str().unwrap();
    assert_eq!(source["width"], 320);
    assert_eq!(source["height"], 240);

    let range_response = application
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/sources/{source_id}/preview"))
                .header("range", "bytes=0-31")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(range_response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        range_response.headers()["content-range"]
            .to_str()
            .unwrap()
            .split('/')
            .count(),
        2
    );
    drop(range_response);

    let (status, job) = call(
        &application,
        "POST",
        &format!("/api/sources/{source_id}/analyze"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let job_id = job["id"].as_str().unwrap();
    let mut finished = Value::Null;
    for _ in 0..600 {
        let (_, current) = call(
            &application,
            "GET",
            &format!("/api/analysis-jobs/{job_id}"),
            None,
        )
        .await;
        finished = current;
        if !matches!(finished["state"].as_str(), Some("queued" | "running")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(
        finished["state"], "completed",
        "local ranking and transcription should finish without an API key: {finished}"
    );
    let (status, transcript) = call(
        &application,
        "GET",
        &format!("/api/sources/{source_id}/transcript?limit=10"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(transcript[0]["start_ms"], 0);
    assert!(transcript[0]["text"].as_str().unwrap().starts_with("Why does"));
    assert_eq!(finished["mode"], "local");

    let (status, candidates) = call(
        &application,
        "GET",
        &format!("/api/sources/{source_id}/candidates"),
        None,
    ).await;
    assert_eq!(status, StatusCode::OK);
    let matches = candidates.as_array().unwrap();
    assert_eq!(matches.len(), 1, "one 20-second source yields one clip");
    let candidate = &matches[0];
    assert_eq!(candidate["provider"], "local:transcript-v1");
    assert_eq!(candidate["start_ms"], 0);
    assert_eq!(candidate["end_ms"], 20_000);
    let candidate_id = candidate["id"].as_str().unwrap();
    let (status, timeline) = call(
        &application,
        "POST",
        &format!("/api/candidates/{candidate_id}/use"),
        Some(json!({})),
    ).await;
    assert_eq!(status, StatusCode::OK, "{timeline}");
    assert_eq!(timeline["output"]["duration_seconds"], 20);
    assert!(!timeline["captions"].as_array().unwrap().is_empty());

    // Repeat with the original paid option explicitly selected and no API key.
    // The cached transcript should still be available without the Whisper executable.
    std::env::set_var("YOUCASH_WHISPER_BIN", root.join("not-installed-whisper"));
    let (status, paid) = call(
        &application,
        "POST",
        &format!("/api/sources/{source_id}/analyze"),
        Some(json!({"mode":"openai"})),
    ).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let paid_id = paid["id"].as_str().unwrap();
    for _ in 0..100 {
        let (_, current) = call(
            &application,
            "GET",
            &format!("/api/analysis-jobs/{paid_id}"),
            None,
        ).await;
        if !matches!(current["state"].as_str(), Some("queued" | "running")) {
            assert_eq!(current["mode"], "openai");
            assert_eq!(current["state"], "awaiting_provider");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("explicit paid analysis did not reach an awaiting-provider state");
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
        "captions":[{"text":"An original caption","start":4.0,"end":7.0}],"music_asset_id":null,
        "style":{"caption_color":"#FFCC00","caption_position":"center","caption_size":64}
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
    assert_eq!(saved["style"]["caption_color"], "#FFCC00");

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

#[tokio::test]
async fn documentary_profile_accepts_hour_and_preserves_short_limits() {
    let dir = tempdir().unwrap();
    let app = app(AppState::open(dir.path()).unwrap());
    let (status, doc) = call(&app, "POST", "/api/projects", Some(json!({
        "title":"Documentary", "channel_profile":"documentary", "target_duration":3600
    }))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(doc["target_duration"], 3600);
    let (status, _) = call(&app, "POST", "/api/projects", Some(json!({
        "title":"Not a Short", "target_duration":3600
    }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, "POST", "/api/projects", Some(json!({
        "title":"Too long", "channel_profile":"documentary", "target_duration":3601
    }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
