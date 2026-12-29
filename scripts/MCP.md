# YouCash Private MCP — Real Questions

The MCP adapter is an additional interface to the existing Studio, not a second
editor or renderer. It requires Python 3.10+ and no pip packages, models, new
media copies, or public listening ports. It speaks JSON-RPC MCP over stdio
(protocol versions 2024-11-05 through 2025-11-25). Studio's loopback API remains
the authority for job state, media, approvals, rights, and publishing.

## Start your existing laptop installation

Update the branch that tracks main cleanly; do not reset a branch with personal
changes or an unfinished merge.

```bash
cd ~/work/ongoing/youtubechannel
git status --short
git pull --ff-only origin main
source ~/piper-env/bin/activate
export YOUCASH_PIPER_MODEL="$HOME/voices/en_GB-northern_english_male-medium.onnx"
cargo run
```

Use your actual Piper environment/model path if different. The model and
companion .onnx.json must exist and be licensed for your intended use.

In another terminal, from the repo, check the existing publisher and start its
watch process **only when you intend it to deliver opted-in approved plans**:

```bash
cd ~/work/ongoing/youtubechannel
python3 scripts/youtube_publisher.py status
python3 scripts/youtube_publisher.py run --watch --max-new-uploads-per-24h 1
```

This uses your existing Google authorization; no OAuth JSON goes into the MCP
configuration. Stop the worker with Ctrl+C if you need to pause new delivery.
Already scheduled YouTube videos are managed in YouTube Studio. The cap limits
upload attempts in a rolling 24 hours, not the number of public releases.
Check the cached status for confirmation, not just the local queue.

## Test the adapter locally

```bash
python3 -m unittest discover -s scripts -p 'test_youcash_mcp.py'
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"local-check","version":"1"}}}' '{"jsonrpc":"2.0","method":"notifications/initialized"}' '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"studio_status","arguments":{}}}' | python3 scripts/youcash_mcp.py
```

You should see the initialization response and local health/Piper/disk report.
This is a read-only test. The stdio server should be launched by a client, not
left running alone in a terminal waiting for commands.

## Connect ChatGPT securely from your laptop

OpenAI's [Secure MCP Tunnel guide](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels)
documents the official outbound-only bridge for private stdio MCP servers.
It requires a Platform organization with tunnel permissions, a restricted
runtime API key and a ChatGPT workspace that allows custom MCP plugins. Account
eligibility or costs depend on your setup; this project adds no paid API calls
of its own. If your workspace cannot use tunnels, use a local MCP client instead.

1. In [Platform tunnel settings](https://platform.openai.com/settings/organization/tunnels),
   create a tunnel and associate the intended ChatGPT workspace. Copy its ID.
   Download/install the official [tunnel-client release](https://github.com/openai/tunnel-client/releases).
2. Use a runtime key with Tunnels Read + Use. Enter it **locally**, never into
   chat, GitHub, or a command argument. In a separate terminal:

```bash
cd ~/work/ongoing/youtubechannel
read -rsp 'Tunnel runtime key: ' CONTROL_PLANE_API_KEY; echo
export CONTROL_PLANE_API_KEY
tunnel-client help quickstart
tunnel-client init --sample sample_mcp_stdio_local --profile youcash \
  --tunnel-id YOUR_TUNNEL_ID \
  --mcp-command "python3 $PWD/scripts/youcash_mcp.py"
tunnel-client doctor --profile youcash --explain
tunnel-client run --profile youcash
```

Keep the tunnel client and Studio running. Follow the official current CLI
help if the installed release changes syntax. Never tunnel port 3000 directly:
the Studio API has broader authority than the scoped MCP adapter.

3. In [ChatGPT Plugins](https://chatgpt.com/plugins), choose **+ → Add custom
   MCP server**, name it YouCash, select **Tunnel** and choose your tunnel.
   Configure access according to your workspace and keep the plugin private.
   Create the plugin, inspect its tools, and invoke **studio_status**.
4. Only after the read-only tool succeeds, start production. The tunnel sends
   requested project metadata, script text and selected thumbnail images to
   the assistant; full media and YouTube credentials remain local.

### Local client alternative

If Codex CLI is already installed, register the stdio server locally:

```bash
cd ~/work/ongoing/youtubechannel
codex mcp add youcash -- python3 "$PWD/scripts/youcash_mcp.py"
codex mcp list
```

Other MCP clients can use command `python3` with the absolute script path
as the sole argument. For a nondefault Studio port add `--port 3001`.

## Editorial operating contract

Give the assistant an idea, desired runtime, and rhythm. It should:

1. List existing episodes, research evidence and write a unique episode plan.
2. Create or reuse the brief, save the plan, render first-scene preview and
   generate three thumbnails. Default: Piper, motion, 3-second focus,
   20-second layout, 24 FPS and one worker (low resource usage).
3. Ask for script approval in Director Mode; then start the full render,
   poll the job, and inspect/select a current thumbnail. Do not treat a
   failed render as completed. Watch the full master locally and confirm
   exact review before the assistant registers it.
4. Review rights in Studio using genuine license/source evidence. The MCP
   intentionally cannot attest rights or approve an export. The assistant
   can start the Studio render; watch and approve its exact export in Studio.
5. Explicitly authorize title, description, date/time, audience and
   synthetic-content choice. The assistant can queue the approved version via
   schedule_youtube (UTC Unix seconds, at least ten minutes in the future).
   A local queue is not proof of upload. Check release_queue and youtube_status
   until the publisher confirms. The existing publisher does not automatically
   upload a selected custom thumbnail; set it in YouTube Studio.
6. Keep the laptop awake for local jobs and upload; once YouTube confirms its
   scheduled publication, the laptop need not stay awake for that release.

No shell tool, arbitrary file access, arbitrary URLs, secret retrieval, public
HTTP listener, blanket rights approval, or direct Google API calls are exposed
through this MCP. The explicit review/authorization booleans are client
confirmation checkpoints, not a cryptographic identity or proof of approval.
Retain the local Studio approvals, review ChatGPT write-tool confirmations,
and share the plugin only with trusted workspace users. Full video review is
local; the MCP can return thumbnails but does not stream large MP4 downloads.
