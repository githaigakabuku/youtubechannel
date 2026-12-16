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

Put authorised audio or video in `workspace/inbox/`. The app scans only that directory and streams previews from it. It does not download media or publish to YouTube.

## Make a Short

1. Create a project and scan the inbox.
2. Add each asset's source, rights basis, evidence, allowed platforms, commercial-use permission, expiry, and review decision.
3. Build a continuous sequence of clips, write an original hook, and add captions by hand or import an SRT file. Add an optional approved music asset.
4. Save the editing plan and render. The export is H.264/AAC at 1080 × 1920 and 30 fps.
5. Watch the streamed preview, check captions, sound, safe zones, and rights, then approve or reject with a note.

Final rendering and approval require an approved rights record, YouTube permission, commercial-use permission, and an unexpired date. Licensed, written-permission, public-domain, or review-commentary records need evidence. A short clip is not automatically cleared; review-commentary still requires human assessment.

Each render gets a unique file and job record. Changing the timeline clears its current approval without overwriting the previous rendered file. Changing the rights record for an asset used by a project also clears its approval.

## Checks

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
node --check web/app.js
```

The integration test creates synthetic footage, exercises the rights gate and persistence, runs FFmpeg, and checks the output dimensions, duration, preview, and approval flow.

`workspace/`, build output, media, local databases, credentials, and secrets are excluded from Git. Do not expose the server beyond localhost without adding authentication, CSRF protection, and hardened file access controls.
