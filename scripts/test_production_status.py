import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
import uuid
from unittest.mock import patch

import production_status as ps


class ProductionStatusTests(unittest.TestCase):
    def test_metrics_and_missing_proc(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "meminfo").write_text("MemTotal: 1000 kB\nMemAvailable: 250 kB\n")
            with patch.object(ps, "cpu_ticks", side_effect=[(100, 70), (200, 90)]):
                host = ps.metrics(root, None, root)
            self.assertEqual(host["cpu_percent"], 80)
            self.assertEqual(host["memory"]["used"], 750 * 1024)
            self.assertGreater(host["workspace_disk"]["total"], 0)
            self.assertIsNone(ps.memory(root / "missing"))

    def test_only_current_run_and_active_first(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            p = root / str(uuid.uuid4())
            (p / "media").mkdir(parents=True)
            (p / "director.json").touch()
            state = {"brief": {"idea": "Story"}, "updated": 3,
                     "job": {"status": "running", "run_id": "current"}}
            ps.write_json(p / "media" / "progress.json", {"run_id": "old", "completed": 10})
            self.assertIsNone(ps.director_rows(root, lambda *a: state)[0]["progress"])
            ps.write_json(p / "media" / "progress.json", {"run_id": "current", "completed": 2})
            self.assertEqual(ps.director_rows(root, lambda *a: state)[0]["progress"]["completed"], 2)

    def test_bounded_activity_and_read_only_missing_database(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for i in range(65):
                ps.record_mcp(root, "director_render", "started")
            rows = ps.read_json(root / "workspace/jobs/mcp-activity.json", [])
            self.assertEqual(len(rows), 60)
            self.assertEqual(set(rows[0]), {"tool", "status", "at"})
            result = ps.studio_rows(root / "workspace")
            self.assertFalse(result["database_available"])
            self.assertFalse((root / "workspace/youcash.db").exists())

    def test_database_rows_and_missing_storage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ws = root / "workspace"
            ws.mkdir()
            with sqlite3.connect(ws / "youcash.db") as db:
                db.executescript("""
                CREATE TABLE projects(id,title);
                CREATE TABLE jobs(id,project_id,status,started_at,finished_at,approval_status);
                CREATE TABLE publish_queue(title,platform,scheduled_at,status);
                INSERT INTO projects VALUES ('p','Original story');
                INSERT INTO jobs VALUES ('j','p','rendering','123',NULL,NULL);
                INSERT INTO publish_queue VALUES ('Original story','youtube',123,'scheduled');
                """)
            def missing():
                raise OSError("unmounted")
            data = ps.snapshot(root, missing, None)
            self.assertFalse(data["director_available"])
            self.assertEqual(data["jobs"][0]["status"], "rendering")
            self.assertEqual(data["publishing"][0]["status"], "scheduled")
            self.assertTrue(data["queue_available"])
