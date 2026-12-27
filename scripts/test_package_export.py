import hashlib
from pathlib import Path
import tempfile
import unittest
import zipfile

from package_export import package_export


class PackageTests(unittest.TestCase):
    def test_full_and_split_byte_identical(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            media=root/"documentary.mp4"
            data=bytes(range(256))*10000
            media.write_bytes(data)
            srt=root/"caption.srt";srt.write_text("example")
            full=package_export(media,[srt],root/"documentary.zip")
            with zipfile.ZipFile(full[0]) as z:
                self.assertEqual(z.read(media.name),data)
                self.assertEqual(z.read(srt.name),b"example")
                self.assertIsNone(z.testzip())
            parts=package_export(media,[srt],root/"small.zip",1)
            self.assertEqual(len(parts),3)
            joined=b""
            for i,p in enumerate(parts,1):
                with zipfile.ZipFile(p) as z:
                    self.assertIsNone(z.testzip())
                    joined+=z.read(f"media.part-{i:02}")
                    self.assertIn("READ-ME-FIRST.txt",z.namelist())
            self.assertEqual(hashlib.sha256(joined).hexdigest(),hashlib.sha256(data).hexdigest())
    def test_reject_conflicting_names(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);m=root/"READ-ME-FIRST.txt";m.write_text("x")
            with self.assertRaises(ValueError):
                package_export(m,[],root/"transfer.zip")
