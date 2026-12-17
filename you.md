# YouCash Studio — Product Notes and Operating Rules

**Project:** YouCash  
**MVP:** Local-first YouTube Shorts production studio  
**Version:** 0.1  
**Date:** 16 December 2026  
**Primary goal:** Build a working local proof of concept that turns approved source footage, an original POV hook, captions and audio into a polished vertical video ready for human review.

---

## 1. Product decision

YouCash is a content-production system, not a clip-reposting bot.

The first MVP focuses on one repeatable format:

> **POV hook (first 3 seconds) → short visual/story sequence → original commentary or context → payoff → brief channel identity.**

The first experiment is a 20–45 second YouTube Short. The timeline system must be flexible enough to support Shorts up to 3 minutes later.

### What the first MVP must prove

1. A creator can place approved source clips in a local project folder.
2. The creator can define the 3-second POV hook and captions.
3. YouCash can render a clean vertical 1080 × 1920 video using FFmpeg.
4. The rendered video can be previewed and checked locally.
5. A human can approve or reject the export.
6. The project, editing instructions and render result are saved so the video can be revised without starting again.

### What the first MVP will not do

- Automatically download Game of Thrones, films, television episodes or other creators' videos.
- Remove watermarks, crop, mirror, pitch-shift or otherwise disguise copyrighted material to avoid detection.
- Automatically publish videos without a human approval step.
- Promise views, subscribers, monetisation or a two-month growth result.
- Build a complex multi-agent system before the basic renderer works.

**Game of Thrones format test:** We can reproduce the *general editing structure*—a fast POV hook, dramatic pacing, readable captions and a strong payoff—using original footage, properly licensed fantasy footage, or footage for which the channel has documented permission. A genuine review or criticism project using excerpts needs a human rights/policy review; a three-second excerpt is not automatically lawful or safe. Do not treat another channel's 22,000 subscribers or views as evidence that its footage is authorised or monetisable.

---

## 2. Platform and output requirements

### Initial render profile

| Setting | MVP default | Later option |
|---|---|---|
| Aspect ratio | 9:16 vertical | 1:1 square where appropriate |
| Resolution | 1080 × 1920 | 2160 × 3840 (4K vertical) |
| Frame rate | 30 fps | 60 fps if the source and use case justify it |
| Duration | 20–45 seconds | Up to 180 seconds |
| Container | MP4 | MP4 |
| Video codec | H.264 / libx264 | H.265 only after compatibility testing |
| Audio | AAC | AAC |
| Captions | Burned-in subtitles | Optional sidecar SRT/VTT as well |
| Audio mix | Voice/commentary clear; music quieter | Per-channel presets |

