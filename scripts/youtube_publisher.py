#!/usr/bin/env python3
"""Local, opt-in delivery of approved YouCash renders using the YouTube Data API.

No dependencies beyond Python 3; no account credentials or media are sent to
GitHub. Upload privately first, then schedule only after a fresh rights check.
"""
import argparse
import base64
import contextlib
import datetime as dt
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import webbrowser

ROOT = Path(__file__).resolve().parents[1]
AUTH = "https://accounts.google.com/o/oauth2/v2/auth"
TOKEN = "https://oauth2.googleapis.com/token"
API = "https://www.googleapis.com/youtube/v3/"
UPLOAD = "https://www.googleapis.com/upload/youtube/v3/videos"
SCOPES = ("https://www.googleapis.com/auth/youtube.force-ssl",
          "https://www.googleapis.com/auth/youtube.readonly")
CHUNK = 8 * 1024 * 1024
MIN_LEAD = 120
HORIZON = 7 * 86400
MAX_MEDIA = 16 * 1024 * 1024 * 1024
ID = re.compile(r"^[A-Za-z0-9_-]{1,128}$")
STATES = {"uploading", "private", "scheduled_on_youtube", "published_verified",
          "canceled_on_youtube", "needs_review", "waiting_for_processing", "waiting_for_daily_slot", "missed_time", "error"}

class PublisherError(Exception):
    pass

class ManualReview(PublisherError):
    """Ambiguous remote state. Never start another upload for this job."""

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None

# Do not forward OAuth tokens, upload URLs, or local media via a configured proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())

def request(method, url, body=None, headers=None, accepted=(200,), timeout=90):
    req = urllib.request.Request(url, data=body, headers=headers or {}, method=method)
    try:
        response = OPENER.open(req, timeout=timeout)
    except urllib.error.HTTPError as e:
        response = e
    except (OSError, TimeoutError) as e:
        raise PublisherError("Network request interrupted; retry the existing session") from e
    with response as r:
        code = r.code
        if code not in accepted:
            # Never include URLs, response bodies, tokens or session IDs in logs.
            raise PublisherError(f"HTTP {code} from service")
        return code, r.headers, r.read()

def decode(data):
    try:
        return json.loads(data)
    except (ValueError, TypeError) as e:
        raise PublisherError("Invalid service response") from e

def json_body(data):
    return json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()

def form_post(url, fields):
    return decode(request("POST", url, urllib.parse.urlencode(fields).encode(),
                          {"Content-Type": "application/x-www-form-urlencoded"})[2])

def iso(stamp):
    return dt.datetime.fromtimestamp(stamp, dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

def parse_time(s):
    try:
        return int(dt.datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp())
    except (ValueError, AttributeError, TypeError):
        return None

def atomic_json(path, obj, private=True):
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700 if private else 0o755)
    fd, name = tempfile.mkstemp(dir=path.parent, prefix=".yt-")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(obj, f, indent=2, ensure_ascii=False)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        os.replace(name, path)
        if os.name != "nt":
            os.chmod(path, 0o600 if private else 0o644)
    finally:
        if os.path.exists(name):
            os.unlink(name)

def load_json(path, default=None):
    if not path.exists():
        if default is None:
            raise PublisherError("Missing local configuration. Run connect first.")
        return default
    return decode(path.read_bytes())

@contextlib.contextmanager
def exclusive(path):
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    try:
        fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError as e:
        raise PublisherError("Publisher is locked. If it crashed, verify it has stopped before removing the lock.") from e
    try:
        with os.fdopen(fd, "w") as f:
            f.write(str(os.getpid()))
        yield
    finally:
        path.unlink(missing_ok=True)

def safe_id(value):
    if not isinstance(value, str) or not ID.fullmatch(value):
        raise PublisherError("Invalid service identifier")
    return value

