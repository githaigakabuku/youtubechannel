# YouCash Studio

YouCash is a local-first workspace for turning original or rights-cleared footage into vertical Shorts. The first MVP includes project persistence, a local media inbox, a per-asset rights ledger, a structured timeline editor, FFmpeg rendering, browser preview, human approval, offline transcript-based clip ranking, and a local publishing handoff queue.

## Requirements

- Rust and Cargo
- FFmpeg and FFprobe
- A modern browser

## Start the studio

```sh
cargo run
```

Open <http://127.0.0.1:3000>. The server binds to loopback only. Set `YOUCASH_PORT` to choose a different local port. The SQLite database and working files are created under `workspace/`.

Put authorised audio or video in `workspace/inbox/`. The app scans only that directory and streams previews from it. To register source files from another local folder, set `YOUCASH_SOURCE_DIRS` to one or more allowed directories (use the platform's path-list separator). It does not download third-party media or automatically upload to YouTube or Instagram.

## Make a Short

1. Create a project and scan the inbox.
2. Add each asset's source, rights basis, evidence, allowed platforms, commercial-use permission, expiry, and review decision.
3. Build a continuous sequence of clips, write an original hook, and add captions by hand or import an SRT file. Add an optional approved music asset.
4. Save the editing plan and render. The export is H.264/AAC at 1080 × 1920 and 30 fps.
5. Watch the streamed preview, check captions, sound, safe zones, and rights, then approve or reject with a note.

Source in/out values refer to the original video; the exported Short starts its own playback clock at zero. The editor previews the selected source interval rather than restarting at the beginning. If an SRT belongs to the original long video, select **Original source time** to trim and rebase its cues for a single selected clip. Use **Short output time** for captions that already start on the Short's clock. Import replaces the previous cues after confirmation; overlapping cues are rejected in the editor.

Exports independently seek and trim each source segment. Burned-in captions use wrapped text, exclusive time intervals, and safe zones; the newest caption supersedes an earlier overlapping cue in legacy saved timelines. Review the actual rendered output, not only the editor preview.

### Batch production from an original episode

With the local studio running, Python 3 can drive its existing editing and render API without a paid service:

```sh
python3 scripts/produce_episode.py --source my-original-episode.mp4 \
  --plan scripts/example-episode-plan.json --output-dir review-shorts \
  --confirm-owned --rights-evidence 'Original footage and narration created for this channel'
```

Adapt the example plan to your footage first. Set different `source_in`/`source_out` ranges per Short, provide captions with `caption_timebase` set to `source` or `output`, and use `--validate-only` to validate without making projects. The helper requires an explicit commercial-rights attestation. It creates separate local projects and MP4s plus a manifest for review; it does not approve or publish exports. Use `--also-instagram` only when you hold rights for both platforms.

## Find moments in a long source

The Short Builder has a long-source panel with a folder browser. Choose a video from `workspace/inbox/`, your home `Downloads/` folder, or a directory in `YOUCASH_SOURCE_DIRS`, then register it and start analysis. Registration canonicalizes the path and keeps the original video in place. The source must contain both video and audio.

Transcription uses the local Whisper CLI and cached model. The default is `base`; set `YOUCASH_WHISPER_MODEL` to another cached model name if desired. Set `YOUCASH_WHISPER_BIN` if the CLI is not named `whisper`, and `WHISPER_MODEL_DIR` if models are not in `~/.cache/whisper`. Audio is processed in ten-minute chunks with two seconds of overlap, and progress/transcript are retained in the local database. The machine needs FFmpeg, FFprobe, the Whisper CLI and the selected model already installed; offline analysis does not download a model.

**Local moment ranking is the default.** Once transcription is cached, YouCash ranks transcript boundaries, speech continuity, coverage, duration and question-led openings without an API key or sending text off the device. It returns up to ten non-overlapping 20–90-second candidate moments. Short or sparse transcripts can correctly return no candidates. The scores are editorial heuristics, not predicted views, retention, or virality. Verify the hook, context, visuals and transcript before rendering.

The existing OpenAI ranking remains optional and is used only when you deliberately select **OpenAI · paid API** for a job. It sends transcript text only to the OpenAI Responses API. In the Short Builder, paste your key under **OpenAI moment suggestions**, set the per-job spend limit, and select **Check connection & save**. This sends a small test request to OpenAI and may incur a small charge. After a successful check, the key is held in server memory until YouCash exits; it is not saved to the browser or workspace. Restarting YouCash clears it.

Alternatively, configure the key and a positive per-job spend ceiling in the server environment before starting YouCash:

```sh
export OPENAI_API_KEY='your-key'
export YOUCASH_AI_MAX_COST_USD='1.00'
# Optional: choose another model or adjust the estimate rates for your account.
export OPENAI_MODEL='gpt-6.2-sol'
# export YOUCASH_AI_INPUT_USD_PER_MILLION='2'
# export YOUCASH_AI_OUTPUT_USD_PER_MILLION='10'
cargo run
```

Selecting local ranking does not need a key or budget, even when OpenAI is configured. If you explicitly select paid ranking without a key or spend ceiling, transcription is preserved and the job waits for provider configuration. Choose local mode to continue for free, or configure the provider and explicitly retry paid ranking. Cached transcripts are reused without needing to rerun Whisper. Candidate suggestions are drafts. Selecting one creates editable source timing, caption cues, and a POV hook in the existing editor; it does not clear the asset rights gate or replace human review. A source registered for analysis is not automatically rights-cleared.

Moment discovery returns up to ten transcript-based candidates. It does not visually rank scenes, automatically identify caption styling from the source, or guarantee that a three-hour job finishes within a particular time. Measure those on representative footage before relying on the full milestone.

Final rendering and approval require an approved rights record, YouTube permission, commercial-use permission, and an unexpired date. Licensed, written-permission, public-domain, or review-commentary records need evidence. A short clip is not automatically cleared; review-commentary still requires human assessment.

Each render gets a unique file and job record. Changing the timeline clears its current approval without overwriting the previous rendered file. Changing the rights record for an asset used by a project also clears its approval.

## Plan and export a release

1. Review the rendered MP4 and approve the exact output.
2. Open **Review & export** and fill in the publishing plan: platform, title, description (including required credit), and a future planned date/time in your browser's timezone.
3. Save the plan. The date is stored as a UTC timestamp. Download the approved MP4 from the entry and use the platform's own upload/schedule controls. Instagram handoffs require both the existing YouTube production clearance and Instagram permission for all used assets. Review all applicable licensing and attribution obligations.
4. Record the genuine video URL after publishing externally. This records your report, not a verified platform upload.

Publishing plans are attached to the specific approved render job and file, with rights checked at the planned date and again on download or recording publication. Edits, rerenders and rights revocations block stale plans; create a new plan after a new approval. The default remains a manual handoff, including for Instagram.

### Automatic YouTube publishing (optional, local worker)

YouCash now has a standard-library Python worker using Google's official YouTube Data API. It never uploads manual plans or exports that have not passed the existing approval and rights gate. It uploads privately, waits for processing, rechecks the exact plan, then sets the requested future YouTube publication timestamp; a schedule is only reported as confirmed after YouTube returns the matching date. The worker verifies public status before recording the publication. There is no paid AI service involved.

**One-time connection on your computer:** In Google Cloud enable the YouTube Data API v3, configure an OAuth consent screen (add your account as a test user if required), and create an OAuth client of type **Desktop app**. Download the client JSON to a private folder, not this repository. Follow Google's project verification/audit requirements if applicable. Google may limit public publication from some projects; check the actual schedule in YouTube Studio. OAuth test-mode refresh tokens can expire; reconnect if needed. Run:

```sh
python3 scripts/youtube_publisher.py connect --client-file /private/path/client_secret.json
python3 scripts/youtube_publisher.py status
```

The local browser opens Google's consent page. Select your intended channel; this is the one required account-owner action. Confirm the printed channel name/ID. The app requests YouTube read/manage-video access required to schedule and cancel uploads. The OAuth refresh token and resumable session receipts are stored only in the git-ignored `secrets/youtube/` directory with private file permissions where supported. Never commit or share those files; revoke access at Google if needed.

1. Start YouCash (`cargo run`). Review the original MP4, then approve the exact output.
2. Under **Review & export**, choose YouTube, write the title and description, choose a time at least ten minutes away, opt in to **Automatically upload and schedule on YouTube**, and set the audience and synthetic-content disclosure accurately. Only select uploads that have not already been manually published.
3. In a separate terminal run `python3 scripts/youtube_publisher.py plan` to inspect opt-in plans. Run `python3 scripts/youtube_publisher.py run --watch` for automatic delivery and reconciliation every 60 seconds. `--port` goes before the subcommand if the local studio uses a non-default port. The worker considers schedules in the next seven days; it holds missed times private rather than publishing immediately.
4. Refresh **Project releases** to see sanitized delivery state, or run `python3 scripts/youtube_publisher.py status`. Confirm `scheduled_on_youtube` in YouTube Studio. Resumable sessions are saved before sending media bytes and resumed rather than starting a duplicate; identical media is held for review. A missing/expired session, account mismatch or unexpected remote schedule requires reconciliation in Studio instead of a blind retry.
5. If you cancel or edit a queued output, leave the worker running so it can attempt to remove the remote private video's publication date. **Native YouTube schedules can still run if the worker or local machine is offline.** Always verify urgent cancellations directly in YouTube Studio. Never assume local cancellation alone removed a remote schedule. Private uploads are not automatically deleted. Once a video is public the worker does not unpublish it.

Official setup: https://developers.google.com/identity/protocols/oauth2/native-app and https://developers.google.com/youtube/data/reference/rest/v3/videos. The worker's API and safety behavior can be tested locally without credentials. A live upload requires a real Google OAuth connection, network access and approved media; possible provider restrictions or consent expiry are not bypassed.

This increment preserves the existing 20–180 second vertical editing workflow, FFmpeg renderer, local database and asset approval process. Horizontal documentary exports and narrated multi-track productions are later additive milestones. Automatic Instagram delivery is not implemented.

## Checks

```sh
cargo fmt --check
cargo test --offline
cargo clippy --all-targets --all-features -- -D warnings
node --check web/app.js
python3 -m unittest discover -s scripts -p 'test_*.py'
```

The integration tests exercise synthetic footage, cached transcription and local ranking, rights gates, release-plan persistence and invalidation, FFmpeg output dimensions, preview, and approval. The CI workflow uses a standard Linux runner and does not need any paid API credentials.

`workspace/`, build output, media, local databases, credentials, and secrets are excluded from Git. Do not expose the server beyond localhost without adding authentication, CSRF protection, and hardened file access controls.

## Local landscape documentary engine (20 seconds–60 minutes)

The existing Short workflow stays at 1080 × 1920 / 30 fps, maximum 180 seconds.
Choose a 5, 10, 30, or 60-minute documentary in Create project for landscape
1920 × 1080 / 30 fps. The API also accepts custom documentary durations
(20–3600 seconds) with `channel_profile: "documentary"`. The ordinary editor,
asset rights checks, caption clock, render jobs, review and YouTube scheduling
are reused. The renderer assembles long outputs from bounded 120-second
sections with source-relative offsets and output-relative subtitles preserved.
A failed render stops and cleans its job sections; the producer below caches
the expensive original scene work separately. Landscape audio comes from the
cleared source(s); separate looped music is deliberately disabled.

### Produce an original narrated documentary without paid APIs

Install Python 3, FFmpeg (including drawtext, libx264 and the optional flite
filter), FFprobe and a local font. Confirm with `ffmpeg -filters | grep flite`.
On a distribution without Flite, install Piper separately and supply a licensed
local voice model (`--voice piper --piper-model /path/to/model.onnx`; companion
model JSON must be installed). Choose a model whose licensing permits your
intended commercial usage. No cloud voice, AI API or downloaded footage is
required. Flite is an intelligible but synthetic draft voice.

```bash
# Preview several scenes first (normal 24 fps by default).
python3 scripts/produce_documentary.py \
  --plan path/to/episode.json --output-dir workspace/inbox/documentary-draft \
  --preview-scenes 2

# Build the whole planned runtime, then register it in the running existing app.
python3 scripts/produce_documentary.py \
  --plan path/to/episode.json --output-dir workspace/inbox/documentary-full \
  --register
```

A plan has a `title`, `hook`, integer `target_seconds`, and `scenes` list;
each scene has `chapter`, `heading`, `takeaway`, and original `narration`.
See `scripts/example-documentary-plan.json` for a small offline example.
The producer measures actual speech, rejects extreme speed changes rather than
padding to an hour, emits timed SRT, uses original graphic cards, caches
rendered scenes per content/config and writes a SHA-256 manifest. `--fps 1`
creates a fast storyboard review draft; choose 24 or 30 for a regular MP4.
The register option references the local master in the existing trusted
inbox and creates a landscape timeline with captions. It does **not** mark
rights approved, render, approve, upload, or publish automatically. Confirm
rights in Asset library, render in Video builder, watch and approve in Review
& export, then use the existing YouTube schedule and OAuth uploader. Long
uploads may require a verified YouTube channel. The uploader's local streamed
media limit is 16 GiB. Allow time and disk space for a 1080p one-hour export.

### Optional original motion-graphics scenes

[doorlessai/explainer-video](https://github.com/doorlessai/explainer-video)
is MIT-licensed and supports local Three.js/Canvas scene-to-video rendering.
It is useful for a small number of **original** short animated explanations,
not as a replacement for YouCash or the hour-long assembler (Chromium captures
individual frames). No upstream code, signature channel designs, bundled
music or network services are installed automatically. If you independently
install and review that project and its local Chromium/Node dependencies, run
its original-HTML renderer with the `--silent` option, for example from its
checkout:

```bash
node core/cli.mjs render /path/to/original-scene.html --aspect 16:9 --fps 30 \
  --duration 12 --out /path/to/youcash/workspace/inbox/original-scene.mp4 --silent
```

Register/import the resulting original footage in YouCash as an asset and
edit it into a documentary timeline; confirm its rights before rendering.
Use the offline narration pipeline for speech. No external code is required
for the built-in graphic-card engine.

### 3-second / 20-second visual rhythm and transfer ZIPs

The documentary producer now defaults to an inexpensive original graphic
rhythm: a change in focus or a narration-derived popup every **3 seconds**, and
a new graphic composition every **20 seconds**. The loop is on the **global
documentary clock**, not reset when the source scene changes. At each 20-second
boundary its last focus beat is shortened to two seconds. The three
compositions alternate. A readable complete spoken cue is selected from actual
local narration timings, or the plan's original takeaway is used. The design
keeps text above the existing lower-caption safe zone.

This is a graphic cut/popup treatment, **not** generated live-action footage or
continuous Cinetic camera motion. It renders only one graphic frame per second
and repeats that frame at the requested output rate. The existing independent
1080p landscape renderer, captions, rights, review and publishing queue remain
unchanged. Use `--visual-mode static` to restore the old card treatment. Choose
`--visual-beat 2..8` and `--visual-loop 12..60` (loop at least twice as long as
the beat) to adjust the rhythm. Avoid distracting changes when an important
statement needs more time to read.

```bash
# Preview the first two scenes quickly and make a portable transfer ZIP.
python3 scripts/produce_documentary.py --plan path/to/episode.json \
  --output-dir workspace/inbox/nepo-preview --preview-scenes 2 \
  --fps 1 --visual-beat 3 --visual-loop 20 --zip

# Full documentary, normal output frame rate, smaller transfer archives.
python3 scripts/produce_documentary.py --plan path/to/episode.json \
  --output-dir workspace/inbox/nepo-full --fps 24 --workers 2 \
  --visual-mode rhythm --zip-part-mib 12 --register
```

The narration cache uses a separate explicit audio revision, including the
original producer revision, voice and model identifiers, so changing the
visual cadence or packaging settings no longer invalidates existing narration.
Cached PCM durations are read from WAV headers rather than starting FFprobe
for every cue. Scene encoders can run in parallel (`--workers 1..4`, default
one; use one on memory-constrained computers), but assembly and captions
stay in script order. Reuse the same output directory to reuse cached work;
never run two producers in the same output directory simultaneously.

MP4s at least 20 MiB are automatically packaged as ZIPs with their SRT, plan
and manifest after the master is verified. Use `--zip` to package smaller
previews or `--no-zip` for local-only work. For interrupted transfers,
`--zip-part-mib 12` creates independently extractable ZIPs of approximately
12 MiB of media each (the first also contains attachments). Extract the entire
numbered set into one folder and follow the enclosed instructions to
reconstruct the exact video, verified by SHA-256. Split media fragments are not
independently playable. Archive generation does not upload to YouTube.

To package an existing export without rendering again:

```bash
python3 scripts/package_export.py workspace/inbox/nepo-full/documentary.mp4 \
  --include workspace/inbox/nepo-full/documentary.srt \
  --output workspace/inbox/nepo-full/documentary-transfer.zip --split-mib 12
```

## Director Mode — ideas to reviewed local documentary

Open **Director mode** in the existing Studio. The director is local and does
not schedule or upload anything on its own. On Linux/macOS it uses Python 3,
FFmpeg/FFprobe and file locks (Windows users should run it in WSL). Start from
the repo root as usual:

```bash
cargo run --locked
# Browse http://127.0.0.1:3000 and select Director mode.
```

1. Save your idea, desired length, creative direction, verified research notes,
   and visual beat/loop. Set 3/20 seconds or customize them. Default 24 FPS;
   1 FPS is only a draft-friendly option. Use 1–2 workers on a modest laptop.
2. Optional **Find sources** invokes an already-installed official Agent Reach
   CLI with a single bounded public web search. No installation, credentials,
   comments posting, media download, or retry to bypass platform restrictions.
   Its candidates are marked unverified; read the sources and add your own notes.
   Install only a reviewed, pinned official release from
   https://github.com/Panniantong/Agent-Reach (the identically named PyPI package
   is unrelated). You can skip Agent Reach entirely.
3. **Copy assistant brief** lets you take the research/script task to your chosen
   assistant and paste/import its episode-plan JSON. Alternatively, start Ollama
   on your laptop with a preinstalled local model and set
   `YOUCASH_OLLAMA_MODEL` to its exact model name before starting Studio. A local
   draft is generated in chapter-sized batches, with cached completed batches.
   No model installation, cloud inference or paid API is configured by Director;
   source verification, citation entry and script approval remain your job.
4. Review the editable JSON, save it and approve the exact plan. Editing the brief
   or plan invalidates preview/master and approval. Preview the first scene,
   or render the full documentary. The existing FFmpeg/Flite producer caches
   narration and scenes. Director requires natural speech within 10% of target
   duration, instead of silently stretching a short script; revise the script or
   duration if it fails. Current visuals are graphic layouts, not generated B-roll.
5. Watch the full local master. **Reviewed — send to Studio** registers it using
   the existing source/timeline pipeline as a draft. Confirm rights there, render
   the final export with captions, explicitly approve, then set publication time
   and accurate audience/AI disclosure. Registration is intentionally not a
   publishing action. If registration fails partway, inspect Projects before
   making a new brief; no automatic retry can create duplicate projects.

Long jobs run in an isolated local background process; one Director job runs
at a time to avoid overloading the computer. Reopening Director shows persisted
job status and the most recent log. If the worker stops, retry rendering to
reuse cached work. Registered projects are locked in Director; make edits in
the existing Studio or start a new brief. All media and plans are local, so no
chat downloads or ZIP creation is required. For transfers, use the existing
`package_export.py` tool.

### Library storage for 100+ videos

Default: `workspace/inbox/director/<uuid>/`. Plan, evidence, previews, voice/scene
cache and master stay together. The Director library lists project status,
master size, path and available disk space. To use an external drive, create an
existing absolute folder on that mounted drive and launch Studio with:

```bash
export YOUCASH_DIRECTOR_DIR="/media/$USER/VideoDrive/YouCashLibrary"
# Optional only: set an already downloaded local Ollama model name
# export YOUCASH_OLLAMA_MODEL="your-local-model"
cargo run --locked
```

The configured directory is automatically a trusted source root. Keep that
drive mounted at the same path, because registered projects reference their
masters there. The database and existing final Studio renders remain under
`workspace/`; back up that directory and the external library separately.
Never delete active receipts, project assets, master files, caches or drafts
without checking whether a render or upload references them. The existing
publisher stages a temporary local copy during upload. Media and credentials
do not belong in Git. This is local storage, not a cloud backup.

For 100 one-hour videos, 2 Mbps video bitrate is roughly 90 GB for masters alone,
and 8 Mbps is roughly 360 GB. Allow additional space for source footage, audio,
caches, final renders, staging and backups; review actual file sizes in Director
before buying storage. A separate backup drive is advisable, and a 1 TB working
drive is a reasonable starting capacity if affordable.

### Thoughtful publishing cadence

Schedule one reviewed, original episode per day if appropriate for your audience,
e.g. 18:00 East Africa Time (change based on your audience, not to evade platform
rules). One daily release is a workflow choice, not protection from policy review.
Use truthful metadata, owned/licensed assets, accurate audience and altered/AI
disclosure, and original substantive narration. Do not batch-upload interchangeable
templates, repost others' content with minimal edits, or re-upload rejected media
to avoid enforcement. YouTube also has variable channel-level limits.

For the opt-in automatic worker, after OAuth setup and deliberate scheduling of
approved projects, choose an optional local **new upload attempt** limit:

```bash
python3 scripts/youtube_publisher.py run --watch --max-new-uploads-per-24h 1
```

The cap counts persisted upload attempts in a rolling 24-hour window, survives
restarts, and does not stop resuming the same upload session, checking its
schedule, or reconciling cancellation. This is separate from the time that a
video becomes public. Schedule early enough for processing and the cap; if a
planned time is missed, review/reschedule manually. The worker still uses its
existing seven-day horizon, private-first uploads, duplicate-byte detection,
explicit opt-in and verification. Check YouTube Studio for upload exceptions,
copyright and restrictions before release. No method guarantees monetization or
that uploads will never be flagged.

Official guidance:
- https://support.google.com/youtube/answer/2801973
- https://support.google.com/youtube/answer/1311392
- https://support.google.com/youtube/answer/1270709
- https://support.google.com/youtube/answer/10383400

### Thumbnail Studio

Director now renders three 3840 × 2160 landscape JPEG covers automatically
after each completed documentary (or earlier with **Generate three thumbnails**).
Title-led, question-led and story-led compositions use the episode plan by
default. Edit any of the three text fields and regenerate. Import your own
commercially cleared artwork from JPEG, PNG or WebP; without artwork the
engine uses original typographic graphics. Rendering is local FFmpeg, not an
external generative-image service. No additional model, API fee or download.

Select a cover after reviewing all three. The chosen file is recorded beside
the project under `thumbnails/<version>/thumbnail-N.jpg`; Director displays
its absolute path for uploading in YouTube Studio. Selecting a cover is not a
publish action. The current publisher still uploads video only; apply the
chosen thumbnail manually. Changing the underlying brief, episode plan or
artwork invalidates the old selection. Existing rendered Director projects can
generate a new set without rerendering the documentary. A thumbnail error
does not discard a completed master.

The default documentary branding and assistant brief now use **Real Questions**
without a country suffix. Existing local renders and authored stories about
specific regions are preserved; render again if you want updated branding.


### Director narration and motion (optional)
The documentary producer's existing Piper neural backend is now selectable in
Director's creative brief. Install Piper locally (for instance in a Python
virtual environment), obtain a voice model whose license permits your use, and
keep its `.onnx` and matching `.onnx.json` together. Start the studio in the
same terminal with Piper on PATH:

```sh
python3 -m venv ~/.venvs/youcash-voice
source ~/.venvs/youcash-voice/bin/activate
python -m pip install piper-tts
export YOUCASH_PIPER_MODEL="$HOME/voices/your-licensed-voice.onnx"
cargo run
```

Select **Piper (local neural)** in Director and save the brief. Missing Piper
configuration blocks neural rendering rather than silently reverting to Flite.
Voice changes require a fresh rendered review; narration and caption timing
are calculated again from the actual audio. Flite remains a selectable
no-model fallback. The voice model is not included in this repository.

Select **Animated focus** for a subtle camera push-in between the existing
three-second graphic focus changes and twenty-second layout rotations. This is
original animated graphics, not stock footage or character animation; normal
24/30fps renders show the motion, while 1fps storyboard previews show the cuts.
No external video sources or copyrighted voices are downloaded by the engine.
