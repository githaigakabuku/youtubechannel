import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from produce_documentary import read_plan
from produce_episode import ProductionError
from stick_story import frame, validate_storyboard
from documentary_rhythm import rhythm_windows

class StickStoryTests(unittest.TestCase):
    def test_plan(self):
        plan=read_plan(Path(__file__).with_name("example-stick-story.json"))
        for scene in plan["scenes"]:
            validate_storyboard(scene, required=True)
        with self.assertRaises(ProductionError):
            validate_storyboard({}, required=True)
        with self.assertRaises(ProductionError):
            validate_storyboard({"storyboard":[{"setting":"../../secret","action":"phone"}]}, required=True)

    def test_frames_and_cadence(self):
        try:
            import PIL
        except ImportError:
            self.skipTest("Optional Pillow not installed")
        first=frame("home","phone",0,0,"heading")
        next_frame=frame("home","confront",.25,1,"takeaway")
        self.assertEqual(first.size,(960,540))
        self.assertNotEqual(first.tobytes(),next_frame.tobytes())
        windows=list(rhythm_windows(0,23,3,20))
        self.assertEqual([w.start for w in windows],[0,3,6,9,12,15,18,20])

if __name__=="__main__":
    unittest.main()