def upload_url(value):
    u = urllib.parse.urlsplit(value or "")
    if (u.scheme != "https" or u.netloc not in
            {"www.googleapis.com", "youtube.googleapis.com", "upload.youtube.googleapis.com"}
            or u.path != "/upload/youtube/v3/videos" or not u.query or u.fragment):
        raise ManualReview("Unexpected upload session location")
    return value

class YouTube:
    def __init__(self, config, config_path=None, access_token=None):
        self.config = config
        self.config_path = config_path
        self.token = access_token
        self.expires = time.time() + 300 if access_token else 0

    def bearer(self):
        if self.token and time.time() < self.expires - 60:
            return self.token
        r = form_post(TOKEN, {"client_id": self.config["client_id"],
                              "client_secret": self.config["client_secret"],
                              "refresh_token": self.config["refresh_token"],
                              "grant_type": "refresh_token"})
        self.token = r.get("access_token")
        if not self.token:
            raise PublisherError("Google did not return an access token; reconnect locally.")
        self.expires = time.time() + int(r.get("expires_in", 3600))
        if r.get("refresh_token"):
            self.config["refresh_token"] = r["refresh_token"]
            if self.config_path:
                atomic_json(self.config_path, self.config)
        return self.token

    def call(self, method, url, body=None, headers=None, accepted=(200,)):
        h = {"Authorization": "Bearer " + self.bearer(), **(headers or {})}
        return request(method, url, body, h, accepted)

    def json(self, method, resource, query, data=None):
        body = json_body(data) if data is not None else None
        return decode(self.call(method, API + resource + "?" + urllib.parse.urlencode(query),
                                body, {"Content-Type": "application/json"} if body else None)[2])

    def channel(self):
        items = self.json("GET", "channels", {"part": "id,snippet", "mine": "true", "maxResults": 50}).get("items", [])
        if len(items) != 1:
            raise PublisherError("Google consent must select exactly one YouTube channel.")
        return safe_id(items[0]["id"]), items[0]["snippet"]["title"]

    def verify_channel(self):
        channel, title = self.channel()
        if channel != self.config["channel_id"]:
            raise PublisherError("Authenticated channel changed. No upload performed.")
        return title

    def video(self, video_id):
        items = self.json("GET", "videos", {"part": "snippet,status", "id": safe_id(video_id)}).get("items", [])
        if len(items) != 1:
            raise ManualReview("Uploaded video not found in the selected channel")
        v = items[0]
        if v.get("snippet", {}).get("channelId") != self.config["channel_id"]:
            raise ManualReview("Video belongs to a different channel")
        return v["status"]

    def start_upload(self, entry, size):
        # Deliberately do not provide publishAt until after the upload and a
        # fresh local approval check. A delayed upload can never go public.
        meta = {"snippet": {"title": entry["title"], "description": entry["description"],
                            "categoryId": "27"},
                "status": status_fields(entry)}
        _, headers, _ = self.call("POST", UPLOAD + "?uploadType=resumable&part=snippet,status",
                                  json_body(meta), {"Content-Type": "application/json; charset=UTF-8",
                                  "X-Upload-Content-Length": str(size), "X-Upload-Content-Type": "video/mp4"},
                                  accepted=(200, 201))
        return upload_url(headers.get("Location"))

    def upload(self, session, path, size):
        session = upload_url(session)
        # Query the persisted session before every attempt. A lost completion
        # response is resolved against that same session, not a second insert.
        try:
            code, headers, body = self.call("PUT", session, b"", {
                "Content-Length": "0", "Content-Range": f"bytes */{size}"}, (200, 201, 308, 404, 410))
        except PublisherError:
            raise
        if code in (404, 410):
            raise ManualReview("Upload session expired or disappeared; reconcile in YouTube Studio")
        if code in (200, 201):
            return safe_id(decode(body).get("id"))
        pos = uploaded_bytes(headers.get("Range"), size)
        with path.open("rb") as f:
            while pos < size:
                f.seek(pos)
                chunk = f.read(min(CHUNK, size - pos))
                if not chunk:
                    raise ManualReview("Prepared media changed during upload")
                end = pos + len(chunk) - 1
                code, headers, body = self.call("PUT", session, chunk, {
                    "Content-Type": "video/mp4", "Content-Length": str(len(chunk)),
                    "Content-Range": f"bytes {pos}-{end}/{size}"}, (200, 201, 308, 404, 410))
                if code in (200, 201):
                    return safe_id(decode(body).get("id"))
                if code in (404, 410):
                    raise ManualReview("Upload session expired; reconcile in YouTube Studio")
                new = uploaded_bytes(headers.get("Range"), size)
                if new <= pos or new > end + 1:
                    raise PublisherError("Upload made no safe progress; retry existing session")
                pos = new
        raise PublisherError("Upload finished without receipt; retry existing session")

    def set_schedule(self, video_id, entry, when=None):
        if when is not None and when < time.time() + MIN_LEAD:
            raise PublisherError("Release time is too close or has passed; keeping video private")
        status = status_fields(entry)
        if when is not None:
            status["publishAt"] = iso(when)
        self.json("PUT", "videos", {"part": "status"}, {"id": safe_id(video_id), "status": status})
        return self.video(video_id)

