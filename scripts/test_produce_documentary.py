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
