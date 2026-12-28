import unittest

from produce_documentary import allocate_seconds, speech_chunks, timestamp, ProductionError


class DocumentaryTests(unittest.TestCase):
    def test_exact_hour_and_order(self):
        seconds = allocate_seconds([100, 200, 300] * 5, 3600)
        self.assertEqual(sum(seconds), 3600)
        self.assertEqual(len(seconds), 15)
        self.assertGreater(seconds[1], seconds[0])

    def test_no_filler_to_force_runtime(self):
        with self.assertRaises(ProductionError):
            allocate_seconds([30, 40], 3600)

    def test_cues_and_long_clock(self):
        self.assertEqual(speech_chunks("First idea. Second idea?"), ["First idea.", "Second idea?"])
        self.assertEqual(timestamp(3599.9), "00:59:59,900")
        self.assertEqual(timestamp(3600), "01:00:00,000")


class RhythmTests(unittest.TestCase):
    def test_3_20_loop_and_split_continuity(self):
        from documentary_rhythm import rhythm_windows
        window=list(rhythm_windows(0,45))
        self.assertEqual([b.start for b in window],
                         [0,3,6,9,12,15,18,20,23,26,29,32,35,38,40,43])
        self.assertEqual([b.layout for b in window if b.absolute_start in (0,20,40)], [0,1,2])
        self.assertEqual(window[2].focus,"popup")
        self.assertNotIn(21,[b.start for b in window])
        first=list(rhythm_windows(17,5))
        self.assertEqual([(b.absolute_start,b.end-b.start,b.layout) for b in first],
                         [(17,1,0),(18,2,0),(20,2,1)])
        full=list(rhythm_windows(0,3600))
        self.assertEqual(sum(b.end-b.start for b in full),3600)
        self.assertEqual(full[-1].end,3600)
        self.assertEqual(len(full),1260)
        self.assertTrue(all(a.end==b.start for a,b in zip(full,full[1:])))

    def test_popup_is_exact_cue_or_author_takeaway(self):
        from documentary_rhythm import popup_text, rhythm_windows
        scene={"takeaway":"Support is not exemption."}
        cue={"start":6,"end":9,"text":"This is the exact spoken line."}
        win=list(rhythm_windows(0,20))[2]
        self.assertEqual(popup_text(scene,[cue],20,20,win),cue["text"])
        self.assertEqual(popup_text(scene,[],20,20,win),scene["takeaway"])
        with self.assertRaises(ValueError):
            list(rhythm_windows(0,20,0,20))

    def test_real_41_second_landscape_changes_and_source_clock(self):
        import tempfile, wave, pathlib, subprocess, json, shutil
        from produce_documentary import scene_video
        if not shutil.which("ffmpeg") or not shutil.which("ffprobe"):
            self.skipTest("FFmpeg required")
        # Synthetic silent PCM only; this exercises the real production filter
        # and codec path without requiring any voice model or network.
        with tempfile.TemporaryDirectory() as tmp:
            root=pathlib.Path(tmp)
            wav=root/"speech.wav"
            with wave.open(str(wav),"wb") as out:
                out.setnchannels(1); out.setsampwidth(2);out.setframerate(16000)
                out.writeframes(b"\0\0"*(16000*41))
            scene={"heading":"A surname opens a door","chapter":"Test","takeaway":"Support is different from exemption."}
            path=scene_video(scene,0,1,wav,41,41,root/"scene",1,["test"],
                             visual_mode="rhythm",offset=0,cues=[{"start":0,"end":41,"text":"Original caption cue."}])
            probe=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_streams","-show_format",
                                                       "-of","json",str(path)]))
            v=next(s for s in probe["streams"] if s["codec_type"]=="video")
            self.assertEqual((v["width"],v["height"]),(1280,720))
            self.assertEqual(int(v["nb_frames"]),41)
            self.assertAlmostEqual(float(probe["format"]["duration"]),41,delta=.12)
            decoded=subprocess.check_output(["ffmpeg","-v","error","-i",str(path),"-map","0:v:0",
                "-vf","scale=160:90,format=rgb24","-f","rawvideo","-"])
            frame_size=160*90*3
            def difference(a,b):
                x=decoded[a*frame_size:(a+1)*frame_size]
                y=decoded[b*frame_size:(b+1)*frame_size]
                return sum(abs(v-w)>10 for v,w in zip(x,y))/frame_size
            # Pixel evidence at a focus change, popup and two layout boundaries.
            self.assertGreater(difference(2,3),.02)
            self.assertGreater(difference(5,6),.02)
            self.assertGreater(difference(19,20),.04)
            self.assertGreater(difference(39,40),.04)
            self.assertLess(difference(0,1),.02)

    def test_motion_changes_inside_a_beat_without_retiming(self):
        import tempfile, wave, pathlib, subprocess, json, shutil
        from produce_documentary import scene_video
        if not shutil.which("ffmpeg") or not shutil.which("ffprobe"):
            self.skipTest("FFmpeg required")
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            wav = root/"voice.wav"
            with wave.open(str(wav), "wb") as out:
                out.setnchannels(1); out.setsampwidth(2); out.setframerate(16000)
                out.writeframes(b"\0\0"*(16000*4))
            scene = {"heading":"Make the next step easier","chapter":"Test","takeaway":"Practice improves with repetition."}
            path = scene_video(scene, 0, 1, wav, 4, 4, root/"scene", 24, ["motion-test"],
                               visual_mode="motion", offset=0)
            probe = json.loads(subprocess.check_output(["ffprobe","-v","error","-show_streams","-show_format","-of","json",str(path)]))
            v = next(s for s in probe["streams"] if s["codec_type"]=="video")
            self.assertEqual((v["width"],v["height"],int(v["nb_frames"])), (1280,720,96))
            self.assertAlmostEqual(float(probe["format"]["duration"]),4,delta=.12)
            decoded = subprocess.check_output(["ffmpeg","-v","error","-i",str(path),"-map","0:v:0","-vf","scale=160:90,format=rgb24","-f","rawvideo","-"])
            size=160*90*3
            self.assertNotEqual(decoded[:size],decoded[48*size:49*size])
