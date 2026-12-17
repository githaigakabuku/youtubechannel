# YouCash Studio — Architecture and Delivery Plan

**Status:** Active implementation guide  
**Product milestone:** Register one three-hour source video, return up to ten reviewable moments, let the creator choose one, then render a finished vertical Short.  
**Architecture decision:** Local-first modular monolith; one Rust process, SQLite, FFmpeg/FFprobe, local Whisper, and one optional hosted text-analysis provider.

**Implementation snapshot (2026-12-16):** Phases 1–3 are implemented; Phase 4 has resumable chunk transcription and restart queue recovery, but injected mid-job restart and full three-hour performance have not been measured. Transcript-only OpenAI ranking, candidate review, and editor handoff are implemented (Phases 5–6); live provider calls and an actual three-hour source are not available in this workspace, so those acceptance gates remain unverified. Existing render/rights/approval behavior has regression coverage. `src/lib.rs` is now an API/state composition module; project, asset, timeline, render, job, and long-source analysis code live in separate modules.

This document replaces the earlier design-only proposal. The current implementation already has project persistence, an asset/rights ledger, clip timing, captions, a local FFmpeg renderer, preview/approval, local uploads and a separate style-reference analyzer. This plan extends that product; it does not start the project over.

## 1. Product sequence

### Immediate: produce a video today

Use the existing Short Builder for a manually chosen original or rights-cleared clip. Record the asset rights, set the source in/out points, add the creator's hook and captions, render, watch the full export, and publish manually only after human review. This path does not wait for three-hour transcription or AI candidate discovery.

The current workspace has no source media in `workspace/inbox/`. The creator must provide the footage and rights information before a video can be made. The app supports 20–180 second projects and renders H.264/AAC at 1080 × 1920, 30 fps.

### First major product milestone

1. Register one local source video, up to three hours or larger, without copying it into RAM or duplicating the source file.
2. Probe the source and create resumable transcription jobs.
3. Transcribe in bounded audio chunks and save timestamped text to disk/SQLite.
4. Analyze transcript windows and return the ten highest-ranked valid moments (or fewer when fewer qualify).
5. Let the creator preview, select, adjust, reject, and send one moment to the existing editor.
6. Apply the project's editing preset, generate editable caption cues, add an original POV hook, render, preview, and approve a finished MP4.

Automatic publishing and multiple channel management are later phases, after the local production workflow is reliable.

## 2. Architecture

Keep a **modular monolith**. The browser talks to the local Axum server. Rust owns validation, jobs, persistence, rights checks, and orchestration. Heavy media work runs as child processes. Media stays on disk; SQLite stores records, timestamps, job state, and artifact references.

```text
Browser (localhost)
  └── Axum API + static editor
       ├── Project / asset / rights / timeline modules
       ├── Source analysis and candidate review modules
       ├── SQLite (projects, sources, transcript, candidates, jobs, checkpoints)
       └── Single durable job worker (default concurrency: 1)
            ├── FFprobe / FFmpeg subprocesses
            ├── Local Whisper CLI subprocess
            └── Optional OpenAI text-only candidate ranker

workspace/
  inbox/                    # allowed source and asset folder
  projects/<project-id>/    # project assets and settings
  jobs/<job-id>/            # logs, chunk transcripts, cached AI windows
  renders/                  # final video versions
  temp/                     # disposable intermediate files
  youcash.db
```

Do not add microservices, a message broker, containers, a separate SPA, or an agent ecosystem for this milestone. The worker runs one CPU-heavy job at a time by default. HTTP handlers validate input, persist a job, and return; they do not transcribe or render synchronously.

### Module boundaries

`src/lib.rs` owns application state, API errors, health/workspace endpoints, shared rights checks, and route composition. `src/projects.rs`, `src/assets.rs`, `src/timeline.rs`, `src/render.rs`, `src/jobs.rs`, and `src/analysis/` own their respective workflows. Analysis separates local transcription and provider ranking into `transcribe.rs` and `provider.rs`. Split further only when a module has a clear boundary; keep this a modular monolith, preserve behavior, and do not change the frontend framework.

