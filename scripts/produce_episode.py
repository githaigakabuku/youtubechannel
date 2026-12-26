#!/usr/bin/env python3
"""Render an original episode's selected Shorts via the existing YouCash API.

No transcription, third-party media download, publishing, or render approval is
performed. Each clip gets a new project; the source is copied into that project's
local asset store. All HTTP traffic goes directly to the IPv4 loopback address.
"""
import argparse
from contextlib import closing
import datetime as dt
import hashlib
import http.client
import json
import math
from pathlib import Path
import re
import sys
import time
from urllib.parse import urlencode
import uuid


MAX_SOURCE_BYTES = 512 * 1024 * 1024
DEFAULT_STYLE = {
    "caption_color": "#FFFFFF",
    "caption_position": "lower",
    "caption_size": 58,
}
SRT_TIMESTAMP = re.compile(r"^(\d{2,}):([0-5]\d):([0-5]\d)[,.](\d{3})$")
SRT_RANGE = re.compile(r"^(\S+)\s*-->\s*(\S+)(?:\s+.*)?$")


class ProductionError(Exception):
    pass


def number(value, label):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ProductionError(f"{label} must be a finite number of seconds")
    try:
        finite = math.isfinite(value)
    except OverflowError:
        finite = False
    if not finite:
        raise ProductionError(f"{label} must be a finite number of seconds")
    return round(float(value), 3)


def required_text(value, label, limit, utf8_bytes=False):
    if not isinstance(value, str) or not value.strip():
        raise ProductionError(f"{label} must be nonempty text")
    value = value.strip()
    length = len(value.encode("utf-8")) if utf8_bytes else len(value)
    if length > limit:
        raise ProductionError(f"{label} exceeds {limit} " + ("UTF-8 bytes" if utf8_bytes else "characters"))
    return value


def srt_seconds(value):
    match = SRT_TIMESTAMP.fullmatch(value)
    if not match:
        raise ProductionError(f"Invalid SRT timestamp: {value}")
    h, m, s, ms = map(int, match.groups())
    return h * 3600 + m * 60 + s + ms / 1000


def read_srt(path):
    try:
        raw = path.read_text(encoding="utf-8-sig")
    except (OSError, UnicodeError) as exc:
        raise ProductionError(f"Cannot read SRT {path}: {exc}") from exc
    cues = []
    for block in re.split(r"\n[ \t]*\n", raw.strip()):
        lines = block.splitlines()
        if lines and lines[0].strip().isdigit():
            lines.pop(0)
        if len(lines) < 2:
            raise ProductionError(f"Invalid or empty SRT cue in {path}")
        match = SRT_RANGE.fullmatch(lines.pop(0).strip())
        if not match:
            raise ProductionError(f"Invalid SRT range in {path}")
        cues.append({
            "start": srt_seconds(match.group(1)),
            "end": srt_seconds(match.group(2)),
            "text": " ".join(line.strip() for line in lines if line.strip()),
        })
    return cues


def prepare_captions(cues, source_in, source_out, timebase):
    """Return sorted output-relative cues; clip source-relative cues at cut edges.

    Overlapping captions are rejected to prevent multiple simultaneous caption
    lines. Output-relative captions are not shifted and must fit the clip.
    """
    if timebase not in ("source", "output"):
        raise ProductionError("caption_timebase must be 'source' or 'output'")
    if not isinstance(cues, list) or not cues:
        raise ProductionError("Provide a nonempty captions array or SRT")
    duration = round(source_out - source_in, 3)
    captions = []
    for i, cue in enumerate(cues, 1):
        if not isinstance(cue, dict):
            raise ProductionError(f"Caption {i} must be an object")
        start = number(cue.get("start"), f"Caption {i} start")
        end = number(cue.get("end"), f"Caption {i} end")
        if start < 0 or end <= start:
            raise ProductionError(f"Caption {i} requires 0 <= start < end")
        if timebase == "source":
            start = round(max(start, source_in) - source_in, 3)
            end = round(min(end, source_out) - source_in, 3)
            if end <= start:
                continue
        elif end > duration:
            raise ProductionError(f"Caption {i} exceeds output duration ({duration:g}s)")
        # Keep editable captions as plain text, not markup or hard line breaks.
        text = cue.get("text")
        if isinstance(text, str):
            text = " ".join(text.split())
        text = required_text(text, f"Caption {i} text", 180)
        captions.append({"text": text, "start": start, "end": end})
    if not captions:
        raise ProductionError("No captions intersect this clip")
    captions.sort(key=lambda cue: (cue["start"], cue["end"]))
    for left, right in zip(captions, captions[1:]):
        if right["start"] < left["end"]:
            raise ProductionError(
                f"Caption overlap at {right['start']:g}s; edit the cues before rendering"
            )
    return captions


