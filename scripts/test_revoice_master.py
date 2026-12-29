import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import wave
from revoice_master import validate_cues, revoice, RATE, stream_hash, ProductionError


class RevoiceTests(unittest.TestCase):
    def test_reject_overlaps_and_out_of_range(self):
        for rows in [
            [{"start":0,"end":2,"text":"a"},{"start":1,"end":3,"text":"b"}],
            [{"start":0,"end":5,"text":"a"}],
        ]:
            with self.assertRaises(ProductionError):
                validate_cues(rows, 4)

    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "FFmpeg needed")
    def test_real_video_packets_preserved(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)
            video=p/"old.mp4"; output=p/"new.mp4"; captions=p/"sentences.srt"
            subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i",
                            "color=c=blue:s=160x90:r=24:d=4","-c:v","libx264","-threads","1",
                            str(video)], check=True)
            captions.write_text("1\n00:00:00,000 --> 00:00:02,000\nFirst sentence.\n\n2\n00:00:02,500 --> 00:00:04,000\nSecond sentence.\n")
            def synth(text, wav):
                with wave.open(str(wav),"wb") as w:
                    w.setnchannels(1);w.setsampwidth(2);w.setframerate(22050)
                    w.writeframes(b"\x00\x00"*22050)
            result=revoice(video,captions,output,None,synth=synth)
            self.assertEqual(result["cues"],2)
            self.assertEqual(stream_hash(video),stream_hash(output))
            with self.assertRaises(ProductionError):
                revoice(video,captions,output,None,synth=synth)
            too_long=p/"too-long.mp4"
            def long(text,wav):
                with wave.open(str(wav),"wb") as w:
                    w.setnchannels(1);w.setsampwidth(2);w.setframerate(22050)
                    w.writeframes(b"\x00\x00"*(22050*5))
            with self.assertRaisesRegex(ProductionError,"needs .*speed"):
                revoice(video,captions,too_long,None,synth=long)
            self.assertFalse(too_long.exists())
