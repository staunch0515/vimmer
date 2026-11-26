"""Tests for the media part of edit_timeline.py (P3-2): description lines under each project
file, the note, the `media` field of the reply, and the prompt's rules for choosing by content.
No network.

    ~/.local/share/vimmer/llm-venv/bin/python -m unittest discover -s \
        rust-core/crates/vimmer-storyboard/scripts/tests -v
"""

import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import edit_timeline as et  # noqa: E402
from test_edit_timeline import PROMPT, REPLY, FakeClient, message, request, run_main  # noqa: E402

SEA = {
    "path": "assets/sea.mp4", "id": "m_sea", "bytes": 4096, "kind": "video", "origin": "project",
    "duration_ms": 20000, "width": 1920, "height": 1080,
    "about": ["content: 海边日落的远景", "shots: [0.0–6.0 s] 远景日落 | [6.0–20.0 s] 海浪近景", "speech: none (transcribed, nobody speaks)"],
}
RAW = {
    "path": "assets/raw.mp4", "id": "m_raw", "bytes": 4096, "kind": "video", "origin": "project",
    "duration_ms": 8000, "about": ["NOT ANALYZED: what it shows is unknown (analysing it in the asset panel would tell you)"],
}


class EditMediaTest(unittest.TestCase):
    def test_description_lines_follow_their_file_indented(self):
        user = et.build_user_message(request(assets=[SEA, RAW], media_note="1 file is marked NOT ANALYZED: …"))
        self.assertIn(
            "- asset:m_sea — sea.mp4 (assets/sea.mp4), video, 20.0 s, 1920×1080, 4 KB\n"
            "    content: 海边日落的远景\n"
            "    shots: [0.0–6.0 s] 远景日落 | [6.0–20.0 s] 海浪近景\n"
            "    speech: none (transcribed, nobody speaks)\n"
            "- asset:m_raw",
            user,
        )
        self.assertIn("    NOT ANALYZED: what it shows is unknown", user)
        self.assertIn("(1 file is marked NOT ANALYZED: …)", user)
        # The note comes after the project files.
        self.assertLess(user.index("asset:m_raw"), user.index("(1 file is marked"))

    def test_without_descriptions_the_list_is_as_before(self):
        plain = dict(SEA)
        del plain["about"]
        user = et.build_user_message(request(assets=[plain]))
        self.assertIn("- asset:m_sea — sea.mp4 (assets/sea.mp4), video, 20.0 s, 1920×1080, 4 KB\n", user)
        self.assertNotIn("content:", user)
        self.assertNotIn("NOT ANALYZED", user)

    def test_the_schema_asks_for_media_with_a_reason(self):
        media = et.EDIT_SCHEMA["properties"]["media"]
        self.assertIn("media", et.EDIT_SCHEMA["required"])
        self.assertEqual(sorted(media["items"]["required"]), ["asset", "reason", "scene_id"])
        self.assertIs(media["items"]["additionalProperties"], False)

    def test_a_reply_with_media_passes_through(self):
        reply = dict(REPLY, media=[{"scene_id": "scene-02", "asset": "asset:m_sea", "reason": "日落远景"}])
        code, result, _ = run_main(request(assets=[SEA]), FakeClient(message(json.dumps(reply, ensure_ascii=False))))
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(result["reply_json"])["media"][0]["reason"], "日落远景")

    def test_the_prompt_teaches_choosing_by_content(self):
        with open(PROMPT, encoding="utf-8") as f:
            text = f.read()
        for needle in [
            "## Choosing media by content",
            "Pick a file by what it shows or says",
            "set `trim_start_ms` / `trim_end_ms` to that shot's start and end",
            '`"duration_mode": "clip"`',
            "A narration-driven scene",
            "Never invent an id or a path",
            "do not pick one at random",
            "NOT ANALYZED",
            "分析素材",
            "In `media`, add one entry per scene",
        ]:
            self.assertIn(needle, text)


if __name__ == "__main__":
    unittest.main()
