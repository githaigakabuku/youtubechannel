# YouCash Studio

YouCash is a local-first workspace for turning original or rights-cleared footage into vertical Shorts. The first MVP includes project persistence, a local media inbox, a per-asset rights ledger, a structured timeline editor, FFmpeg rendering, browser preview, and human approval.

## Requirements

- Rust and Cargo
- FFmpeg and FFprobe
- A modern browser

## Start the studio

```sh
cargo run
```

Open <http://127.0.0.1:3000>. The server binds to loopback only. Set `YOUCASH_PORT` to choose a different local port. The SQLite database and working files are created under `workspace/`.

Put authorised audio or video in `workspace/inbox/`. The app scans only that directory and streams previews from it. To register source files from another local folder, set `YOUCASH_SOURCE_DIRS` to one or more allowed directories (use the platform's path-list separator). It does not download media or publish to YouTube.

## Make a Short

1. Create a project and scan the inbox.
2. Add each asset's source, rights basis, evidence, allowed platforms, commercial-use permission, expiry, and review decision.
3. Build a continuous sequence of clips, write an original hook, and add captions by hand or import an SRT file. Add an optional approved music asset.
4. Save the editing plan and render. The export is H.264/AAC at 1080 × 1920 and 30 fps.
5. Watch the streamed preview, check captions, sound, safe zones, and rights, then approve or reject with a note.

## Find moments in a long source

The Short Builder has a long-source panel with a folder browser. Choose a video from `workspace/inbox/`, your home `Downloads/` folder, or a directory in `YOUCASH_SOURCE_DIRS`, then register it and start analysis. Registration canonicalizes the path and keeps the original video in place. The source must contain both video and audio.

Transcription uses the local Whisper CLI and cached model. The default is `base`; set `YOUCASH_WHISPER_MODEL` to another cached model name if desired. Set `YOUCASH_WHISPER_BIN` if the CLI is not named `whisper`, and `WHISPER_MODEL_DIR` if models are not in `~/.cache/whisper`. Audio is processed in ten-minute chunks with two seconds of overlap, and progress/transcript are retained in the local database. The machine needs FFmpeg, FFprobe, the Whisper CLI and the selected model already installed; offline analysis does not download a model.

Candidate ranking is optional and sends transcript text only to the selected provider. In the Short Builder, select Gemini, Groq, OpenRouter, OpenAI, or local Ollama, enter the model ID, set a per-job estimated spend limit, and test the connection. Gemini, Groq, OpenRouter, and OpenAI also need that provider's key. For a provider's free tier, choose a model that the provider currently marks free; the default model can change and may not be free for your account. Keys tested through the UI are held in server memory until YouCash exits, not saved in the browser or workspace. Restarting YouCash clears them. Local Ollama needs no key or internet: install Ollama, pull a small instruction model such as `qwen2.5:3b`, run `ollama serve`, and choose Ollama in the builder. Local calls go to `127.0.0.1:11434`, use the same `agents/shorts/` role files, and ask Ollama to unload the model after two minutes idle. Set `YOUCASH_OLLAMA_URL` only if your local Ollama listens elsewhere.

Alternatively, configure the key and a positive per-job spend ceiling in the server environment before starting YouCash:

```sh
# Use one provider key/model pair. The API key remains in this shell's
# environment; do not put real keys in this file or commit them.
export GEMINI_API_KEY='your-key'
export GEMINI_MODEL='gemini-4-hydrogen' # Choose a model enabled for your account.
export YOUCASH_AI_MAX_COST_USD='1.00'   # App-side estimate guardrail, not a provider cap.
# Only if your provider dashboard confirms this exact model is free:
# export YOUCASH_AI_INPUT_USD_PER_MILLION='0'
# export YOUCASH_AI_OUTPUT_USD_PER_MILLION='0'
# Alternative: GROQ_API_KEY/GROQ_MODEL, OPENROUTER_API_KEY/OPENROUTER_MODEL,
# or OPENAI_API_KEY/OPENAI_MODEL. Check live free-tier quotas first.
cargo run
```

Setting estimate rates to zero disables YouCash's estimate-based spend guard for those calls. Do that only for a model confirmed free for your account; it does not stop provider charges if the model is paid or the provider changes its tier.

Without a provider key or positive spend estimate, transcription is preserved and the job waits for provider configuration. The agent folder contains separate role instructions for Moment Scout and Hook Writer. Configure each role with its own provider/key/model, or let Hook Writer fall back to Moment Scout's configuration. Analysis calls the roles sequentially; this is a small explicit orchestration flow, not multiple autonomous services. Choose **Analyze / resume** to run them on the saved transcript. Candidate suggestions and hooks are drafts. Selecting one creates editable source timing, caption cues, and a POV hook in the existing editor; it does not clear the asset rights gate or replace human review. A source registered for analysis is not automatically rights-cleared.

The first implementation returns up to ten transcript-based candidate moments. The renderer defaults to a white/black top hook card for three seconds, neon-accent captions, and music delayed until after the hook. These visual defaults are not configurable yet. The workflow does not yet analyze visual scenes, identify styling from a reference, or guarantee that a three-hour job finishes within a particular time. Measure those on representative footage before relying on the full milestone.

The `agents/shorts/` folder contains runtime-loaded role instructions for Moment Scout and Hook Writer. Configure each role independently in the Short Builder; the roles can use separate providers and keys, or Hook Writer falls back to Moment Scout's provider. Supported adapters are Gemini, Groq, OpenRouter, and OpenAI. Their defaults are examples, not promises of free access—check the provider dashboard and choose a model available to your account. The selected model is called separately for each role; this is a small sequential orchestration pipeline, not a fully autonomous multi-agent system.

Product briefs for the requested caption/hook/music defaults and long-form workflow are in [docs/video-workflow.md](docs/video-workflow.md). Free hosted-model options, provider terms, and quotas are documented in [docs/freetrial.md](docs/freetrial.md).

Final rendering and approval require an approved rights record, YouTube permission, commercial-use permission, and an unexpired date. Licensed, written-permission, public-domain, or review-commentary records need evidence. A short clip is not automatically cleared; review-commentary still requires human assessment.

Each render gets a unique file and job record. Changing the timeline clears its current approval without overwriting the previous rendered file. Changing the rights record for an asset used by a project also clears its approval.

## Checks

```sh
cargo fmt --check
cargo test --offline
cargo clippy --all-targets --all-features -- -D warnings
node --check web/app.js
```

The integration test creates synthetic footage, exercises the rights gate and persistence, runs FFmpeg, and checks the output dimensions, duration, preview, and approval flow.

`workspace/`, build output, media, local databases, credentials, and secrets are excluded from Git. Do not expose the server beyond localhost without adding authentication, CSRF protection, and hardened file access controls.