### Source and workspace rules

- Register an existing source by path under an explicitly configured source root, initially `workspace/inbox/` and the user's `Downloads/` folder; canonicalize it and reject paths outside allowed roots.
- Store a root-relative path/reference and FFprobe metadata. Do not copy or modify the original source by default.
- Continue supporting browser uploads for smaller project assets. Large source video analysis uses a local path so it does not hit the current 512 MB asset-upload limit or create a second multi-gigabyte copy.
- Store all generated artifacts under `workspace/`, use unique job/render paths, and keep that directory out of Git.
- Check available disk before processing. Keep only the current audio chunk plus persisted transcript/checkpoint artifacts; delete completed temporary audio chunks when safe.

### Jobs, restart, and progress

Use a durable SQLite queue with one worker. A job records type, state, current stage, progress, error, timestamps, and source/project IDs. Each completed stage or transcription chunk is checkpointed with its artifact path and input/config hash. A restart re-queues interrupted work and continues from the last valid checkpoint. Failed work retains a readable stage log; retrying a stage is idempotent. Add cancellation and progress polling first; use SSE only if polling proves inadequate.

## 3. Analysis and edit flow

### Local transcription

Use the installed Whisper CLI as the first transcriber, behind a small `Transcriber` interface so it can be replaced later. Probe with FFprobe, then extract audio directly from the source in **10-minute chunks with 2 seconds of overlap** to 16 kHz mono PCM. Transcribe one chunk at a time, translate chunk-relative timestamps to source-relative integer milliseconds, and deduplicate overlap segments deterministically. Save the normalized transcript and chunk checkpoint before continuing. Never load the source video or full three-hour audio into application memory.

### Ten candidate moments

Use one optional hosted text provider behind an `AiProvider` interface; the first adapter is OpenAI's text Responses API. Send transcript windows only, never the video or frames. Cache each response by transcript hash, prompt version, and model. Ask for candidate ranges, short rationale, hook draft, context needs, and confidence as structured data. Rust validates duration, source bounds, sentence boundaries, duplicates/overlaps, and JSON schema; invalid candidates are discarded with a recorded reason. Rank valid results globally and show up to ten. AI output remains a draft until the creator selects and edits it.

The API key is supplied only to the server environment; never put it in browser storage, a project manifest, logs, or Git. Cloud analysis requires an explicit configured per-job spend ceiling. If no key or spend limit is configured, transcript generation and manual review still work, while AI candidate discovery reports that configuration is needed.

### Candidate review and rendering

Add a candidate list with source-time preview seeking, transcript context, rationale, and select/reject/edit controls. Selecting a candidate creates an editable timeline based on the existing project preset and source in/out range. Captions are generated from transcript timing as a first draft; the creator corrects caption text, hook, framing, color, and timing before render. The existing human rights gate and final approval remain required.

Do not claim the analyzer can reproduce a video's caption color or editorial meaning automatically. Scene timing and local OCR are suggestions; the creator previews the reference, chooses styling, and approves the edit.

## 4. Phases and acceptance gates

### Phase 0 — Same-day manual Short

- Use the existing project editor, rights ledger, renderer, and approval flow.
- Acceptance: one supplied original/rights-cleared source, one rendered MP4, full human playback review, saved approval decision. Publishing is manual.
- Dependency: footage and rights evidence must be supplied; neither is currently in the workspace.

### Phase 1 — Make the plan authoritative

- Update this document with discovered repo state, architecture boundaries, phases, access limits, and explicit decisions.
- Align `you.md` to point here for the implementation sequence and remove stale instructions that conflict with the current project.
- Acceptance: a new contributor can follow this document without choosing a conflicting architecture or repeating completed MVP phases.

### Phase 2 — Modularize without behavior changes

- Extract the existing API, project/assets, timeline, database, render, and job code from `src/lib.rs` in small moves.
- Add/retain regression coverage at each boundary; do not alter render or rights behavior during extraction.
- Acceptance: formatting, tests, Clippy, asset upload, rights gate, current render/preview/approval all pass.

### Phase 3 — Long-source registration and probe

