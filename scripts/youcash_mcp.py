#!/usr/bin/env python3
"""YouCash private MCP adapter, stdio only. No third-party dependencies."""
import argparse
import base64
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid
from pathlib import Path
from production_status import record_mcp

ROOT = Path(__file__).resolve().parents[1]
LIMIT = 2 * 1024 * 1024
VERSIONS = ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25")


class ToolError(Exception):
    pass


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def uid(value):
    try:
        if str(uuid.UUID(value)) == value:
            return value
    except (ValueError, TypeError, AttributeError):
        pass
    raise ToolError("Expected a canonical UUID from Studio.")


def field(kind, **kw):
    return {"type": kind, **kw}


ID = field("string", format="uuid")
TEXT = field("string")
BOOL = field("boolean")
OBJ = field("object")
INT = field("integer")
BRIEF = field("object", properties={
    "idea": TEXT, "direction": TEXT, "notes": TEXT,
    "target_seconds": field("integer", minimum=20, maximum=3600),
    "beat": field("number", minimum=2, maximum=8),
    "loop": field("number", minimum=12, maximum=60),
    "fps": field("integer", enum=[24, 30]), "workers": field("integer", minimum=1, maximum=4),
    "voice": field("string", enum=["piper", "flite"]),
    "visual_mode": field("string", enum=["motion", "rhythm", "stick"]),
}, required=["idea", "target_seconds"], additionalProperties=False)
TOOLS = {}


def tool(name, description, fields=None, required=None, *, read=False, external=False):
    TOOLS[name] = {
        "name": name, "description": description,
        "inputSchema": field("object", properties=fields or {},
                             required=required or [], additionalProperties=False),
        "annotations": {"readOnlyHint": read, "destructiveHint": not read,
                        "idempotentHint": read, "openWorldHint": external},
    }


def director(name, description, fields=None, required=None, **kw):
    tool(name, description, {"id": ID, **(fields or {})}, ["id", *(required or [])], **kw)


tool("production_status", "Read live host CPU, RAM, disk, render stages, publishing queue and recent MCP activity.", read=True)
tool("studio_status", "Check YouCash health, local disk and Piper readiness.", read=True)
tool("director_list", "List existing Director episodes; reuse instead of duplicating.", read=True)
director("director_get", "Read the episode, plan, research, job progress, and render readiness.", read=True)
tool("director_create", "Create a new local creative brief, defaulting to Piper, animated focus, 3-second beats and 20-second layout rotation. Research independently first; do not duplicate existing episodes.", {"brief": BRIEF}, ["brief"])
director("director_save_brief", "Replace a draft brief. Changes invalidate existing plan approval and media; use only when revision is needed.", {"brief": BRIEF}, ["brief"])
director("director_save_plan", "Save researched original documentary JSON. Must match brief target_seconds; scenes have chapter, heading, takeaway and narration; sources have verified title, url, notes. For stick visual mode each scene requires storyboard shots with setting (home, street, cafe, park, bedroom) and action (alone, phone, talk, confront, leave, cry, walk, meet, hug, hold_hands, wait, sit, pack, draw). Optional companion (partner/friend/support), mood (auto/warm/cold/overcast/night/rain/golden), camera (auto/wide/medium/close/two_shot/detail/pan), emotion (auto/calm/happy/sad/shocked/angry/worried/relieved), and cue (one-based spoken chunk index; start at 1, strictly increasing, all shots or none). Label fictional stories as fiction.", {"plan": OBJ}, ["plan"])
director("director_preview", "Start a low-cost first-scene review render. Poll director_get; do not assume completion.")
director("director_render", "Start the full local documentary render. Existing exact script approval is required. Poll director_get.")
director("director_thumbnails", "Generate three original thumbnails; replacing a set clears its selection.", {"texts": field("array", items=TEXT, minItems=3, maxItems=3)})
director("director_thumbnail", "Inspect one current thumbnail as a JPEG image.", {"version": ID, "slot": field("integer", minimum=1, maximum=3)}, ["version", "slot"], read=True)
director("director_select_thumbnail", "Select a thumbnail from the current version. This alone does not upload it to YouTube.", {"version": ID, "slot": field("integer", minimum=1, maximum=3)}, ["version", "slot"])
director("director_register", "Send the complete master to Studio as an unapproved draft. Only call after the user explicitly confirms watching and reviewing this exact master locally; never infer review.", {"user_reviewed": BOOL}, ["user_reviewed"])
tool("studio_projects", "List existing Studio projects.", read=True)
director("studio_project", "Inspect one Studio project, including approval status.", read=True)
director("studio_assets", "Inspect asset rights and evidence; never invent or auto-approve permissions.", read=True)
director("studio_render", "Start a Studio export using its existing timeline and rights checks.")
director("studio_jobs", "Read render jobs for one Studio project.", read=True)
director("studio_job", "Read one render job by its job ID.", read=True)
director("release_queue", "List existing publication handoffs for a Studio project.", read=True)
director("schedule_youtube", "Queue approved export for the existing LOCAL YouTube worker. Only call after the user explicitly authorizes this exact video, title, schedule and audience/disclosure choices. Checks existing rights, approval and duplicate rules. Does not itself upload; worker must be running.", {
    "title": field("string", minLength=1, maxLength=100),
    "description": field("string", maxLength=5000),
    "scheduled_at": INT, "made_for_kids": BOOL, "synthetic": BOOL,
    "user_authorized": BOOL,
}, ["title", "description", "scheduled_at", "made_for_kids", "synthetic", "user_authorized"], external=True)
tool("youtube_status", "Read cached channel and delivery status, never OAuth secrets.", read=True)


