# Live production dashboard

Start the existing Studio with `cargo run` and open
`http://127.0.0.1:3000/#production`. The Production view refreshes every three
seconds while visible. It uses the read-only `GET /api/production` endpoint and
the existing local Director, SQLite job and publishing queue records.

- CPU is a short Linux /proc/stat sample, RAM uses MemAvailable, and disk
  indicators describe whole filesystem volumes, not just YouCash media.
  Workspace and Director can share a volume. Missing telemetry is unavailable.
- Director progress is actual completed narration/scene counts and encoded
  scene seconds. Joining and packaging are separate stages; no estimated ETA
  or invented overall percent. A scene may take a while before its count
  changes. Old or interrupted renders are never presented as a new job.
- Studio jobs and the publishing queue show their stored states, not actual
  YouTube delivery confirmation or within-FFmpeg frame progress.
- The local stdio MCP adapter records the last 60 tool-call events (name,
  status, timestamp only) in workspace/jobs/mcp-activity.json. The
  production_status tool itself is omitted to avoid poll noise. Tool completion
  means the call returned, not that a background render completed.
- No credentials, prompts, command arguments, private assistant reasoning,
  or raw worker logs are exposed by telemetry. Keep Studio private/local:
  the dashboard is not an authentication layer or a remote monitoring service.
  A separate cloud installation shows that host's resources, not this laptop
  or a ChatGPT/GitHub Actions worker.

No extra package or paid service is needed for telemetry.
