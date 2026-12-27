import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch
import youtube_publisher as y

def plan(key="entry-1", auto=True):
    return {"id": key, "project_id": "project", "job_id": "job-"+key,
            "platform": "youtube", "title": "Original question", "description": "Original video",
            "scheduled_at": int(time.time())+3600, "status": "scheduled", "auto_youtube": auto,
            "youtube_made_for_kids": False, "youtube_synthetic": False}

class FakeStudio:
    def __init__(self, entries):
        self.plans = {e["id"]: e for e in entries}
        self.public = []
        self.downloads = []
    def entries(self):
        return self.plans
    def entry(self, e):
        return self.plans.get(e["id"])
    def download(self, e, path):
        self.downloads.append(e["id"])
        path.write_bytes(b"original video bytes")
        return 20, "digest"
    def mark_public(self, e, vid):
        self.public.append((e["id"], vid))
        self.plans[e["id"]]["status"] = "published"

class FakeYT:
    config = {"channel_id": "channel"}
    def __init__(self):
        self.remote = {}
        self.starts = self.uploads = 0
        self.schedule_calls = []
        self.interrupt = False
    def verify_channel(self):
        return "Channel"
    def start_upload(self, e, size):
        self.starts += 1
        self.meta = e
        return "session-"+str(self.starts)
    def upload(self, s, p, size):
        self.uploads += 1
        if self.interrupt:
            self.interrupt = False
            raise y.PublisherError("interrupted")
        vid = "video-"+s
        self.remote[vid] = {"privacyStatus": "private", "uploadStatus": "processed"}
        return vid
    def video(self, vid):
        return self.remote[vid].copy()
    def set_schedule(self, vid, plan, when=None):
        self.schedule_calls.append(when)
        self.remote[vid].pop("publishAt", None)
        if when is not None:
            self.remote[vid]["publishAt"] = y.iso(when)
        return self.video(vid)

class PublisherTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.s = FakeStudio([plan(), plan("manual-1", False)])
        self.y = FakeYT()
    def tearDown(self):
        self.temp.cleanup()
    def worker(self):
        return y.Worker(self.s, self.y, self.root/"receipts.json",
                        self.root/"status.json", self.root/"staging")

    def test_private_first_schedule_verify_no_duplicate_or_manual(self):
        w = self.worker()
        w.cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertEqual(w.receipts["entry-1"]["state"], "scheduled_on_youtube")
        self.assertNotIn("manual-1", w.receipts)
        self.assertEqual(self.s.public, [])
        self.worker().cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertEqual(len(self.y.schedule_calls), 1)

    def test_cancel_remote_schedule(self):
        w = self.worker()
        w.cycle()
        self.s.plans["entry-1"]["status"] = "blocked"
        self.worker().cycle()
        self.assertIsNone(self.y.schedule_calls[-1])
        self.assertEqual(self.worker().receipts["entry-1"]["state"], "canceled_on_youtube")

    def test_upload_resume_same_session(self):
        self.y.interrupt = True
        self.worker().cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertIn("session", self.worker().receipts["entry-1"])
        self.worker().cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertEqual(self.y.uploads, 2)
        self.assertEqual(self.worker().receipts["entry-1"]["state"], "scheduled_on_youtube")

    def test_no_past_or_unapproved_upload(self):
        self.s.plans["entry-1"]["scheduled_at"] = int(time.time())-1
        self.s.plans["blocked"] = plan("blocked")
        self.s.plans["blocked"]["status"] = "blocked"
        self.worker().cycle()
        self.assertEqual(self.y.starts, 0)

    def test_duplicate_bytes_not_delivered_again(self):
        self.s.plans["entry-2"] = plan("entry-2")
        self.s.plans["entry-2"]["scheduled_at"] += 100
        self.worker().cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertEqual(self.worker().receipts["entry-2"]["state"], "needs_review")

    def test_optional_rolling_daily_cap_persists_and_resumes(self):
        next_plan = plan("entry-2")
        next_plan["scheduled_at"] += 2 * 86400
        self.s.plans[next_plan["id"]] = next_plan
        def paced():
            return y.Worker(self.s, self.y, self.root/"receipts.json",
                            self.root/"status.json", self.root/"staging", 1)
        w = paced()
        w.cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertEqual(w.receipts["entry-2"]["state"], "waiting_for_daily_slot")
        self.assertEqual(self.s.downloads, ["entry-1"])
        paced().cycle()
        self.assertEqual(self.y.starts, 1)
        # Our mock returns identical media; after the cap expires, existing
        # duplicate protection still blocks the second transfer.
        with patch.object(y.time, "time", return_value=w.receipts["entry-1"]["upload_started_at"]+86401):
            resumed = paced()
            resumed.cycle()
        self.assertEqual(self.y.starts, 1)
        self.assertEqual(resumed.receipts["entry-2"]["state"], "needs_review")

    def test_public_only_after_remote_verified(self):
        w = self.worker()
        w.cycle()
        rec = w.receipts["entry-1"]
        self.y.remote[rec["video_id"]] = {"privacyStatus":"public", "uploadStatus":"processed"}
        with patch.object(y.time, "time", return_value=rec["plan"]["scheduled_at"] + 30):
            self.worker().cycle()
        self.assertEqual(self.s.public, [("entry-1", rec["video_id"])])
        self.assertEqual(self.worker().receipts["entry-1"]["state"], "published_verified")

    def test_audience_and_url(self):
        e = plan()
        self.assertEqual(y.status_fields(e)["privacyStatus"], "private")
        self.assertNotIn("publishAt", y.status_fields(e))
        del e["youtube_made_for_kids"]
        self.assertFalse(y.eligible(e))
        with self.assertRaises(y.PublisherError):
            y.status_fields(e)
        self.assertEqual(y.uploaded_bytes("bytes=0-7", 10), 8)
        with self.assertRaises(y.ManualReview):
            y.upload_url("https://youtube.googleapis.com.evil.test/upload/youtube/v3/videos?x=1")

    def test_upload_session_query_recovers_completed_response(self):
        yt = y.YouTube({"channel_id":"channel"}, access_token="mock")
        with patch.object(yt, "call", return_value=(200, {}, b'{"id":"video_1"}')) as call:
            self.assertEqual(yt.upload("https://www.googleapis.com/upload/youtube/v3/videos?upload_id=sample",
                                      self.root/"not-read", 200), "video_1")
            self.assertEqual(call.call_count, 1)

if __name__ == "__main__":
    unittest.main()