- Add source records and an API/UI to register a path under allowed source roots, inspect FFprobe metadata, and start an analysis job.
- Add schema migration(s) without deleting current projects or assets.
- Acceptance: register a large local file without copying it; reject traversal, symlink escape, unsupported media, and invalid files; verify source can be streamed for browser preview.

### Phase 4 — Durable jobs and chunked transcription

- Add worker queue, stage/chunk checkpoints, restart recovery, logs, progress, and cancellation.
- Implement 10-minute Whisper audio chunks with 2-second overlap, timestamp normalization, and deterministic transcript persistence.
- Acceptance: mock-process tests cover offset/dedup logic; integration tests cover successful/failing transcription; injected restart resumes at the next uncompleted chunk; peak memory stays bounded by the Whisper process plus one audio chunk.

### Phase 5 — Candidate analysis

- Add transcript-windowing, cached provider calls, one OpenAI adapter, structured output, spend ceiling, validation, and global ranking.
- Acceptance: fixtures with valid, malformed, duplicate, and out-of-range model responses produce only valid ranked candidates; provider failures do not erase transcripts or completed checkpoints; no video content is sent.

### Phase 6 — Candidate review and handoff to editor

- Add candidate list, source preview seeking, transcript context, select/reject/edit, and timeline creation from selected source bounds.
- Acceptance: selecting a candidate fills the existing editor without bypassing rights or caption review; edits persist across restart.

### Phase 7 — Three-hour milestone verification

- Run the complete flow on a representative three-hour source on the target machine; measure runtime, peak RAM, disk use, transcription quality, candidate usefulness, and render time.
- Acceptance: up to ten valid candidates appear; one can be selected and rendered to the expected 1080 × 1920 MP4; job restart and final human approval work. Tune chunking/model/preset only from measured results.

### Phase 8 — Optional generated narration

- Evaluate KittenTTS only for turning creator-approved script/hook text into a voice track. It is TTS, not the transcriber; keep Whisper for ASR unless separately benchmarking an ASR model.
- Add it as an optional local adapter with editable generated audio and human approval. Do not block the first milestone on it.
- The current KittenML project documents CPU-capable small ONNX TTS options and a separate ASR model family; inspect the selected model's own license and benchmark memory/runtime before installation. [KittenTTS project](https://github.com/KittenML/KittenTTS)

### Phase 9 — Publishing and channel management

- Add OAuth for creator-controlled channels, secure token storage, private/unlisted trial uploads, upload status/retry, then multi-channel management and scheduling.
- Acceptance: only approved exports can enter a publishing job; each upload records channel, visibility, result, and retryable error. Keep this out of the first milestone.

## 5. Current environment, access, and working rules

Snapshot from this implementation environment; re-check before relying on it later:

- Hardware: AMD Ryzen 5 4500U, 6 CPU cores, 16 GB RAM.
- Available tools: Rust/Cargo 1.100, FFmpeg/FFprobe 7.1.1, local OpenAI Whisper CLI with `base.pt` and `small.pt` cached, and Tesseract.
- Storage: approximately 24 GB free when inspected; long-source processing must check actual free space at job start.
- Workspace access: `/home/kabuku/work/ongoing/youtubechannel` and `/tmp` are writable. The `.git` directory is readable but not writable in the current agent sandbox; commits or Git metadata changes require an allowed escalation.
- Network: build sandbox network is restricted. Use cached dependencies and `cargo --offline` for checks; do not make dependency installation a phase assumption without verifying access.
- Runtime: this sandbox denied binding the app to `127.0.0.1:3000`; API integration tests work in-process, but browser smoke tests need an environment permitting localhost binds.
- Inputs: there is no source video or API key in the workspace/session. Never inspect or print secret environment variables. Ask the creator to configure the API key locally when Phase 5 is ready.

Working rules: preserve uncommitted changes, inspect before editing, do not reset files or Git state, do not commit without an authorized writable Git path, run the relevant tests for each phase, and report blockers rather than claiming an unrun check passed. Keep the server bound to loopback. Do not download copyrighted footage, evade rights systems, or publish without explicit human approval.
