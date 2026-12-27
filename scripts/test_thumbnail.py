import base64
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from thumbnail import import_art, render_set, concepts, select
from produce_episode import ProductionError

PLAN = {"title":"Why opportunities change lives", "hook":"What makes an opportunity count?",
        "scenes":[{"heading":"A new beginning"}]}

class ThumbTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "FFmpeg required")
    def test_import_and_render_three(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            art = path/"source.jpg"
            subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","testsrc2=s=640x360:r=1",
                            "-frames:v","1","-threads","1",str(art)],check=True)
            encoded = base64.b64encode(art.read_bytes()).decode()
            with self.assertRaises(ProductionError):
                import_art(path,{"jpeg":encoded})
            import_art(path,{"jpeg":encoded,"authorized":True})
            result = render_set(path, PLAN, ["First","Second","Third"])
            self.assertTrue(result["artwork"])
            for i in range(1,4):
                file = path/"thumbnails"/result["version"]/f"thumbnail-{i}.jpg"
                self.assertGreater(file.stat().st_size, 1000)
            state = {"thumbnail_set":result}
            select(path,state,1,result["version"])
            self.assertEqual(result["selected"],1)
    def test_concept_validation(self):
        self.assertEqual(len(concepts(PLAN)),3)
        self.assertEqual(concepts(PLAN,["", "Original question", ""])[1],"Original question")
        for invalid in (["a"], ["a","b","x"*121], "bad"):
            with self.assertRaises(ProductionError):
                concepts(PLAN,invalid)

if __name__ == "__main__":
    unittest.main()
