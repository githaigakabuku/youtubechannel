import json
import subprocess
import sys
import threading
import time
import unittest
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from youcash_mcp import Studio, ToolError, response, TOOLS

ID = str(uuid.uuid4())
VERSION = str(uuid.uuid4())


class Handler(BaseHTTPRequestHandler):
    calls = []

    def log_message(self, *args):
        pass

    def do_GET(self):
        self.handle_call(None)

    def do_POST(self):
        self.handle_call(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))

    def handle_call(self, body):
        self.calls.append((self.path, body))
        if self.path.endswith("/publishing") and body:
            self.send_response(409)
            payload = b'{"error":"Approve exact export first"}'
            mime = "application/json"
        elif "/thumb/" in self.path:
            self.send_response(200)
            payload, mime = b"jpeg-test", "image/jpeg"
        elif self.path.endswith("/redirect"):
            self.send_response(302)
            self.send_header("Location", "http://example.invalid/secret")
            payload, mime = b"", "text/plain"
        else:
            self.send_response(200)
            payload, mime = b'{"id":"' + ID.encode() + b'","status":"ok"}', "application/json"
        self.send_header("Content-Type", mime)
        self.end_headers()
        self.wfile.write(payload)


class MCPTests(unittest.TestCase):
    def setUp(self):
        Handler.calls = []
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.studio = Studio(self.server.server_port)

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()

    def test_brief_defaults_and_plan(self):
        self.studio.call("director_create", {"brief": {"idea": "Original idea", "target_seconds": 208}})
        path, body = Handler.calls[-1]
        self.assertEqual(path, "/api/director")
        self.assertEqual((body["voice"], body["beat"], body["loop"], body["visual_mode"]),
                         ("piper", 3, 20, "motion"))
        self.studio.call("director_save_plan", {"id": ID, "plan": {"target_seconds": 208}})
        self.assertEqual(Handler.calls[-1], (f"/api/director/{ID}/save_plan", {"plan": {"target_seconds": 208}}))

    def test_read_and_render_routes(self):
        self.studio.call("production_status", {})
        self.assertEqual(Handler.calls[-1], ("/api/production", None))
        for name, path in [
            ("director_get", f"/api/director/{ID}"),
            ("studio_project", f"/api/projects/{ID}"),
            ("studio_assets", f"/api/projects/{ID}/assets"),
            ("studio_jobs", f"/api/projects/{ID}/jobs"),
            ("studio_job", f"/api/jobs/{ID}"),
            ("release_queue", f"/api/projects/{ID}/publishing"),
        ]:
            self.studio.call(name, {"id": ID})
            self.assertEqual(Handler.calls[-1], (path, None))
        self.studio.call("director_preview", {"id": ID})
        self.assertEqual(Handler.calls[-1], (f"/api/director/{ID}/preview", {}))
        self.studio.call("director_render", {"id": ID})
        self.assertEqual(Handler.calls[-1], (f"/api/director/{ID}/render", {}))
        self.studio.call("studio_render", {"id": ID})
        self.assertEqual(Handler.calls[-1], (f"/api/projects/{ID}/render", {}))

    def test_validation_and_no_approval_bypass(self):
        for name, args in [
            ("director_get", {"id": "../secrets"}),
            ("director_get", {"id": ID, "url": "http://evil"}),
            ("director_select_thumbnail", {"id": ID, "version": VERSION, "slot": True}),
            ("director_register", {"id": ID, "user_reviewed": False}),
            ("approve_rights", {"id": ID}),
            ("director_approve_plan", {"id": ID}),
        ]:
            with self.assertRaises(ToolError):
                self.studio.call(name, args)
        self.assertEqual(Handler.calls, [])

    def test_schedule_guard_and_studio_approval_error(self):
        args = {"id": ID, "title": "Original video", "description": "sources",
                "scheduled_at": int(time.time()) + 3600, "made_for_kids": False,
                "synthetic": False, "user_authorized": False}
        with self.assertRaises(ToolError):
            self.studio.call("schedule_youtube", args)
        self.assertEqual(Handler.calls, [])
        args["user_authorized"] = True
        with self.assertRaisesRegex(ToolError, "Approve exact export first"):
            self.studio.call("schedule_youtube", args)
        path, body = Handler.calls[-1]
        self.assertEqual(path, f"/api/projects/{ID}/publishing")
        self.assertTrue(body["auto_youtube"])
        self.assertFalse(body["youtube_made_for_kids"])
        self.assertNotIn("user_authorized", body)

    def test_thumbnail_and_no_redirect(self):
        image = self.studio.call("director_thumbnail", {"id": ID, "version": VERSION, "slot": 2})
        self.assertEqual(image[0]["mimeType"], "image/jpeg")
        self.assertEqual(Handler.calls[-1][0], f"/api/director/{ID}/thumb/{VERSION}/2")
        with self.assertRaisesRegex(ToolError, "302"):
            self.studio.request("/redirect")

    def test_stdio_handshake_and_errors(self):
        script = Path(__file__).with_name("youcash_mcp.py")
        messages = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
            {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "director_get", "arguments": {"id": ID}}},
            {"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "shell"}},
        ]
        run = subprocess.run([sys.executable, str(script), "--port", str(self.server.server_port)],
                             input="\n".join(map(json.dumps, messages)) + "\n", text=True,
                             capture_output=True, check=True, timeout=15)
        one, two, three, four = map(json.loads, run.stdout.splitlines())
        self.assertEqual(one["result"]["protocolVersion"], "2025-11-25")
        self.assertEqual(len(two["result"]["tools"]), len(TOOLS))
        self.assertEqual(json.loads(three["result"]["content"][0]["text"])["id"], ID)
        self.assertTrue(four["result"]["isError"])
        self.assertFalse(run.stderr)
        self.assertIsNone(response(self.studio, messages[1]))


if __name__ == "__main__":
    unittest.main()