YouTube currently classifies square or vertical uploads up to three minutes as Shorts, subject to its eligibility rules. A Short over one minute with an active Content ID claim can be blocked globally. Check the current YouTube guidance before publishing each format. Sources: [YouTube — Understand three-minute Shorts](https://support.google.com/youtube/answer/15424877) and [YouTube — Upload Shorts](https://support.google.com/youtube/answer/12779649).

**Do not start with 4K.** 1080 × 1920 is the baseline to prove the pipeline, inspect captions on a phone and measure render speed on the laptop. Add 4K after a benchmark confirms that local rendering time, storage and playback are acceptable.

---

## 3. Editorial format: POV short

### Default 30-second structure

| Time | Purpose | Editing behaviour |
|---|---|---|
| 0.0–3.0s | POV hook | Immediate visual, large hook caption, no slow intro |
| 3.0–7.0s | Context | Establish who/what the viewer is seeing |
| 7.0–20.0s | Story or explanation | 2–4 visual beats; captions follow speech |
| 20.0–27.0s | Turn/payoff | Strongest reveal, insight or opinion |
| 27.0–30.0s | Close | Brief conclusion or question; subtle channel identity |

The structure is a starting preset, not a rule that every video must follow. The script and visual sequence must change meaningfully from video to video.

### Hook writing rules

- Start with the point of tension, curiosity or emotion.
- Use one readable sentence, preferably 4–10 words on screen.
- Avoid a misleading promise that the rest of the Short does not fulfil.
- Make the first frame understandable without sound.
- Do not use a copied quote or a show's dialogue as the default hook.

Example of an original, generic fantasy-style hook (not a claim about a specific show):

**“POV: You trusted the wrong king.”**

For a Game of Thrones-related review, the narration should add a real interpretation or critique—for example, why a character's decision changes the political balance. Do not make a scene compilation with only background music and captions and assume the edits alone make it original.

### Caption design rules

- Use one or two lines at a time.
- Keep the text large enough for a phone screen.
- Use high contrast and a subtle shadow/outline.
- Highlight only a few meaningful keywords; do not animate every word by default.
- Keep text away from the bottom and right-side interface controls.
- Split captions at natural speech boundaries, not arbitrary character counts.
- Never cover important faces or actions where repositioning is possible.
- Preview captions at actual phone-sized dimensions before approval.

### Audio rules

- Voice/commentary must remain intelligible.
- Music must be owned, licensed for the intended use, or selected through a platform feature whose terms permit that use.
- Keep a record of the music source and licence/permission.
- Do not assume a song is cleared because it is available in another app.
- Add short fades to avoid abrupt starts and endings.

---

## 4. Copyright, permissions and channel-safety gate

This is a mandatory product feature, not an optional disclaimer.

YouTube's monetisation policy distinguishes **reused content** from copyright enforcement. Clips from shows edited together with little or no narrative can fail monetisation review. Meaningful criticism, commentary or explanation may be eligible under the reused-content examples, but copyright rules still apply separately. Permission alone does not guarantee that a channel meets the reused-content monetisation policy.

Reference: [YouTube channel monetisation policies](https://support.google.com/youtube/answer/1311392).

### Asset-rights record

Every source video, image, audio track, font and graphic used in a project needs an asset record:

```json
{
  "asset_id": "asset_001",
  "file_name": "fantasy_scene_01.mp4",
  "source": "creator-owned recording / licence URL / permission record",
  "rights_basis": "original | licensed | written_permission | public_domain | review_commentary | unresolved",
  "allowed_platforms": ["youtube"],
  "commercial_use_allowed": true,
  "attribution_required": false,
  "permission_evidence": "path or reference to the licence/permission",
  "expiry_date": null,
  "review_status": "approved | review_required | rejected"
}
```

### Gate behaviour

- `approved`: may be used in the final export, subject to the recorded licence conditions.
- `review_required`: may be used in an internal watermarked preview, but block the publish-ready export until a human records a decision.
- `rejected` or `unresolved`: block the asset from the final render.
- A `review_commentary` classification is not an automatic legal clearance. Require a human to assess the purpose, amount used, context, jurisdiction and platform risk. Escalate uncertain cases for qualified legal advice.

The app must never describe a clip as “fair use” or “fair dealing” merely because it is short. Do not build a duration threshold or an editing trick as a clearance rule.

`yt-dlp` is not part of the MVP. Later import features may only handle sources the user is authorised to download and use, and must respect the source platform's terms. The downloader does not grant copyright permission.

---

## 5. Local-first architecture

### MVP architecture

```text
┌─────────────────────────────────────────────────────────┐
│                    YOUCASH STUDIO                        │
│                                                         │
│  Browser UI                                              │
│  Dashboard | Projects | Asset rights | Preview | Jobs   │
└───────────────────────────┬─────────────────────────────┘
                            │ localhost HTTP
┌───────────────────────────▼─────────────────────────────┐
│                    RUST / AXUM API                       │
│                                                         │
│  Project service     Asset service     Render service   │
│  Timeline validator  Rights gate       Job state        │
└───────────────┬─────────────────────┬───────────────────┘
                │                     │
         ┌──────▼──────┐       ┌──────▼────────┐
         │ SQLite DB   │       │ FFmpeg       │
         │ projects    │       │ FFprobe      │
         │ assets      │       │ local files  │
         │ jobs        │       └──────────────┘
         └─────────────┘
```

### Technology choices

| Component | Choice | Reason |
|---|---|---|
| Backend | Rust + Axum + Tokio | Continue the Rust learning path and reuse Rustube knowledge |
| UI | Server-served HTML/CSS/vanilla JavaScript | Fast local MVP without a separate frontend build system |
| Data | SQLite | Simple local persistence; no database server required |
| Data format | Serde JSON | Read/write project and timeline manifests |
| Video metadata | FFprobe | Inspect duration, streams, dimensions and frame rate |
| Rendering | FFmpeg | Proven video/audio filters and encoding |
| Logging | tracing + tracing-subscriber | Diagnose render and server jobs |
| Tests | Rust unit/integration tests | Verify each small phase |

Use current compatible crate versions when implementing; do not copy unverified version pins from an old blueprint.

### Important implementation rule

Do not load whole video files into RAM. Work with file paths and streams. FFmpeg should read from disk and write the rendered output to disk. All paths must be canonicalised and constrained to the configured YouCash workspace to prevent arbitrary file access.

---

## 6. Proposed repository structure

Start small. Add modules only when a phase requires them.

```text
youcash/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── .gitignore
├── presets/
│   └── pov_short.json
├── workspace/                 # local media; gitignored
│   ├── inbox/
│   ├── projects/
│   ├── renders/
│   └── temp/
├── migrations/
│   └── 0001_initial.sql
├── web/
│   ├── index.html
│   ├── app.css
│   └── app.js
├── src/
│   ├── main.rs
│   ├── config.rs
│   ├── state.rs
│   ├── api/
│   │   ├── mod.rs
│   │   ├── health.rs
│   │   └── projects.rs
│   ├── projects/
│   │   ├── mod.rs
│   │   ├── model.rs
│   │   └── service.rs
│   ├── assets/
│   │   ├── mod.rs
│   │   ├── model.rs
│   │   ├── scanner.rs
│   │   └── rights.rs
│   ├── timeline/
│   │   ├── mod.rs
│   │   ├── model.rs
│   │   └── validate.rs
│   ├── render/
│   │   ├── mod.rs
│   │   ├── ffprobe.rs
│   │   ├── ffmpeg.rs
│   │   └── job.rs
│   └── errors.rs
└── tests/
    ├── health.rs
    ├── project_flow.rs
    └── timeline_validation.rs
```

Keep `workspace/` out of Git. Never commit API keys, OAuth tokens, raw media, private permissions or large render files.

---

## 7. Core data models

### Project

```json
{
  "project_id": "uuid",
  "channel_profile": "pov_story",
  "title": "POV: You trusted the wrong king",
  "status": "draft",
  "target_duration_seconds": 30,
  "canvas": { "width": 1080, "height": 1920, "fps": 30 },
  "created_at": "ISO-8601",
  "updated_at": "ISO-8601"
}
```

### Timeline

The first renderer can support a small set of deterministic operations: select source in/out points, scale/crop to vertical, add hook text, burn captions, mix approved music and export.

```json
{
  "version": 1,
  "project_id": "uuid",
  "output": {
    "width": 1080,
    "height": 1920,
    "fps": 30,
    "duration_seconds": 30
  },
  "tracks": [
    {
      "type": "video",
      "segments": [
        {
          "asset_id": "asset_001",
          "source_in": 0.0,
          "source_out": 6.0,
          "timeline_start": 0.0,
          "timeline_end": 6.0,
          "fit": "fill_crop"
        }
      ]
    },
    {
      "type": "text",
      "items": [
        {
          "text": "POV: You trusted the wrong king.",
          "start": 0.0,
          "end": 3.0,
          "style": "hook"
        }
      ]
    },
    {
      "type": "captions",
      "source": "captions.srt",
      "style": "bold_mobile_safe"
    },
    {
      "type": "audio",
      "asset_id": "asset_music_001",
      "start": 0.0,
      "end": 30.0,
      "volume": 0.12,
      "fade_in_seconds": 0.4,
      "fade_out_seconds": 0.8
    }
  ]
}
```

The example is illustrative. Validate every field, time range and asset reference before invoking FFmpeg. Never accept arbitrary shell command strings from an agent or browser request. Build FFmpeg arguments as a structured argument list and invoke the process without a shell.

### Job states

`queued → validating → rendering → completed | failed | cancelled`

Save the command configuration, start/end timestamps, exit status and a readable error message. Do not expose secret environment variables or full sensitive command lines in logs.

---

## 8. Web application screens

### 1. Dashboard

- Projects in progress.
- Latest render jobs and statuses.
- Workspace disk usage.
- A visible warning for any unresolved asset rights.

### 2. New project

- Project title.
- Channel/editorial preset.
- Target duration.
- Vertical output profile.

### 3. Asset library

- List files imported from `workspace/inbox/`.
- Show thumbnail or preview where feasible.
- Show duration, resolution, aspect ratio and audio streams from FFprobe.
- Record source and permissions before final use.

### 4. Short builder

- Select clips and trim in/out points.
- Enter the 3-second POV hook.
- Add narration or import a voice track.
- Add/import SRT captions.
- Select approved background music.
- Save timeline.

### 5. Preview and approval

- Play the render.
- Show project and asset-rights status.
- Approve or reject with a note.
- Export the approved MP4 to `workspace/renders/`.

A full multi-track drag-and-drop editor is out of scope for the first MVP. Start with a simple form and ordered segments. Add a visual timeline only after rendering is reliable.

---

## 9. API endpoints for the MVP

| Method | Endpoint | Purpose |
|---|---|---|
| GET | `/health` | Server health check |
| GET | `/api/projects` | List projects |
| POST | `/api/projects` | Create a project |
| GET | `/api/projects/{id}` | Get project details |
| POST | `/api/projects/{id}/assets/scan` | Scan the configured inbox |
| GET | `/api/projects/{id}/assets` | List project assets |
| PUT | `/api/assets/{id}/rights` | Save rights record/status |
| PUT | `/api/projects/{id}/timeline` | Save a validated timeline |
| POST | `/api/projects/{id}/render` | Queue a render job |
| GET | `/api/jobs/{id}` | Read render status |
| GET | `/api/projects/{id}/preview` | Serve completed local preview |
| POST | `/api/projects/{id}/approval` | Approve/reject the output |

Use localhost binding by default. Do not bind to `0.0.0.0` or expose the app publicly until authentication, CSRF protections, file access controls and deployment security are implemented.

---

## 10. Build phases and small verification gates

The current implementation roadmap and architecture decisions live in [arctchitecture.md](arctchitecture.md), which is the source of truth for phase order. That document replaces the original MVP-only phases below. Preserve existing work, complete one phase at a time, and run its acceptance checks before starting the next. Do not assume Git commits are available in restricted workspaces.

---

## 11. Local development workflow

For the current editor, see the running instructions in [README.md](README.md). For the three-hour-to-ten-Shorts product workflow, follow [arctchitecture.md](arctchitecture.md). The architecture plan begins with a manually edited Short, then builds source registration, resumable transcription, candidate review, and rendering verification.

Current checks before finishing a code phase:

```bash
cargo fmt --check
cargo test --offline
cargo clippy --offline --all-targets --all-features -- -D warnings
node --check web/app.js
```

Do not report a server/browser smoke check as complete if the environment prevents localhost binding. Record that limitation and run it in an environment where localhost is available.
---

## 12. Two-month channel experiment

The software MVP and the channel experiment are related but separate. The software can succeed even if a niche does not grow; a channel can grow without the software being complete.

### Experiment rules

- Start with one pilot channel and one well-defined audience.
- Publish consistently only when each video passes editorial, rights and quality checks.
- Use a manageable initial target such as 4–5 Shorts per week; raise frequency only when quality and rights review remain sustainable.
- Test one meaningful variable at a time: hook wording, video length, caption density, pacing or topic angle.
- Do not buy views/subscribers, engage in sub-for-sub, or use fake engagement.

### Weekly log

Record:

- Shorts published.
- Topic and format preset.
- Hook type.
- Duration.
- Views after 24 hours and 7 days.
- Average view duration and viewed-versus-swiped-away where available.
- Likes, comments, shares and subscribers gained.
- Copyright claims/restrictions.
- Production time and cost.

### Monthly review

At the end of each month, compare topics and formats. Keep successful patterns, but make each video substantively distinct. Do not optimise only for views; inspect retention, returning viewers, comments, rights status and production cost.

**No guaranteed growth target:** a two-month experiment is for evidence. It cannot promise a subscriber count or revenue outcome.

---

## 13. Definition of Done for the first MVP

The first MVP is complete when all of the following are true:

- [ ] YouCash starts locally with one command.
- [ ] The browser dashboard loads.
- [ ] A user can create and reopen a project.
- [ ] The app can scan the local inbox and inspect clip metadata.
- [ ] Every asset has a visible rights status.
- [ ] A user can define a 3-second POV hook and caption file.
- [ ] A valid timeline produces a 1080 × 1920 MP4.
- [ ] FFprobe verifies the exported dimensions and duration.
- [ ] The final video can be previewed in the browser.
- [ ] Human approval/rejection is saved.
- [ ] Tests cover health, project persistence, timeline validation and rights blocking.
- [ ] No automatic downloading or uploading is required for the proof of concept.

---

## 14. Coding-agent execution prompt

Before implementation, read [arctchitecture.md](arctchitecture.md), inspect the current repository and report the active phase. Preserve uncommitted changes. Implement only the next unfinished phase and its tests. Keep local media, databases, API keys, OAuth tokens and renders out of Git. Use configured source roots and canonical path validation. Do not load full video files into memory, call shell strings, publish without human approval, or claim checks that were not run. If sandbox access blocks a needed check or Git operation, complete independent work and report the exact limit.
---

## 15. Official references

- [YouTube — Understand three-minute Shorts](https://support.google.com/youtube/answer/15424877)
- [YouTube — Upload Shorts](https://support.google.com/youtube/answer/12779649)
- [YouTube — Channel monetisation policies: reused and inauthentic content](https://support.google.com/youtube/answer/1311392)
- [FFmpeg documentation](https://ffmpeg.org/documentation.html)
- [FFmpeg filter documentation](https://ffmpeg.org/ffmpeg-filters.html)
- [Rust documentation](https://www.rust-lang.org/learn)

**Build principle:** First prove that YouCash can reliably make one excellent, rights-cleared Short on the laptop. Then automate the repetitive work. Then add agents. Then add publishing. Grow the system only when the previous stage is verified.