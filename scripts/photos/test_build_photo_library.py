"""python3 -m unittest discover -s scripts/photos  (needs ffmpeg)"""
import json
import struct
import subprocess
import tempfile
import unittest
from pathlib import Path

import build_photo_library as b


def picture(path, w, h, color="red"):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"color={color}:s={w}x{h}", "-frames:v", "1", str(path)], check=True)


def turned(path):
    """Marks a JPEG as lying on its side (EXIF orientation 6), as cameras do."""
    tiff = b"II*\0" + struct.pack("<IH", 8, 1) + struct.pack("<HHII", 0x0112, 3, 1, 6) + struct.pack("<I", 0)
    body = b"Exif\0\0" + tiff
    data = path.read_bytes()
    path.write_bytes(data[:2] + b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body + data[2:])


class Library(unittest.TestCase):
    def test_the_catalog_is_complete(self):
        rows = b.catalog()
        self.assertEqual([int(r["number"]) for r in rows], list(range(1, 197)))
        self.assertEqual(len({r["page"] for r in rows}), 196)
        for r in rows:
            self.assertTrue(all(r[k].strip() for k in ("category", "title", "en", "zh", "ja", "source", "page")), r["number"])

    def test_photos_are_matched_scaled_and_kept(self):
        rows = b.catalog()
        code = {r["number"]: r["page"][-10:] for r in rows}
        with tempfile.TemporaryDirectory() as t:
            src, lib = Path(t, "in"), Path(t, "lib")
            (src / "more").mkdir(parents=True)
            picture(src / f"StockSnap_{code['2']}.jpg", 5000, 3000)
            picture(src / "more" / f"{code['7'].lower()} (1).jpg", 3000, 2000)
            turned(src / "more" / f"{code['7'].lower()} (1).jpg")
            picture(src / "6.png", 2000, 1500)
            picture(src / f"StockSnap_{code['3']}.jpg", 960, 640)
            (src / f"StockSnap_{code['4']}.jpg").write_text("not a picture")
            picture(src / "holiday.jpg", 2000, 1000)
            r = b.build(src, lib, rows)
            self.assertEqual(r["added"], ["photo-002", "photo-006", "photo-007"])
            self.assertEqual([x[0] for x in r["small"]], ["photo-003"])
            self.assertEqual([x[0] for x in r["failed"]], ["photo-004"])
            self.assertEqual(r["left"], ["holiday.jpg"])
            got = {p["id"]: p for p in json.loads((lib / "library.json").read_text(encoding="utf-8"))["photos"]}
            self.assertEqual((got["photo-002"]["width"], got["photo-002"]["height"]), (2560, 1536))
            self.assertEqual((got["photo-006"]["width"], got["photo-006"]["height"]), (2000, 1500))
            self.assertEqual((got["photo-007"]["width"], got["photo-007"]["height"]), (1707, 2560))
            self.assertIn("学习", got["photo-002"]["words"])
            self.assertFalse((lib / "photos/photo-003.jpg").exists() or list(lib.rglob("*.new*")))
            # Another folder later: the first photos stay.
            more = Path(t, "in2")
            more.mkdir()
            picture(more / f"StockSnap_{code['10']}.jpg", 3000, 2000)
            r = b.build(more, lib, rows)
            self.assertEqual((r["added"], r["total"]), (["photo-010"], 4))


if __name__ == "__main__":
    unittest.main()
