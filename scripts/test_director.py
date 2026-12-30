"""Tests use isolated storage and actual FFmpeg for one real director review."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import director

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "director.py"
IDEA = {"idea": "Explain why a famous surname does not teach someone a skill.",
        "direction": "Calm and factual", "notes": "Illustrative fictional example.",
        "target_seconds": 35, "beat": 3, "loop": 20, "fps": 1, "workers": 1}
NARRATION = ("Imagine two young adults whose parents know someone running a workshop. "
             "Both receive an invitation to visit. One person listens to the instructor, asks "
             "questions and practices a difficult task. The other person receives the same "
             "invitation, but misses the opportunity to practice. These are invented examples, "
             "not claims about anybody's actual family. An opportunity can create a beginning. "
             "Practice and patient instruction are what allow someone to develop competence. "
             "The question is whether the family uses its resources to help the child learn.")
PLAN = {"title": "The workshop", "hook": "An invitation is not an achievement.",
        "target_seconds": 35, "sources": [],
        "scenes": [{"chapter": "Beginning", "heading": "Two invitations",
                    "takeaway": "Opportunity is not competence.", "narration": NARRATION}]}


class DirectorTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.env = {**os.environ, "YOUCASH_DIRECTOR_DIR": str(self.root)}
    def tearDown(self):
        self.tmp.cleanup()
    def call(self, action, data=None, ident=None, ok=True):
        cmd = [sys.executable, str(SCRIPT), action]
        if ident:
            cmd += ["--id", ident]
        out = subprocess.run(cmd, input=json.dumps(data or {}), capture_output=True, text=True, env=self.env, timeout=15)
        result = json.loads(out.stdout)
        self.assertEqual(out.returncode == 0, ok, (out.stderr, result))
        return result
    def wait(self, ident):
        for _ in range(240):
            state = self.call("get", ident=ident)
            if state["job"].get("status") != "running":
                return state
            time.sleep(.25)
        self.fail("Director worker did not finish")
    def test_brief_and_plan_gates(self):
        d = self.call("create", IDEA)
        ident = d["id"]
        self.assertFalse(d["plan_approved"])
        self.assertFalse(self.call("list")["projects"][0]["render_ready"])
        self.call("get", ident="../bad", ok=False)
        self.call("render", ident=ident, ok=False)
        self.call("save_plan", {"plan": dict(PLAN, target_seconds=36)}, ident, ok=False)
        self.call("save_plan", {"plan": PLAN}, ident)
        self.call("render", ident=ident, ok=False)
        self.call("approve_plan", {"approved": True}, ident)
        updated = self.call("save", dict(IDEA, target_seconds=42), ident)
        self.assertFalse(updated["plan_approved"])
        self.assertEqual(updated["plan"]["target_seconds"], 42)
        self.call("register", {"reviewed": True}, ident, ok=False)
    def test_voice_and_motion_switch(self):
        self.assertEqual(director.brief(IDEA)["voice"], "flite")
        self.assertEqual(director.brief(IDEA)["visual_mode"], "rhythm")
        d = director.dispatch(self.root, "create", None, dict(IDEA, voice="piper", visual_mode="motion"))
        path = self.root / d["id"]
        state = director.load(path / "director.json")
        self.assertEqual(state["brief"]["voice"], "piper")
        self.assertEqual(state["brief"]["visual_mode"], "motion")
        with patch.object(director, "piper_model", return_value=None), patch.object(director.subprocess, "run") as run:
            with self.assertRaisesRegex(director.ProductionError, "No Flite fallback"):
                director.render(path, state, True)
            run.assert_not_called()
        with patch.object(director, "piper_model", return_value=Path("/private/model.onnx")), patch.object(director.subprocess, "run") as run:
            director.render(path, state, True)
            cmd = run.call_args.args[0]
            self.assertEqual(cmd[cmd.index("--voice")+1], "piper")
            self.assertEqual(cmd[cmd.index("--piper-model")+1], "/private/model.onnx")
            self.assertEqual(cmd[cmd.index("--visual-mode")+1], "motion")
        self.call("create", dict(IDEA, voice="unknown"), ok=False)
        self.call("create", dict(IDEA, visual_mode="unknown"), ok=False)

    def test_local_model_draft_with_mock(self):
        d = director.dispatch(self.root, "create", None, IDEA)
        p = self.root / d["id"]
        state = director.load(p / "director.json")
        with patch.dict(os.environ, {"YOUCASH_OLLAMA_MODEL":"test:local"}), patch.object(
            director, "ollama", side_effect=[{"title":"The workshop","hook":PLAN["hook"],"chapters":["Beginning"]},
                                             {"scenes":PLAN["scenes"]}]) as model:
            director.generate(p, state)
            self.assertEqual(model.call_count, 2)
        self.assertEqual(director.load(p / "plan.json")["title"], PLAN["title"])
        self.assertFalse(state["plan_approved"])
    def test_research_mock_keeps_unverified_results(self):
        d = director.dispatch(self.root, "create", None, IDEA)
        p = self.root / d["id"]
        state = director.load(p / "director.json")
        result = subprocess.CompletedProcess([], 0, json.dumps({"ok":True,"items":[
            {"title":"Book", "url":"https://example.com/book", "text":"description"},
            {"title":"Bad","url":"file:///etc/passwd","text":"no"}]}), "")
        with patch.object(director.shutil, "which", return_value="/mock/agent-reach"), patch.object(
            director.subprocess, "run", return_value=result) as run:
            director.research(p, state, "parenting research")
            self.assertEqual(run.call_args.args[0], ["/mock/agent-reach","web","search","parenting research","--limit","5"])
        rows = director.load(p / "research.json")
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["status"], "unverified search result")
    @unittest.skipUnless(director.shutil.which("ffmpeg") and director.shutil.which("ffprobe"), "FFmpeg needed")
    def test_real_preview_then_master(self):
        d = self.call("create", IDEA)
        ident = d["id"]
        self.call("save_plan", {"plan": PLAN}, ident)
        self.call("preview", ident=ident)
        p = self.wait(ident)
        self.assertEqual(p["job"]["status"], "completed", p.get("log"))
        self.assertTrue(p["preview_ready"])
        manifest = director.load(self.root / ident / "media" / "manifest.json")
        target = round(manifest["natural_speech_seconds"])
        self.assertGreaterEqual(target, 20)
        self.call("save", dict(IDEA,target_seconds=target), ident)
        self.call("approve_plan", {"approved": True}, ident)
        self.call("render", ident=ident)
        p = self.wait(ident)
        self.assertEqual(p["job"]["status"], "completed", p.get("log"))
        self.assertTrue(p["render_ready"])
        progress = director.load(self.root / ident / "media" / "progress.json")
        self.assertEqual(progress["run_id"], p["job"]["run_id"])
        self.assertEqual(progress["stage"], "ready")
        self.assertEqual(progress["completed"], progress["total"])
        self.assertEqual(progress["rendered_seconds"], target)
        self.assertEqual(len(p["thumbnail_set"]["items"]), 3)
        version = p["thumbnail_set"]["version"]
        files = sorted((self.root / ident / "thumbnails" / version).glob("thumbnail-*.jpg"))
        self.assertEqual(len(files), 3)
        self.assertEqual(len({director.file_sha(f) for f in files}), 3)
        for f in files:
            self.assertLessEqual(f.stat().st_size, 2 * 1024 * 1024)
            dim = subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0",
                    "-show_entries","stream=width,height","-of","csv=p=0",str(f)],text=True).strip()
            self.assertEqual(dim,"3840,2160")
        self.call("select_thumbnail", {"slot":2,"version":"wrong"}, ident, ok=False)
        selected = self.call("select_thumbnail", {"slot":2,"version":version}, ident)
        self.assertEqual(selected["thumbnail_set"]["selected"], 2)
        self.assertTrue(Path(selected["selected_thumbnail_path"]).is_file())

        self.assertFalse(p["project_id"])
        media = self.root / ident / "media"
        self.assertTrue((media/"documentary.srt").stat().st_size > 0)
        self.assertTrue((media/"documentary.mp4").stat().st_size > 0)
        self.assertFalse(list(media.glob("*.zip")))  # local disk, not transfer
        self.call("register", {"reviewed": False}, ident, ok=False)
        self.call("save", dict(IDEA,target_seconds=target, direction="revised"), ident)
        p = self.call("get", ident=ident)
        self.assertFalse(p["render_ready"])
        self.assertFalse(p["plan_approved"])
        self.assertIsNone(p["thumbnail_set"])

if __name__ == "__main__":
    unittest.main()
