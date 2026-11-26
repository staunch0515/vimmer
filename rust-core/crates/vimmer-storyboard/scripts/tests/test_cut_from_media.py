"""Tests for cut_from_media.py ("按素材出片", P3-3). No network: API replies are hand-made.

    ~/.local/share/vimmer/llm-venv/bin/python -m unittest discover -s \
        rust-core/crates/vimmer-storyboard/scripts/tests -v
"""

import io
import json
import os
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import cut_from_media as cm  # noqa: E402
from test_generate_storyboard import FakeClient  # noqa: E402

TEST_KEY = "test-key-not-real"
PROMPT = os.path.join(os.path.dirname(HERE), "..", "prompts", "cut.md")

REPLY = {
    "status": "ok", "explanation": "先海边后小镇。", "title": "海边小镇",
    "scenes": [{"asset": "asset:m_sea", "start_ms": 0, "end_ms": 4000, "text": "", "narration": "傍晚的海边。", "reason": "日落远景"}],
}


def message(text, model="claude-opus-5-5", stop="end_turn"):
    return {
        "model": model, "stop_reason": stop,
        "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}],
        "usage": {"input_tokens": 900, "output_tokens": 700, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 2400},
    }


def request(**extra):
    req = {
        "intent": "30 秒的旅行回顾，节奏快一点，配上旁白",
        "language": "zh",
        "orientation": "landscape",
        "target_seconds": 30,
        "tolerance_seconds": 4.5,
        "catalog": [
            "- asset:m_sea — sea.mp4, video, 20.0 s, 1920×1080, no sound",
            "    content: 海边日落",
            "    shots: [0.0–6.0 s] 远景日落 | [6.0–20.0 s] 海浪近景",
            "- asset:m_raw — raw.mp4, video, 8.0 s, 1920×1080, sound",
            "    NOT ANALYZED: what it shows is unknown (analysing it in the asset panel would tell you)",
        ],
        "media_note": "1 file is marked NOT ANALYZED: …",
        "ids": ["asset:m_sea", "asset:m_raw"],
        "model": "claude-opus-5-5",
        "effort": "medium",
    }
    req.update(extra)
    return req


def run_main(req, client, env_key=TEST_KEY):
    out = io.StringIO()
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "req.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(req, f, ensure_ascii=False)
        env = {"ANTHROPIC_API_KEY": env_key} if env_key else {}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch("sys.stderr", io.StringIO()):
            code = cm.main(["--request", path, "--prompt-file", PROMPT], client_factory=lambda timeout: client, out=out)
    return code, json.loads(out.getvalue())


class CutHelperTest(unittest.TestCase):
    def test_ok_reply_is_passed_through_with_usage_and_cost(self):
        code, result = run_main(request(), FakeClient(message(json.dumps(REPLY, ensure_ascii=False))))
        self.assertEqual(code, 0)
        self.assertTrue(result["ok"])
        self.assertEqual(json.loads(result["reply_json"])["scenes"][0]["asset"], "asset:m_sea")
        self.assertGreater(result["usage"]["cost_usd"], 0)

    def test_request_shape_cache_and_strict_schema_with_only_the_selected_ids(self):
        client = FakeClient(message(json.dumps(REPLY, ensure_ascii=False)))
        run_main(request(), client)
        params = client.calls[0]
        self.assertEqual(params["system"][0]["cache_control"], {"type": "ephemeral"})
        self.assertNotIn("# \"按素材出片\" prompt", params["system"][0]["text"])
        self.assertIn("You are a video editor.", params["system"][0]["text"])
        self.assertEqual(params["output_config"]["effort"], "medium")
        schema = params["output_config"]["format"]["schema"]
        self.assertEqual(schema["properties"]["scenes"]["items"]["properties"]["asset"]["enum"], ["asset:m_sea", "asset:m_raw"])

        def walk(node):
            if node.get("type") == "object":
                self.assertIs(node.get("additionalProperties"), False)
                self.assertEqual(sorted(node["required"]), sorted(node["properties"]))
                for child in node["properties"].values():
                    walk(child)
            if node.get("type") == "array":
                walk(node["items"])

        walk(schema)
        self.assertEqual(params["fallbacks"], "default")

    def test_user_message_is_text_only(self):
        client = FakeClient(message(json.dumps(REPLY, ensure_ascii=False)))
        run_main(request(), client)
        messages = client.calls[0]["messages"]
        self.assertEqual(len(messages), 1)
        content = messages[0]["content"]
        self.assertIsInstance(content, str, "no image blocks: the content is one string")
        self.assertIn("<intent>\n30 秒的旅行回顾，节奏快一点，配上旁白\n</intent>", content)
        self.assertIn("Target length: 30 s (the total must be within ±4.5 s).", content)
        self.assertIn("Frame: landscape 16:9 (1920×1080).", content)
        self.assertIn("Simplified Chinese (zh)", content)
        self.assertIn("    shots: [0.0–6.0 s] 远景日落", content)
        self.assertIn("(1 file is marked NOT ANALYZED: …)", content)
        dumped = json.dumps(client.calls[0], ensure_ascii=False)
        for absent in ["base64", "image/jpeg", '"type": "image"', "/Users/", TEST_KEY]:
            self.assertNotIn(absent, dumped)

    def test_no_target_says_so(self):
        user = cm.build_user_message(request(target_seconds=None, tolerance_seconds=None, orientation=None))
        self.assertIn("Target length: none given", user)
        self.assertIn("Frame: chosen by the program from the files.", user)

    def test_history_turns_carry_the_checkers_problems(self):
        client = FakeClient(message(json.dumps(REPLY, ensure_ascii=False)))
        req = request(history=[{"assistant": "{\"status\": \"ok\"}", "feedback": "scene 1: end_ms 25000 is past the end of sea.mp4"}])
        run_main(req, client)
        msgs = client.calls[0]["messages"]
        self.assertEqual([m["role"] for m in msgs], ["user", "assistant", "user"])
        self.assertIn("The checker rejected that cut:\nscene 1: end_ms 25000", msgs[2]["content"])

    def test_no_key_and_bad_requests_make_no_call(self):
        client = FakeClient(message("{}"))
        code, result = run_main(request(), client, env_key=None)
        self.assertEqual((code, result["error"]["kind"]), (1, "no_api_key"))
        for bad in [request(intent="  "), request(ids=[]), request(ids=["m_sea"]), request(effort="huge"), request(intent="x" * 1001)]:
            code, result = run_main(bad, client)
            self.assertEqual((code, result["error"]["kind"]), (1, "usage"), bad)
        self.assertEqual(client.calls, [])

    def test_refusal_is_a_failure_with_usage(self):
        code, result = run_main(request(), FakeClient(message("", stop="refusal")))
        self.assertEqual(code, 1)
        self.assertEqual(result["error"]["kind"], "refusal")
        self.assertIsNotNone(result["usage"])

    def test_the_prompt_states_the_rules(self):
        with open(PROMPT, encoding="utf-8") as f:
            text = f.read()
        for needle in [
            "Use only the listed files, each by its `asset:<id>` exactly as listed. Never invent an id.",
            "keeps its own sound, so it gets NO narration",
            "answer `no_match`",
            "`NOT ANALYZED`",
            "milliseconds of the FILE",
        ]:
            self.assertIn(needle, text)


if __name__ == "__main__":
    unittest.main()