def validated_style(value):
    if not isinstance(value, dict):
        raise ProductionError("style must be an object")
    unknown = set(value) - set(DEFAULT_STYLE)
    if unknown:
        raise ProductionError(f"Unknown style fields: {', '.join(sorted(unknown))}")
    style = {**DEFAULT_STYLE, **value}
    if not isinstance(style["caption_color"], str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", style["caption_color"]):
        raise ProductionError("caption_color must be a hex RGB color, e.g. #FFFFFF")
    if style["caption_position"] not in ("upper", "center", "lower"):
        raise ProductionError("caption_position must be upper, center, or lower")
    size = style["caption_size"]
    if type(size) is not int or not 32 <= size <= 96:
        raise ProductionError("caption_size must be an integer between 32 and 96")
    return style


def read_plan(path):
    try:
        plan = json.loads(path.read_text(encoding="utf-8-sig"))
    except (OSError, UnicodeError, ValueError) as exc:
        raise ProductionError(f"Cannot read JSON plan {path}: {exc}") from exc
    if not isinstance(plan, dict) or not isinstance(plan.get("clips"), list) or not plan["clips"]:
        raise ProductionError("Plan must contain a nonempty clips array")
    if len(plan["clips"]) > 50:
        raise ProductionError("Limit one batch to 50 clips")
    results = []
    for i, clip in enumerate(plan["clips"], 1):
        try:
            if not isinstance(clip, dict):
                raise ProductionError("Clip must be an object")
            title = required_text(clip.get("title"), "title", 120, utf8_bytes=True)
            hook = required_text(clip.get("hook"), "hook", 100)
            start = number(clip.get("source_in"), "source_in")
            end = number(clip.get("source_out"), "source_out")
            duration = round(end - start, 3)
            if start < 0 or not 20 <= duration <= 180 or duration != int(duration):
                raise ProductionError(
                    "Use a nonnegative source_in and an exact whole-second clip duration of 20–180 seconds"
                )
            if ("captions" in clip) == ("srt" in clip):
                raise ProductionError("Choose exactly one: captions or srt")
            if "srt" in clip:
                if not isinstance(clip["srt"], str) or not clip["srt"].strip():
                    raise ProductionError("srt must be a file path")
                cues = read_srt(path.parent / clip["srt"])
            else:
                cues = clip["captions"]
            timebase = clip.get("caption_timebase", "output")
            captions = prepare_captions(cues, start, end, timebase)
            style = validated_style(clip.get("style", {}))
            results.append({
                "title": title, "hook": hook, "source_in": start,
                "source_out": end, "duration": int(duration),
                "caption_timebase": timebase, "captions": captions, "style": style,
            })
        except ProductionError as exc:
            raise ProductionError(f"Clip {i}: {exc}") from exc
    return results


def safe_id(value, label):
    if not isinstance(value, str):
        raise ProductionError(f"Invalid {label} from server")
    try:
        if str(uuid.UUID(value)) != value:
            raise ValueError
    except ValueError as exc:
        raise ProductionError(f"Invalid {label} from server") from exc
    return value


class YouCash:
    def __init__(self, port, timeout=120):
        self.port = port
        self.timeout = timeout

    def connect(self):
        return http.client.HTTPConnection("127.0.0.1", self.port, timeout=self.timeout)

    @staticmethod
    def expect_ok(response, method, path):
        if not 200 <= response.status < 300:
            body = response.read(16_384).decode("utf-8", errors="replace")
            raise ProductionError(f"{method} {path}: HTTP {response.status} {body}")

    def request(self, method, path, data=None, source=None):
        with closing(self.connect()) as connection:
            if source is not None:
                with source.open("rb") as media:
                    connection.request(method, path, body=media, headers={
                        "Content-Type": "application/octet-stream",
                        "Content-Length": str(source.stat().st_size),
                    })
            else:
                payload = None if data is None else json.dumps(data).encode("utf-8")
                connection.request(method, path, body=payload, headers={"Content-Type": "application/json"})
            response = connection.getresponse()
            self.expect_ok(response, method, path)
            try:
                value = json.loads(response.read(4 * 1024 * 1024))
            except (ValueError, UnicodeError) as exc:
                raise ProductionError(f"{method} {path}: invalid JSON response") from exc
            if not isinstance(value, dict):
                raise ProductionError(f"{method} {path}: expected JSON object")
            return value

    def preview(self, project_path, destination):
        path = project_path + "/preview"
        with closing(self.connect()) as connection:
            connection.request("GET", path)
            response = connection.getresponse()
            self.expect_ok(response, "GET", path)
            if response.getheader("Content-Type", "").split(";")[0].strip() != "video/mp4":
                raise ProductionError("Preview response is not video/mp4")
            digest = hashlib.sha256()
            count = 0
            created = False
            try:
                with destination.open("xb") as output:
                    created = True
                    while True:
                        chunk = response.read(1024 * 1024)
                        if not chunk:
                            break
                        if count == 0 and (len(chunk) < 12 or chunk[4:8] != b"ftyp"):
                            raise ProductionError("Preview does not look like an MP4 file")
                        output.write(chunk)
                        count += len(chunk)
                        digest.update(chunk)
                if count == 0:
                    raise ProductionError("Preview is empty")
                expected_length = response.getheader("Content-Length")
                if expected_length is not None and count != int(expected_length):
                    raise ProductionError("Incomplete MP4 preview")
            except BaseException:
                if created:
                    destination.unlink(missing_ok=True)
                raise
            return {"file": str(destination), "bytes": count, "sha256": digest.hexdigest()}


def make_timeline(project_id, asset_id, clip):
    return {
        "version": 1, "project_id": project_id,
        "output": {"width": 1080, "height": 1920, "fps": 30, "duration_seconds": clip["duration"]},
        "hook": clip["hook"],
        "segments": [{
            "asset_id": asset_id,
            "source_in": clip["source_in"], "source_out": clip["source_out"],
            "timeline_start": 0, "timeline_end": clip["duration"],
        }],
        "captions": clip["captions"], "music_asset_id": None, "style": clip["style"],
    }


def wait_for_render(api, project_path, timeline, job_id, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        job = api.request("GET", "/api/jobs/" + job_id)
        if job.get("project_id") != timeline["project_id"]:
            raise ProductionError("Render job does not belong to this project")
        state = job.get("status")
        if state == "failed":
            raise ProductionError(f"Render failed: {job.get('error') or 'unknown error'}")
        if state == "completed":
            project = api.request("GET", project_path)
            if project.get("timeline") != timeline:
                raise ProductionError("Saved timeline changed during rendering; review project before exporting")
            if project.get("approval_status") is not None:
                raise ProductionError("Unexpected approval status; review project in YouCash")
            # Job completion may become visible just before the project update.
            if project.get("status") == "rendered" and project.get("render_path") == job.get("output_path") and job.get("output_path"):
                return
        elif state not in ("queued", "validating", "rendering"):
            raise ProductionError(f"Unknown job state: {state}")
        time.sleep(1)
    raise ProductionError(f"Timed out waiting for render {job_id}; it may still be running in YouCash")


def produce_clip(api, source, clip, destination, rights, timeout, record):
    project = api.request("POST", "/api/projects", {
        "title": clip["title"], "channel_profile": "pov_story", "target_duration": clip["duration"],
    })
    project_id = safe_id(project.get("id"), "project ID")
    record["project_id"] = project_id
    project_path = "/api/projects/" + project_id
    # Avoid server filename length truncation removing the .mp4 suffix.
    asset = api.request("POST", project_path + "/assets/upload?" + urlencode({"filename": "original.mp4"}), source=source)
    asset_id = safe_id(asset.get("id"), "asset ID")
    record["asset_id"] = asset_id
    if asset.get("project_id") != project_id:
        raise ProductionError("Uploaded asset does not belong to this project")
    if not asset.get("width") or not asset.get("height"):
        raise ProductionError("Uploaded source has no video stream")
    if number(asset.get("duration"), "uploaded source duration") + 0.05 < clip["source_out"]:
        raise ProductionError(f"source_out ({clip['source_out']}s) exceeds uploaded source duration")
    approved_asset = api.request("PUT", "/api/assets/" + asset_id + "/rights", rights)
    if approved_asset.get("id") != asset_id or approved_asset.get("review_status") != "approved":
        raise ProductionError("Asset rights confirmation was not recorded")
    timeline = make_timeline(project_id, asset_id, clip)
    api.request("PUT", project_path + "/timeline", timeline)
    saved = api.request("GET", project_path)
    if saved.get("timeline") != timeline:
        raise ProductionError("Stored timeline differs from the plan; refusing to render")
    record["timeline"] = timeline
    job = api.request("POST", project_path + "/render", {})
    job_id = safe_id(job.get("id"), "render job ID")
    record["job_id"] = job_id
    wait_for_render(api, project_path, timeline, job_id, timeout)
    name = re.sub(r"[^a-zA-Z0-9]+", "-", clip["title"]).strip("-").lower()[:48] or "short"
    record.update(api.preview(project_path, destination / f"{name}-{project_id}.mp4"))
    record["status"] = "rendered_review_required"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True, help="Original local MP4 (max 512 MiB)")
    parser.add_argument("--plan", type=Path, required=True, help="JSON clip plan with captions or relative SRT paths")
    parser.add_argument("--output-dir", type=Path, required=True, help="Where to save unapproved review MP4s and manifest")
    parser.add_argument("--port", type=int, default=3000, help="Local YouCash port (default: 3000)")
    parser.add_argument("--timeout", type=int, default=1800, help="Maximum seconds to wait for each render")
    parser.add_argument("--confirm-owned", action="store_true", help="Attest that you own the entire source, its audio/music, and captions and have original commercial rights for the selected platforms")
    parser.add_argument("--rights-evidence", help="Your ownership/permission record, e.g. recording and narration provenance")
    parser.add_argument("--also-instagram", action="store_true", help="Include Instagram in your original commercial rights attestation")
    parser.add_argument("--validate-only", action="store_true", help="Validate plan and source file without creating projects")
    args = parser.parse_args(argv)
    try:
        if not 1 <= args.port <= 65535 or args.timeout <= 0:
            raise ProductionError("Port and timeout must be positive and port must be <= 65535")
        clips = read_plan(args.plan)
        if not args.source.is_file() or args.source.suffix.lower() != ".mp4":
            raise ProductionError("Provide an existing local .mp4 source file")
        source = args.source.resolve()
        if not 0 < source.stat().st_size <= MAX_SOURCE_BYTES:
            raise ProductionError("Source file must be 1 byte to 512 MiB")
        if args.validate_only:
            print(json.dumps({"clips": clips}, indent=2, ensure_ascii=False))
            return 0
        if not args.confirm_owned or not args.rights_evidence or not args.rights_evidence.strip():
            raise ProductionError("Explicit --confirm-owned and --rights-evidence are required before ingesting a source")
        rights = {
            "source": "Creator-provided original footage",
            "rights_basis": "original",
            "allowed_platforms": ["youtube", "instagram"] if args.also_instagram else ["youtube"],
            "commercial_use_allowed": True,
            "attribution_required": False,
            "permission_evidence": args.rights_evidence.strip(),
            "expiry_date": None,
            # This records the user's source-rights attestation only, never
            # approves the finished render or schedules an upload.
            "review_status": "approved",
        }
        api = YouCash(args.port)
        if api.request("GET", "/health") != {"status": "ok", "service": "youcash"}:
            raise ProductionError("Server is not a healthy YouCash instance")
        destination = args.output_dir.resolve()
        destination.mkdir(parents=True, exist_ok=True)
        manifest_path = destination / f"manifest-{uuid.uuid4()}.json"
        manifest = {
            "created_at": dt.datetime.now(dt.timezone.utc).isoformat(),
            "source_filename": source.name,
            "plan_filename": args.plan.name,
            "review_required": True,
            "published": False,
            "clips": [],
        }
        # Reserve the manifest filename before creating any project.
        with manifest_path.open("x", encoding="utf-8") as file:
            json.dump(manifest, file, indent=2, ensure_ascii=False)
        failures = 0
        for index, clip in enumerate(clips, 1):
            record = {"title": clip["title"], "source_in": clip["source_in"],
                      "source_out": clip["source_out"], "status": "started"}
            manifest["clips"].append(record)
            print(f"[{index}/{len(clips)}] {clip['title']} — source {clip['source_in']:g}–{clip['source_out']:g}s", flush=True)
            try:
                produce_clip(api, source, clip, destination, rights, args.timeout, record)
                print(f"  Saved for review: {record['file']}", flush=True)
            except (ProductionError, OSError, http.client.HTTPException) as exc:
                record.update(status="failed", error=str(exc))
                failures += 1
                print(f"  Failed: {exc}", file=sys.stderr, flush=True)
            except KeyboardInterrupt:
                record["status"] = "interrupted"
                raise
            finally:
                # Update only this run's reserved manifest, never an existing
                # project, an earlier manifest, or a rendered MP4.
                temp = manifest_path.with_suffix(".json.tmp")
                with temp.open("x", encoding="utf-8") as file:
                    json.dump(manifest, file, indent=2, ensure_ascii=False)
                    file.write("\n")
                temp.replace(manifest_path)
        print(f"Manifest: {manifest_path}\nReview each MP4 in YouCash; no outputs approved or published.")
        return 1 if failures else 0
    except (ProductionError, OSError, http.client.HTTPException) as exc:
        print(f"Production stopped: {exc}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("Interrupted; existing projects and completed exports remain available for review.", file=sys.stderr)
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
