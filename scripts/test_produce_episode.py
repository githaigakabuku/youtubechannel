import contextlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import tempfile
import threading
import unittest
import uuid

from produce_episode import (
    ProductionError, main, make_timeline, prepare_captions, read_plan, read_srt,
)


class CaptionTests(unittest.TestCase):
    def test_source_captions_trim_and_rebase(self):
        cues = [
            {"start": 15, "end": 17, "text": "Within"},
            {"start": 0, "end": 1, "text": "Before"},
            {"start": 7, "end": 11, "text": "Entering"},
            {"start": 29, "end": 34, "text": "Leaving"},
            {"start": 30, "end": 40, "text": "After"},
        ]
        self.assertEqual(prepare_captions(cues, 10, 30, "source"), [
            {"start": 0, "end": 1, "text": "Entering"},
            {"start": 5, "end": 7, "text": "Within"},
            {"start": 19, "end": 20, "text": "Leaving"},
        ])

    def test_output_captions_do_not_rebase(self):
        cues = [{"start": 0, "end": 4, "text": "At output zero"}]
        self.assertEqual(prepare_captions(cues, 60, 80, "output"), cues)

    def test_adjoining_valid_overlapping_invalid(self):
        cues = [
            {"start": 1, "end": 2, "text": "First"},
            {"start": 2, "end": 3, "text": "Next"},
        ]
        self.assertEqual(prepare_captions(cues, 20, 40, "output"), cues)
        cues[1]["start"] = 1.99
        with self.assertRaisesRegex(ProductionError, "overlap"):
            prepare_captions(cues, 20, 40, "output")

    def test_output_bounds(self):
        with self.assertRaisesRegex(ProductionError, "exceeds"):
            prepare_captions([{"start": 19, "end": 21, "text": "Too late"}], 8, 28, "output")

    def test_invalid_ranges(self):
        for start, end in [(0, 0), (-1, 2), (2, 1), (float("nan"), 5)]:
            with self.subTest(start=start, end=end):
                with self.assertRaises(ProductionError):
                    prepare_captions([{"start": start, "end": end, "text": "Bad"}], 10, 30, "source")

    def test_srt_and_plan_relative_path(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "caps.srt").write_bytes(
                b"\xef\xbb\xbf1\r\n00:00:10,000 --> 00:00:13,500\r\nHello world\r\nnext line\r\n\r\n2\r\n00:00:29,500 --> 00:00:34,000\r\nGoodbye\r\n"
            )
            self.assertEqual(read_srt(folder / "caps.srt")[0]["start"], 10)
            plan = {"clips": [{
                "title": "Test short", "hook": "Hook", "source_in": 11, "source_out": 31,
                "caption_timebase": "source", "srt": "caps.srt",
            }]}
            path = folder / "plan.json"
            path.write_text(json.dumps(plan), encoding="utf-8")
            clip = read_plan(path)[0]
            self.assertEqual(clip["captions"], [
                {"start": 0, "end": 2.5, "text": "Hello world next line"},
                {"start": 18.5, "end": 20, "text": "Goodbye"},
            ])
            timeline = make_timeline("p", "a", clip)
            self.assertEqual(timeline["segments"], [{
                "asset_id": "a", "source_in": 11, "source_out": 31,
                "timeline_start": 0, "timeline_end": 20,
            }])

    def test_example_plan_is_valid(self):
        clips = read_plan(Path(__file__).with_name("example-episode-plan.json"))
        self.assertEqual(len(clips), 2)
        self.assertEqual(clips[0]["captions"][0]["start"], 0)
        self.assertNotEqual(clips[0]["source_in"], clips[1]["source_in"])


