"""Read-only host and production telemetry; never reads credentials or raw logs."""
import fcntl
import json
import os
from pathlib import Path
import shutil
import sqlite3
import time
import uuid


def read_json(path, default):
    try:
        with path.open("rb") as handle:
            raw = handle.read(1024 * 1024 + 1)
        if len(raw) <= 1024 * 1024:
            return json.loads(raw)
    except (OSError, ValueError):
        pass
    return default


def write_json(path, data):
    temporary = path.with_name("." + path.name + "." + uuid.uuid4().hex)
    try:
        temporary.write_text(json.dumps(data), encoding="utf-8")
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def cpu_ticks(proc):
    try:
        values = [int(x) for x in (proc / "stat").read_text().splitlines()[0].split()[1:9]]
        return sum(values), sum(values[3:5])
    except (OSError, ValueError, IndexError):
        return None


def memory(proc):
    try:
        values = {line.split(":")[0]: int(line.split()[1]) * 1024
                  for line in (proc / "meminfo").read_text().splitlines()}
        total, available = values["MemTotal"], values["MemAvailable"]
        return {"total": total, "used": max(0, total - available), "available": available}
    except (OSError, ValueError, KeyError, IndexError):
        return None


def disk(path):
    try:
        total, used, free = shutil.disk_usage(path)
        return {"total": total, "used": used, "available": free}
    except OSError:
        return None


def metrics(workspace, director_path, proc=Path("/proc")):
    before = cpu_ticks(proc)
    time.sleep(.1)
    after = cpu_ticks(proc)
    cpu = None
    if before and after and after[0] > before[0]:
        cpu = round(max(0, min(100, 100 * (1 - (after[1]-before[1])/(after[0]-before[0])))), 1)
    return {"cpu_percent": cpu, "logical_cpus": os.cpu_count(), "memory": memory(proc),
            "workspace_disk": disk(workspace), "director_disk": disk(director_path) if director_path else None}


def record_mcp(root, name, status):
    """Best-effort bounded audit; only known tool names, no arguments or responses."""
    try:
        jobs = root / "workspace" / "jobs"
        jobs.mkdir(parents=True, exist_ok=True)
        with (jobs / ".mcp-activity.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            path = jobs / "mcp-activity.json"
            events = read_json(path, [])
            if not isinstance(events, list):
                events = []
            events.append({"tool": name, "status": status, "at": int(time.time())})
            write_json(path, events[-60:])
    except OSError:
        pass


def studio_rows(workspace):
    result = {"jobs": [], "publishing": [], "database_available": False, "queue_available": False}
    try:
        with sqlite3.connect((workspace / "youcash.db").resolve().as_uri() + "?mode=ro",
                             uri=True, timeout=.5) as db:
            db.row_factory = sqlite3.Row
            result["jobs"] = [dict(row) for row in db.execute(
                """SELECT j.id,p.title,j.status,j.started_at,j.finished_at,j.approval_status
                FROM jobs j JOIN projects p ON p.id=j.project_id
                ORDER BY CASE WHEN j.status IN ('queued','validating','rendering') THEN 0 ELSE 1 END,
                j.started_at DESC LIMIT 20""")]
            result["database_available"] = True
            result["publishing"] = [dict(row) for row in db.execute(
                """SELECT title,platform,scheduled_at,status FROM publish_queue
                ORDER BY CASE WHEN status='scheduled' THEN 0 ELSE 1 END,
                scheduled_at DESC LIMIT 20""")]
            result["queue_available"] = True
    except sqlite3.Error:
        pass
    return result


def director_rows(root, current):
    rows = []
    for path in root.iterdir():
        if not path.is_dir() or path.is_symlink():
            continue
        try:
            if str(uuid.UUID(path.name)) != path.name or not (path / "director.json").is_file():
                continue
            state = current(path, False)
            job = state.get("job") or {}
            brief = state.get("brief") or {}
            progress = read_json(path / "media" / "progress.json", None)
            # Only accept telemetry from this exact worker, never a previous render.
            if (not isinstance(progress, dict) or not job.get("run_id")
                    or progress.get("run_id") != job["run_id"]):
                progress = None
            rows.append({"id": path.name, "title": brief.get("idea", "Untitled")[:160],
                         "updated": state.get("updated"), "action": job.get("action"),
                         "status": job.get("status", "draft"), "started_at": job.get("started_at"),
                         "master_bytes": state.get("master_bytes", 0), "progress": progress})
        except (OSError, ValueError, KeyError, TypeError):
            continue
    return sorted(rows, key=lambda r: (r["status"] == "running", r["updated"] or 0),
                  reverse=True)[:20]


def snapshot(root, storage, current):
    workspace = root / "workspace"
    director_path = None
    directors = []
    director_available = False
    try:
        director_path = storage()
        directors = director_rows(director_path, current)
        director_available = True
    except (OSError, ValueError, RuntimeError):
        pass
    events = read_json(workspace / "jobs" / "mcp-activity.json", [])
    return {"sampled_at": int(time.time()), "host": metrics(workspace, director_path),
            "director_available": director_available, "director": directors,
            "mcp_activity": list(reversed(events))[:20] if isinstance(events, list) else [],
            **studio_rows(workspace)}
