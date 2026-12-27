use crate::Project;
use serde::{Deserialize, Serialize};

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
    #[serde(default)]
    pub style: TimelineStyle,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineStyle {
    pub caption_color: String,
    pub caption_position: String,
    pub caption_size: u32,
}
impl Default for TimelineStyle {
    fn default() -> Self {
        Self {
            caption_color: "#FFFFFF".into(),
            caption_position: "lower".into(),
            caption_size: 58,
        }
    }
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
pub fn validate_timeline(t: &Timeline, p: &Project) -> Result<(), String> {
    if t.version != 1 {
        return Err("Timeline version must be 1".into());
    }
    if t.project_id != p.id {
        return Err("Timeline project_id does not match".into());
    }
    let documentary = p.channel_profile == "documentary";
    let (width, height, max_duration) = if documentary {
        (1920, 1080, 3600)
    } else {
        (1080, 1920, 180)
    };
    if (t.output.width, t.output.height, t.output.fps) != (width, height, 30) {
        return Err(format!("Output must be {width}×{height} at 30 fps for this project"));
    }
    if !(20..=max_duration).contains(&t.output.duration_seconds)
        || t.output.duration_seconds != p.target_duration
    {
        return Err(format!("Timeline duration must match the 20–{max_duration} second project duration"));
    }
    if documentary && t.music_asset_id.is_some() {
        return Err("Documentary audio must be mixed into cleared source clips; separate music looping is not supported".into());
    }
    if t.hook.trim().is_empty() || t.hook.chars().count() > 100 {
        return Err("Hook must contain 1–100 characters".into());
    }
    if t.style.caption_color.len() != 7
        || !t.style.caption_color.starts_with('#')
        || !t.style.caption_color[1..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        return Err("Caption color must be a hex color such as #FFFFFF".into());
    }
    if !["upper", "center", "lower"].contains(&t.style.caption_position.as_str()) {
        return Err("Caption position must be upper, center, or lower".into());
    }
    if !(32..=96).contains(&t.style.caption_size) {
        return Err("Caption size must be between 32 and 96".into());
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
