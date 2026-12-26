use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command, time::Duration};
use tempfile::tempdir;
use tower::ServiceExt;
use youcash::{app, AppState};

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> Value {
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
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert!(
        status == StatusCode::OK
            || status == StatusCode::CREATED
            || status == StatusCode::ACCEPTED,
        "{method} {uri}: {status}: {parsed}"
    );
    parsed
}

fn make_colored_source(path: &Path) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y"]);
    for color in ["red", "green", "blue"] {
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            &format!("color=c={color}:s=160x284:r=30:d=10"),
        ]);
    }
    let result = cmd
        .args([
            "-filter_complex",
            "[0:v][1:v][2:v]concat=n=3:v=1:a=0[v]",
            "-map",
            "[v]",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .output()
        .expect("FFmpeg is required for render regressions");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

// Read the rendered image, not the saved timeline, to catch seek, concat and
// overlay regressions. This also checks that FFmpeg accepts the actual graph.
fn frame(path: &str, seconds: f64) -> Vec<u8> {
    let result = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-threads",
            "1",
            "-ss",
            &format!("{seconds:.6}"),
            "-i",
            path,
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .expect("FFmpeg must decode the output");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout.len(), 1080 * 1920 * 3);
    result.stdout
}

fn background(frame: &[u8]) -> &[u8] {
    // Outside caption/hook regions.
    let start = (1700 * 1080 + 24) * 3;
    &frame[start..start + 3]
}

fn yellow_bounds(frame: &[u8]) -> Option<(usize, usize, usize, usize, usize)> {
    let mut bounds = (1080, 1920, 0usize, 0usize, 0usize);
    for (i, pixel) in frame.chunks_exact(3).enumerate() {
        if pixel[0] > 175 && pixel[1] > 155 && pixel[2] < 90 {
            let (x, y) = (i % 1080, i / 1080);
            bounds.0 = bounds.0.min(x);
            bounds.1 = bounds.1.min(y);
            bounds.2 = bounds.2.max(x);
            bounds.3 = bounds.3.max(y);
            bounds.4 += 1;
        }
    }
    (bounds.4 > 40).then_some(bounds)
}

#[tokio::test]
async fn rendered_short_uses_selected_source_offsets_and_safe_non_overlapping_captions() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for folder in ["inbox", "projects", "renders", "temp"] {
        fs::create_dir_all(root.join("workspace").join(folder)).unwrap();
    }
    make_colored_source(&root.join("workspace/inbox/three-colors.mp4"));
    let application = app(AppState::open(root).unwrap());
    let project = call(
        &application,
        "POST",
        "/api/projects",
        Some(json!({"title":"Source and caption regression","target_duration":20})),
    )
    .await;
    let id = project["id"].as_str().unwrap();
    let base = format!("/api/projects/{id}");
    let assets = call(
        &application,
        "POST",
        &format!("{base}/assets/scan"),
        None,
    )
    .await;
    let asset = assets[0]["id"].as_str().unwrap();
    call(
        &application,
        "PUT",
        &format!("/api/assets/{asset}/rights"),
        Some(json!({
            "source":"Synthetic color bars created in this test",
            "rights_basis":"original",
            "allowed_platforms":["youtube"],
            "commercial_use_allowed":true,
            "attribution_required":false,
            "permission_evidence":"Creator-owned synthetic video",
            "expiry_date":null,
            "review_status":"approved"
        })),
    )
    .await;
    call(
        &application,
        "PUT",
        &format!("{base}/timeline"),
        Some(json!({
            "version":1,"project_id":id,
            "output":{"width":1080,"height":1920,"fps":30,"duration_seconds":20},
            "hook":"A separate top hook: ready to watch?",
            "segments":[
                {"asset_id":asset,"source_in":18.2,"source_out":24.2,"timeline_start":0,"timeline_end":6},
                {"asset_id":asset,"source_in":20.25,"source_out":29.25,"timeline_start":6,"timeline_end":15},
                {"asset_id":asset,"source_in":4,"source_out":9,"timeline_start":15,"timeline_end":20}
            ],
            "captions":[
                {"text":"I","start":4,"end":6},
                {"text":"WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW","start":1,"end":8},
                {"text":"Adjacent","start":6,"end":7}
            ],
            "music_asset_id":null,
            "style":{"caption_color":"#FFFF00","caption_position":"lower","caption_size":90}
        })),
    )
    .await;
    let queued = call(&application, "POST", &format!("{base}/render"), None).await;
    let job_id = queued["id"].as_str().unwrap();
    let mut completed = Value::Null;
    for _ in 0..900 {
        completed = call(&application, "GET", &format!("/api/jobs/{job_id}"), None).await;
        if !matches!(
            completed["status"].as_str(),
            Some("queued" | "validating" | "rendering")
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        completed["status"], "completed",
        "render failed: {completed}"
    );
    let output = completed["output_path"].as_str().unwrap();

    // The same source file starts red, changes to green at 10s, then blue at
    // 20s. The selected first cut begins on green, transitions to blue
    // after 1.8s, and is followed by separate blue and red source windows.
    let before = frame(output, 0.1);
    let green = background(&before);
    assert!(green[1] > 90 && green[0] < 40 && green[2] < 40, "{green:?}");
    assert!(yellow_bounds(&before).is_none(), "caption appeared early");
    let before_transition = frame(output, 1.7);
    assert!(background(&before_transition)[1] > 90, "source cut shifted forward");
    let blue_frame = frame(output, 6.2);
    let blue = background(&blue_frame);
    assert!(blue[2] > 170 && blue[0] < 45 && blue[1] < 45, "{blue:?}");
    let red_frame = frame(output, 15.2);
    let red = background(&red_frame);
    assert!(red[0] > 170 && red[1] < 45 && red[2] < 45, "{red:?}");

    // The long cue must wrap inside the safe area while the hook is on-screen.
    let long = frame(output, 2.0);
    assert!(background(&long)[2] > 170, "fractional source cut shifted backward");
    let top_hook_pixels = long
        .chunks_exact(3)
        .enumerate()
        .filter(|(i, p)| {
            let y = i / 1080;
            (100..500).contains(&y) && p.iter().all(|c| *c > 205)
        })
        .count();
    assert!(top_hook_pixels > 100, "hook and caption should have separate zones");
    let (left, top, right, bottom, _) =
        yellow_bounds(&long).expect("wrapped caption should be visible");
    assert!(left >= 75 && right <= 960, "{left}..{right}");
    assert!(top >= 960 && bottom <= 1600, "{top}..{bottom}");
    assert!(right - left > 300, "wide regression cue unexpectedly tiny");

    // Newer starts supersede older overlapping cues. At the exact transition
    // only the letter I lives in this frame: no old wide caption underneath.
    let narrow = frame(output, 4.0);
    let (left, _, right, _, _) =
        yellow_bounds(&narrow).expect("new cue should start at its boundary");
    assert!(right - left < 90, "overlapping captions at boundary");

    let adjacent = yellow_bounds(&blue_frame).expect("adjacent cue should be visible");
    assert!(adjacent.2 - adjacent.0 > 100, "adjacent caption missing");
    assert!(yellow_bounds(&frame(output, 8.1)).is_none(), "old cue resumed");
    assert!(yellow_bounds(&red_frame).is_none(), "caption lingered");
}