class LocalApiProtocolTests(unittest.TestCase):
    def test_new_projects_and_unapproved_mp4_exports(self):
        projects = {}
        jobs = {}
        observed_requests = []
        fake_mp4 = b"\x00\x00\x00\x18ftypisom" + b"mock-preview-bytes"

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def send_data(self, value, content_type="application/json"):
                content = json.dumps(value).encode() if content_type == "application/json" else value
                self.send_response(200)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(content)))
                self.end_headers()
                self.wfile.write(content)

            def do_GET(self):
                observed_requests.append(("GET", self.path))
                if self.path == "/health":
                    self.send_data({"status": "ok", "service": "youcash"})
                elif self.path.startswith("/api/jobs/"):
                    self.send_data(jobs[self.path.split("/")[-1]])
                elif self.path.endswith("/preview"):
                    self.send_data(fake_mp4, "video/mp4")
                else:
                    self.send_data(projects[self.path.split("/")[-1]])

            def do_POST(self):
                observed_requests.append(("POST", self.path))
                payload = self.rfile.read(int(self.headers.get("Content-Length", "0")))
                if self.path == "/api/projects":
                    project_id = str(uuid.uuid4())
                    projects[project_id] = {"id": project_id, "approval_status": None, **json.loads(payload)}
                    self.send_data(projects[project_id])
                else:
                    project_id = self.path.split("/")[3]
                    if "/assets/upload?" in self.path:
                        if payload != fake_mp4:
                            self.send_error(400, "Wrong source bytes")
                            return
                        self.send_data({"id": str(uuid.uuid4()), "project_id": project_id,
                                        "duration": 80, "width": 1920, "height": 1080})
                    elif self.path.endswith("/render"):
                        job_id = str(uuid.uuid4())
                        output_path = job_id + ".mp4"
                        projects[project_id].update(status="rendered", render_path=output_path)
                        jobs[job_id] = {"id": job_id, "project_id": project_id,
                                        "status": "completed", "output_path": output_path}
                        self.send_data(jobs[job_id])
                    else:
                        self.send_error(404)

            def do_PUT(self):
                observed_requests.append(("PUT", self.path))
                data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                if self.path.endswith("/rights"):
                    self.send_data({"id": self.path.split("/")[-2], **data})
                elif self.path.endswith("/timeline"):
                    projects[self.path.split("/")[-2]]["timeline"] = data
                    self.send_data(data)
                else:
                    self.send_error(404)

        with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                with tempfile.TemporaryDirectory() as directory:
                    directory = Path(directory)
                    source = directory / "source.mp4"
                    source.write_bytes(fake_mp4)
                    output = directory / "out"
                    args = [
                        "--source", str(source),
                        "--plan", str(Path(__file__).with_name("example-episode-plan.json")),
                        "--output-dir", str(output), "--port", str(server.server_port),
                        "--confirm-owned", "--rights-evidence", "Synthetic protocol fixture",
                    ]
                    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                        self.assertEqual(main(args), 0)
                        self.assertEqual(main(args), 0)
                    self.assertEqual(len(projects), 4)
                    self.assertEqual(len(list(output.glob("*.mp4"))), 4)
                    manifests = list(output.glob("manifest-*.json"))
                    self.assertEqual(len(manifests), 2)
                    for manifest_path in manifests:
                        manifest = json.loads(manifest_path.read_text())
                        self.assertTrue(manifest["review_required"])
                        self.assertFalse(manifest["published"])
                        self.assertEqual([r["source_in"] for r in manifest["clips"]], [8, 38])
                        for record in manifest["clips"]:
                            self.assertEqual(record["status"], "rendered_review_required")
                            self.assertEqual(Path(record["file"]).read_bytes(), fake_mp4)
                    self.assertTrue(all(p["approval_status"] is None for p in projects.values()))
                    self.assertFalse(any("approval" in path or "publish" in path
                                         for _, path in observed_requests))
                    # Missing explicit authorization must not touch the server.
                    request_count = len(observed_requests)
                    with contextlib.redirect_stderr(io.StringIO()):
                        self.assertEqual(main(args[:-3]), 1)
                    self.assertEqual(len(observed_requests), request_count)
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