def validate(value, schema):
    typ = schema["type"]
    good = {"object": lambda: isinstance(value, dict), "array": lambda: isinstance(value, list),
            "string": lambda: isinstance(value, str), "boolean": lambda: type(value) is bool,
            "integer": lambda: type(value) is int, "number": lambda: type(value) in (int, float)}
    if not good[typ]():
        raise ToolError("Invalid tool argument type: expected " + typ)
    if "enum" in schema and value not in schema["enum"]:
        raise ToolError("Unsupported option.")
    if typ == "object":
        props = schema.get("properties", {})
        if any(k not in value for k in schema.get("required", [])):
            raise ToolError("Missing required tool argument.")
        if schema.get("additionalProperties") is False and set(value) - set(props):
            raise ToolError("Unknown tool argument.")
        for k in value.keys() & props.keys():
            validate(value[k], props[k])
    if typ == "array":
        if not schema.get("minItems", 0) <= len(value) <= schema.get("maxItems", LIMIT):
            raise ToolError("Invalid number of items.")
        for item in value:
            validate(item, schema["items"])
    if typ == "string":
        if schema.get("format") == "uuid":
            uid(value)
        if not schema.get("minLength", 0) <= len(value) <= schema.get("maxLength", LIMIT):
            raise ToolError("Invalid text length.")
    if typ in ("integer", "number") and not schema.get("minimum", -float("inf")) <= value <= schema.get("maximum", float("inf")):
        raise ToolError("Number out of range.")


class Studio:
    def __init__(self, port):
        self.base = f"http://127.0.0.1:{port}"
        # Ignore HTTP proxy settings: Studio calls must stay on loopback.
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())

    def request(self, path, data=None, image=False):
        body = None if data is None else json.dumps(data, allow_nan=False).encode()
        if body is not None and len(body) > 1024 * 1024:
            raise ToolError("Studio request exceeds 1 MiB.")
        req = urllib.request.Request(self.base + path, data=body,
                                     headers={"Content-Type": "application/json"})
        try:
            with self.opener.open(req, timeout=30) as resp:
                raw = resp.read(LIMIT + 1)
                if len(raw) > LIMIT:
                    raise ToolError("Studio response too large.")
                if image:
                    if resp.headers.get_content_type() != "image/jpeg":
                        raise ToolError("Expected a thumbnail JPEG.")
                    return [{"type": "image", "mimeType": "image/jpeg",
                             "data": base64.b64encode(raw).decode("ascii")}]
                return json.loads(raw)
        except urllib.error.HTTPError as exc:
            raw = exc.read(4096)
            try:
                error = json.loads(raw)
                detail = error.get("error", error.get("message", ""))
            except (ValueError, AttributeError):
                detail = ""
            raise ToolError(f"Studio HTTP {exc.code}: {str(detail)[:1000]}") from None
        except (OSError, ValueError):
            raise ToolError("Studio unavailable or invalid response. Start cargo run locally; check status before retrying writes.") from None

    def call(self, name, args):
        if name not in TOOLS:
            raise ToolError("Unknown tool.")
        validate(args, TOOLS[name]["inputSchema"])
        ident = args.get("id")
        d = f"/api/director/{ident}"
        p = f"/api/projects/{ident}"
        if name == "production_status":
            return self.request("/api/production")
        if name == "studio_status":
            summary = self.request("/api/director")
            return {"health": self.request("/health"), "workspace": self.request("/api/workspace"),
                    "piper_ready": summary["piper_ready"], "free_bytes": summary["free_bytes"]}
        if name == "director_list":
            return self.request("/api/director")
        if name in ("director_create", "director_save_brief"):
            brief = {"beat": 3, "loop": 20, "fps": 24, "workers": 1, "voice": "piper",
                     "visual_mode": "motion", **args["brief"]}
            return self.request("/api/director" if name == "director_create" else d + "/save", brief)
        if name == "director_get":
            return self.request(d)
        if name == "director_save_plan":
            return self.request(d + "/save_plan", {"plan": args["plan"]})
        if name in ("director_preview", "director_render"):
            return self.request(d + "/" + name.removeprefix("director_"), {})
        if name == "director_thumbnails":
            return self.request(d + "/thumbnails", {k: args[k] for k in ("texts",) if k in args})
        if name == "director_thumbnail":
            return self.request(d + f"/thumb/{args['version']}/{args['slot']}", image=True)
        if name == "director_select_thumbnail":
            return self.request(d + "/select_thumbnail", {"version": args["version"], "slot": args["slot"]})
        if name == "director_register":
            if not args["user_reviewed"]:
                raise ToolError("User must review the complete master first.")
            return self.request(d + "/register", {"reviewed": True})
        if name == "studio_projects":
            return self.request("/api/projects")
        if name == "studio_project":
            return self.request(p)
        if name in ("studio_assets", "studio_jobs", "release_queue"):
            return self.request(p + "/" + {"studio_assets": "assets", "studio_jobs": "jobs",
                                          "release_queue": "publishing"}[name])
        if name == "studio_job":
            return self.request(f"/api/jobs/{ident}")
        if name == "studio_render":
            return self.request(p + "/render", {})
        if name == "schedule_youtube":
            if not args["user_authorized"]:
                raise ToolError("Explicit authorization for this release required.")
            if args["scheduled_at"] < time.time() + 600:
                raise ToolError("Choose a release at least ten minutes in the future (UTC Unix seconds).")
            return self.request(p + "/publishing", {"platform": "youtube", "auto_youtube": True,
                "title": args["title"], "description": args["description"],
                "scheduled_at": args["scheduled_at"], "youtube_made_for_kids": args["made_for_kids"],
                "youtube_synthetic": args["synthetic"]})
        if name == "youtube_status":
            # Fixed executable and command; stdout is the existing sanitized report.
            result = subprocess.run([sys.executable, str(ROOT / "scripts/youtube_publisher.py"), "status"],
                                    cwd=ROOT, capture_output=True, timeout=15, check=False)
            if result.returncode or len(result.stdout) > LIMIT:
                raise ToolError("Publisher status unavailable. Verify local setup.")
            return json.loads(result.stdout)
        raise ToolError("Unknown tool.")


