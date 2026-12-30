import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from produce_documentary import read_plan
from produce_episode import ProductionError
from stick_story import frame, validate_storyboard, pick_shot
from documentary_rhythm import rhythm_windows
from story_caption_preview import ass_text

class StickStoryTests(unittest.TestCase):
    def test_plan(self):
        plan=read_plan(Path(__file__).with_name("example-stick-story.json"))
        for scene in plan["scenes"]:
            validate_storyboard(scene, required=True)
        with self.assertRaises(ProductionError):
            validate_storyboard({}, required=True)
        with self.assertRaises(ProductionError):
            validate_storyboard({"storyboard":[{"setting":"../../secret","action":"phone"}]}, required=True)

    def test_measured_cues_and_character_identity(self):
        shots=[{"setting":"home","action":"talk","cue":1},{"setting":"home","action":"phone","cue":2}]
        validate_storyboard({"storyboard":shots}, required=True)
        windows=list(rhythm_windows(0,9,3,20))
        cues=[{"start":0},{"start":4}]
        self.assertEqual(pick_shot(shots,cues,9,9,windows[0])["action"],"talk")
        self.assertEqual(pick_shot(shots,cues,9,9,windows[1])["action"],"phone")
        with self.assertRaises(ProductionError):
            validate_storyboard({"storyboard":[shots[0],{"setting":"home","action":"phone"}]},required=True)
        with self.assertRaises(ProductionError):
            pick_shot(shots,cues[:1],9,9,windows[0])
        try:
            import PIL
        except ImportError:
            return
        self.assertNotEqual(frame("park","talk",0,0,"heading","friend").tobytes(),
                            frame("park","talk",0,0,"heading","partner").tobytes())

    def test_caption_review_groups(self):
        rendered=ass_text([{"start":0,"end":3,"text":"One two three four five six seven"}],fiction=True)
        self.assertEqual(rendered.count("Dialogue: 0"),2)
        self.assertIn("0:00:03.00,Main",rendered)
        self.assertIn("ORIGINAL FICTIONAL STORY",rendered)

    def test_cinematic_plan_and_visuals(self):
        from produce_documentary import speech_chunks
        plan=read_plan(Path(__file__).with_name("example-stick-story-five-minute.json"))
        self.assertEqual(plan["target_seconds"],300)
        for scene in plan["scenes"]:
            validate_storyboard(scene,required=True)
            self.assertLessEqual(scene["storyboard"][-1]["cue"],len(speech_chunks(scene["narration"])))
        with self.assertRaises(ProductionError):
            validate_storyboard({"storyboard":[{"setting":"home","action":"phone","camera":"arbitrary"}]},required=True)
        try:
            import PIL
        except ImportError:
            self.skipTest("Optional Pillow not installed")
        samples=[
            frame("home","phone",.2,0,"heading",mood="cold",camera="detail"),
            frame("bedroom","cry",.2,0,"heading",mood="night",camera="close"),
            frame("park","sit",.4,0,"heading","support","rain","medium"),
            frame("park","hold_hands",.4,0,"heading","friend","golden","two_shot"),
            frame("cafe","draw",.4,0,"heading","friend","warm","detail"),
            frame("bedroom","pack",.4,0,"heading","partner","cold","medium"),
        ]
        self.assertTrue(all(i.size==(960,540) for i in samples))
        self.assertEqual(len(set(i.tobytes() for i in samples)),len(samples))
        a=frame("park","walk",.4,0,"heading",camera="pan",progress=0)
        b=frame("park","walk",.4,0,"heading",camera="pan",progress=1)
        self.assertNotEqual(a.tobytes(),b.tobytes())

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
