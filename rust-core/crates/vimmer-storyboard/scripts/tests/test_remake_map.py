"""Tests for remake_map.py (a model maps a reference video's scenes). No network: API replies are
hand-made.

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
import remake_map as rm  # noqa: E402
from test_generate_storyboard import FakeClient  # noqa: E402

TEST_KEY = "test-key-not-real"
PROMPT = os.path.join(os.path.dirname(HERE), "..", "prompts", "remake_map.md")
REPLY = {"units": [{"unit": "scene 1", "role": "hook", "scene": "chapter", "note": ""}],
         "fills": [{"unit": "scene 1", "slot": "title", "from": "title 1", "text": ""}]}
MESSAGE = "Reference video: portrait (1080x1920), 24 s, 1 shots.\n\n## scene 1\n  title 1: Made-up title\n"


def message(text, model="claude-sonnet-5-5", stop="end_turn"):
    return {"model": model, "stop_reason": stop,
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}],
            "usage": {"input_tokens": 1500, "output_tokens": 400, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}


def run_main(req, client, key=TEST_KEY):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "req.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(req, f)
        out = io.StringIO()
        env = {"ANTHROPIC_API_KEY": key} if key else {}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch("sys.stderr", io.StringIO()):
            code = rm.main(["--request", path, "--prompt-file", PROMPT], client_factory=lambda timeout: client, out=out)
        return code, json.loads(out.getvalue())


class RemakeMapTest(unittest.TestCase):
    def test_the_message_is_sent_as_given_with_the_cached_prompt_and_schema(self):
        client = FakeClient(message(json.dumps(REPLY)))
        code, result = run_main({"message": MESSAGE}, client)
        self.assertEqual(code, 0)
        self.assertTrue(result["ok"])
        self.assertEqual(json.loads(result["reply_json"]), REPLY)
        call = client.calls[0]
        self.assertEqual(call["model"], "claude-sonnet-5-5")
        self.assertEqual(call["messages"], [{"role": "user", "content": MESSAGE}])
        self.assertEqual(call["system"][0]["cache_control"], {"type": "ephemeral"})
        self.assertNotIn("Remake mapping prompt", call["system"][0]["text"], "only what is below the line")

    def test_schema_is_two_lists_of_required_strings_only(self):
        s = rm.schema()
        self.assertEqual(s["required"], ["units", "fills"])
        for key in ("units", "fills"):
            item = s["properties"][key]["items"]
            self.assertFalse(item["additionalProperties"])
            self.assertEqual(sorted(item["required"]), sorted(item["properties"]))
            self.assertTrue(all(p == {"type": "string", "description": p["description"]} for p in item["properties"].values()))
        text = json.dumps(s)
        for bad in ("maxLength", "minimum", "maximum", "enum", "anyOf", "\"null\""):
            self.assertNotIn(bad, text)

    def test_history_turns_carry_what_was_turned_down(self):
        client = FakeClient(message(json.dumps(REPLY)))
        run_main({"message": MESSAGE, "history": [{"assistant": "{}", "feedback": "scene 1: `x` is not a library scene"}]}, client)
        msgs = client.calls[0]["messages"]
        self.assertEqual([m["role"] for m in msgs], ["user", "assistant", "user"])
        self.assertIn("is not a library scene", msgs[2]["content"])

    def test_no_key_or_no_message_makes_no_call(self):
        client = FakeClient(message(json.dumps(REPLY)))
        code, result = run_main({"message": MESSAGE}, client, key=None)
        self.assertEqual((code, result["error"]["kind"]), (1, "no_api_key"))
        code, result = run_main({"message": "  "}, client)
        self.assertEqual((code, result["error"]["kind"]), (1, "usage"))
        self.assertEqual(client.calls, [])

    def test_the_key_never_reaches_the_output(self):
        client = FakeClient(message(json.dumps(REPLY)))
        _, result = run_main({"message": MESSAGE}, client)
        self.assertNotIn(TEST_KEY, json.dumps(result))


if __name__ == "__main__":
    unittest.main()