INSTRUCTIONS = (
    "Real Questions editorial workflow: user supplies idea and rhythm; research verified sources, "
    "write original scripts, save plan, request human script approval in Director Mode, preview/render "
    "using Piper, inspect three thumbnails, and ask user to watch full video locally. Never claim review "
    "without it. Register reviewed master, ask user to attest rights in Studio and approve exact export. "
    "Never auto-certify rights or approval. Only queue a release after explicit authorization and audience "
    "and synthetic-content choices; check queue first. Poll jobs and cached YouTube confirmation; "
    "do not claim upload from a local queue. Do not chase trends or copy protected media. "
    "Use local publisher worker with one-upload-per-day cap."
)


def response(studio, request):
    if not isinstance(request, dict) or request.get("jsonrpc") != "2.0":
        return {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid request"}}
    method, ident = request.get("method"), request.get("id")
    if "id" not in request:
        return None
    out = {"jsonrpc": "2.0", "id": ident}
    params = request.get("params", {})
    try:
        if not isinstance(params, dict):
            raise ToolError("Expected object params.")
        if method == "initialize":
            v = params.get("protocolVersion")
            result = {"protocolVersion": v if v in VERSIONS else VERSIONS[-1],
                      "capabilities": {"tools": {"listChanged": False}},
                      "serverInfo": {"name": "youcash", "version": "1.0.0"},
                      "instructions": INSTRUCTIONS}
        elif method == "ping":
            result = {}
        elif method == "tools/list":
            result = {"tools": list(TOOLS.values())}
        elif method == "tools/call":
            name = params.get("name")
            audit = isinstance(name, str) and name in TOOLS and name != "production_status"
            if audit:
                record_mcp(ROOT, name, "started")
            try:
                name = params.get("name")
                if not isinstance(name, str):
                    raise ToolError("Missing tool name.")
                value = studio.call(name, params.get("arguments", {}))
                content = value if name == "director_thumbnail" else [
                    {"type": "text", "text": json.dumps(value, ensure_ascii=False)}]
                result = {"content": content}
            except ToolError as exc:
                result = {"isError": True, "content": [{"type": "text", "text": str(exc)}]}
            except (OSError, ValueError, KeyError, subprocess.TimeoutExpired):
                result = {"isError": True, "content": [{"type": "text", "text": "Local operation failed. Inspect Studio before retrying."}]}
            if audit:
                record_mcp(ROOT, name, "failed" if result.get("isError") else "completed")
        else:
            return {**out, "error": {"code": -32601, "message": "Method not found"}}
        return {**out, "result": result}
    except ToolError as exc:
        return {**out, "error": {"code": -32602, "message": str(exc)}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=int(os.environ.get("YOUCASH_PORT", "3000")))
    args = parser.parse_args()
    if not 1 <= args.port <= 65535:
        parser.error("invalid port")
    studio = Studio(args.port)
    # MCP stdio uses one JSON-RPC message per line; stdout contains protocol only.
    while line := sys.stdin.buffer.readline(LIMIT + 1):
        if len(line) > LIMIT:
            while not line.endswith(b"\n") and line:
                line = sys.stdin.buffer.readline(LIMIT + 1)
            result = {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Message too large"}}
        else:
            try:
                result = response(studio, json.loads(line))
            except (ValueError, RecursionError):
                result = {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Invalid JSON"}}
        if result is not None:
            print(json.dumps(result, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