def uploaded_bytes(header, size):
    if not header:
        return 0
    m = re.fullmatch(r"bytes=0-(\d+)", header)
    if not m or int(m[1]) >= size:
        raise ManualReview("Invalid resumable upload range")
    return int(m[1]) + 1

def status_fields(entry):
    # Explicit YouTube audience and altered-content settings. No default public.
    if type(entry.get("youtube_made_for_kids")) is not bool or type(entry.get("youtube_synthetic")) is not bool:
        raise PublisherError("Audience and synthetic-content disclosure must be set")
    return {"privacyStatus": "private", "selfDeclaredMadeForKids": entry["youtube_made_for_kids"],
            "containsSyntheticMedia": entry["youtube_synthetic"]}

def connect(client_file, config_path):
    client = load_json(client_file).get("installed")
    if not isinstance(client, dict) or not client.get("client_id") or not client.get("client_secret"):
        raise PublisherError("Use an OAuth Desktop app client JSON downloaded from Google Cloud.")
    verifier = secrets.token_urlsafe(64)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    state = secrets.token_urlsafe(32)
    result = {}
    class Callback(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass
        def do_GET(self):
            u = urllib.parse.urlsplit(self.path)
            q = urllib.parse.parse_qs(u.query)
            if u.path != "/oauth2callback" or not secrets.compare_digest(q.get("state", [""])[0], state):
                self.send_error(400, "Invalid callback")
                return
            result["code"] = q.get("code", [None])[0]
            result["finished"] = True
            self.send_response(200)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.end_headers()
            self.wfile.write(b"YouCash authorization response received. Return to your terminal.")
    with http.server.HTTPServer(("127.0.0.1", 0), Callback) as server:
        server.timeout = 1
        redirect = f"http://127.0.0.1:{server.server_port}/oauth2callback"
        url = AUTH + "?" + urllib.parse.urlencode({"client_id": client["client_id"], "redirect_uri": redirect,
                      "response_type": "code", "scope": " ".join(SCOPES), "state": state,
                      "code_challenge": challenge, "code_challenge_method": "S256",
                      "access_type": "offline", "prompt": "consent"})
        print("Approve YouCash in your local browser. Consent link (open locally if needed):\n" + url, flush=True)
        webbrowser.open(url)
        until = time.monotonic() + 300
        while not result.get("finished") and time.monotonic() < until:
            server.handle_request()
    if not result.get("code"):
        raise PublisherError("Google consent was not completed.")
    response = form_post(TOKEN, {"code": result["code"], "client_id": client["client_id"],
                                "client_secret": client["client_secret"], "redirect_uri": redirect,
                                "code_verifier": verifier, "grant_type": "authorization_code"})
    if not response.get("refresh_token") or not response.get("access_token"):
        raise PublisherError("Google did not grant offline access.")
    config = {"client_id": client["client_id"], "client_secret": client["client_secret"],
              "refresh_token": response["refresh_token"]}
    service = YouTube(config, access_token=response["access_token"])
    channel, title = service.channel()
    old = load_json(config_path, {})
    if old and old["channel_id"] != channel:
        raise PublisherError("Refusing to replace a different channel connection with pending receipts.")
    config["channel_id"] = channel
    config["channel_title"] = title
    atomic_json(config_path, config)
    print(f"Connected YouTube channel: {title} ({channel}). No videos uploaded.")

class Studio:
    def __init__(self, port):
        if not 1 <= port <= 65535:
            raise PublisherError("Invalid local port")
        self.origin = f"http://127.0.0.1:{port}"

    def get(self, path):
        return decode(request("GET", self.origin + path)[2])

    def entries(self):
        result = {}
        for project in self.get("/api/projects"):
            for entry in self.get("/api/projects/" + safe_id(project["id"]) + "/publishing"):
                result[safe_id(entry["id"])] = entry
        return result

    def entry(self, plan):
        for entry in self.get("/api/projects/" + safe_id(plan["project_id"]) + "/publishing"):
            if entry["id"] == plan["id"]:
                return entry
        return None

    def download(self, plan, path):
        # The existing API revalidates approval, asset rights, time and
        # fingerprint before streaming. No direct SQLite/media bypass.
        req = urllib.request.Request(self.origin + "/api/publishing/" + safe_id(plan["id"]) + "/download")
        try:
            with OPENER.open(req, timeout=90) as response, path.open("wb") as f:
                count, digest = 0, hashlib.sha256()
                while True:
                    b = response.read(1024 * 1024)
                    if not b:
                        break
                    count += len(b)
                    if count > MAX_MEDIA:
                        raise PublisherError("Media exceeds the local publisher's 16 GiB limit")
                    f.write(b)
                    digest.update(b)
                if count == 0:
                    raise PublisherError("Empty approved render")
                return count, digest.hexdigest()
        except (OSError, urllib.error.URLError) as e:
            raise PublisherError("Approved render could not be downloaded from local studio") from e

    def mark_public(self, plan, video_id):
        data = json_body({"url": "https://www.youtube.com/watch?v=" + safe_id(video_id)})
        request("POST", self.origin + "/api/publishing/" + safe_id(plan["id"]) + "/published",
                data, {"Content-Type": "application/json"})

def eligible(e):
    return (e and e.get("platform") == "youtube" and e.get("auto_youtube") is True
            and e.get("status") == "scheduled"
            and type(e.get("youtube_made_for_kids")) is bool
            and type(e.get("youtube_synthetic")) is bool)

def metadata(e):
    keys = ("id", "project_id", "job_id", "platform", "title", "description", "scheduled_at",
            "auto_youtube", "youtube_made_for_kids", "youtube_synthetic")
    return {k: e[k] for k in keys}

class Worker:
    def __init__(self, studio, yt, receipt_path, report_path, staging, max_new_uploads=0):
        self.studio, self.yt = studio, yt
        self.path, self.report, self.staging = receipt_path, report_path, staging
        self.receipts = load_json(receipt_path, {})
        self.max_new_uploads = max_new_uploads
        self.staging.mkdir(parents=True, exist_ok=True, mode=0o700)

    def save(self):
        atomic_json(self.path, self.receipts)
        atomic_json(self.report, {k: v["state"] for k, v in self.receipts.items() if v["state"] in STATES}, False)

    def set(self, receipt, state):
        receipt["state"] = state
        self.save()

    def valid_now(self, plan):
        current = self.studio.entry(plan)
        return bool(eligible(current) and metadata(current) == plan)

    def cycle(self):
        self.yt.verify_channel()
        entries = self.studio.entries()
        # Reconcile canceled/blocked jobs before adding uploads.
        for key, rec in list(self.receipts.items()):
            try:
                self.reconcile(entries.get(key), rec)
            except ManualReview:
                self.set(rec, "needs_review")
            except PublisherError as e:
                print(f"{key}: {e}", file=sys.stderr)
        for key, e in sorted(entries.items(), key=lambda pair: pair[1]["scheduled_at"]):
            if not eligible(e) or key in self.receipts:
                continue
            if not time.time() + MIN_LEAD <= e["scheduled_at"] <= time.time() + HORIZON:
                continue
            plan = metadata(e)
            rec = {"plan": plan, "state": "uploading", "channel_id": self.yt.config["channel_id"]}
            self.receipts[key] = rec
            self.save()
            try:
                self.process(rec)
            except ManualReview:
                self.set(rec, "needs_review")
            except PublisherError as err:
                print(f"{key}: {err}", file=sys.stderr)

    def reconcile(self, entry, rec):
        if rec.get("channel_id") != self.yt.config["channel_id"]:
            raise ManualReview("Receipt channel mismatch")
        if rec["state"] in ("published_verified", "canceled_on_youtube", "needs_review"):
            return
        plan = rec["plan"]
        if entry and entry.get("status") == "published":
            # Existing manual publication is not proof that our remote upload
            # is public. Don't upload or change it again automatically.
            self.set(rec, "needs_review")
            return
        if not eligible(entry) or metadata(entry) != plan:
            if rec.get("video_id"):
                remote = self.yt.video(rec["video_id"])
                if remote.get("privacyStatus") != "private":
                    self.set(rec, "needs_review")
                    return
                if remote.get("publishAt"):
                    confirmed = self.yt.set_schedule(rec["video_id"], plan)
                    if confirmed.get("publishAt") or confirmed.get("privacyStatus") != "private":
                        raise ManualReview("Could not verify cancellation")
                self.set(rec, "canceled_on_youtube")
            elif rec.get("session"):
                # Session may have committed but no receipt was obtained.
                # Upload is private by construction; never create a second one.
                self.set(rec, "needs_review")
            else:
                self.set(rec, "canceled_on_youtube")
            return
        self.process(rec)

    def process(self, rec):
        plan = rec["plan"]
        path = self.staging / (safe_id(plan["id"]) + ".mp4")
        stamp = plan["scheduled_at"]
        if not rec.get("video_id"):
            if stamp < time.time() + MIN_LEAD and not rec.get("session"):
                self.set(rec, "missed_time")
                return
            if not self.valid_now(plan):
                return
            # Optional editorial pacing: limit new upload attempts, not
            # resumptions, verification, or existing private schedules.
            if not rec.get("session") and self.max_new_uploads:
                start = time.time() - 86400
                recent = sum(1 for other in self.receipts.values()
                             if other.get("upload_started_at", 0) > start)
                if recent >= self.max_new_uploads:
                    if rec["state"] != "waiting_for_daily_slot":
                        self.set(rec, "waiting_for_daily_slot")
                    return
            size, digest = self.studio.download(plan, path)
            if rec.get("digest") and rec["digest"] != digest:
                raise ManualReview("Approved render fingerprint changed")
            if any(other is not rec and other.get("digest") == digest and
                   (other.get("session") or other.get("video_id")) for other in self.receipts.values()):
                raise ManualReview("Exact media already has a delivery receipt")
            rec.update(size=size, digest=digest)
            self.save()
            if not rec.get("session"):
                if not self.valid_now(plan):
                    return
                rec["upload_started_at"] = int(time.time())
                self.save()  # persist the attempt even if the API rejects it
                rec["session"] = self.yt.start_upload(plan, size)
                # Persist session before sending any media bytes.
                self.save()
            rec["video_id"] = self.yt.upload(rec["session"], path, size)
            rec.pop("session", None)
            self.set(rec, "private")
            path.unlink(missing_ok=True)
        remote = self.yt.video(rec["video_id"])
        if remote.get("privacyStatus") == "public":
            if stamp <= time.time() and rec.get("schedule_attempted") and self.valid_now(plan):
                self.studio.mark_public(plan, rec["video_id"])
                self.set(rec, "published_verified")
            else:
                self.set(rec, "needs_review")
            return
        if remote.get("privacyStatus") != "private" or remote.get("uploadStatus") in ("rejected", "failed", "deleted"):
            raise ManualReview("Unexpected remote privacy or upload status")
        if remote.get("publishAt"):
            if rec.get("schedule_attempted") and parse_time(remote["publishAt"]) == stamp:
                self.set(rec, "scheduled_on_youtube")
                return
            raise ManualReview("Unexpected remote schedule")
        if rec.get("schedule_attempted") and rec.get("state") == "scheduled_on_youtube":
            raise ManualReview("Remote schedule was removed; do not recreate automatically")
        if stamp < time.time() + MIN_LEAD:
            self.set(rec, "missed_time")
            return
        if remote.get("uploadStatus") != "processed":
            self.set(rec, "waiting_for_processing")
            return
        if not self.valid_now(plan):
            return
        rec["schedule_attempted"] = True
        self.save()
        status = self.yt.set_schedule(rec["video_id"], plan, stamp)
        if status.get("privacyStatus") != "private" or parse_time(status.get("publishAt")) != stamp:
            raise ManualReview("YouTube did not confirm the requested schedule")
        self.set(rec, "scheduled_on_youtube")
        print(f"Confirmed on YouTube: {plan['title']} — {iso(stamp)}", flush=True)

def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--port", type=int, default=3000)
    sub = p.add_subparsers(dest="command", required=True)
    c = sub.add_parser("connect", help="One-time Google OAuth approval on this computer")
    c.add_argument("--client-file", type=Path, required=True)
    r = sub.add_parser("run", help="Deliver opted-in approved plans; default is one pass")
    r.add_argument("--watch", action="store_true", help="Keep reconciling and delivering every 60 seconds")
    r.add_argument("--max-new-uploads-per-24h", type=int, choices=range(0, 11), default=0,
                   help="Optional editorial upload-attempt cap (0 preserves existing behavior)")
    sub.add_parser("plan", help="Show pending opted-in local plans without Google requests")
    sub.add_parser("status", help="Show cached connection and sanitized delivery states")
    args = p.parse_args(argv)
    private = ROOT / "secrets" / "youtube"
    conf, receipt = private / "oauth.json", private / "receipts.json"
    report = ROOT / "workspace" / "jobs" / "youtube-status.json"
    try:
        if args.command == "status":
            cfg = load_json(conf, {})
            print(json.dumps({"connected_channel": cfg.get("channel_title"), "channel_id": cfg.get("channel_id"),
                              "delivery": load_json(report, {})}, indent=2))
            return 0
        studio = Studio(args.port)
        if args.command == "plan":
            for e in studio.entries().values():
                if eligible(e):
                    print(f"{e['id']} | {iso(e['scheduled_at'])} | {e['title']}")
            return 0
        with exclusive(private / "publisher.lock"):
            if args.command == "connect":
                connect(args.client_file, conf)
                return 0
            yt = YouTube(load_json(conf), conf)
            worker = Worker(studio, yt, receipt, report, private / "media", args.max_new_uploads_per_24h)
            while True:
                try:
                    worker.cycle()
                except PublisherError as e:
                    print(f"Delivery paused: {e}", file=sys.stderr)
                    if not args.watch:
                        return 1
                if not args.watch:
                    return 0
                time.sleep(60)
    except (PublisherError, OSError, KeyError, ValueError) as e:
        print("Publisher stopped: " + (str(e) if isinstance(e, PublisherError) else "local configuration or file error"), file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 0

if __name__ == "__main__":
    raise SystemExit(main())
