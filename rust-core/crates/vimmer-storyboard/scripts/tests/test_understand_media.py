"""Tests for understand_media.py. No network: API replies are hand-made message dicts.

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
import understand_media as um  # noqa: E402
from test_generate_storyboard import FAKE_KEY, FakeClient  # noqa: E402

PIXEL = "/9j/4AAQSkZJRgABAQ=="  # base64 of a few JPEG bytes; never decoded here


def request(kind="video", **extra):
    req = {
        "model": "claude-haiku-5-5",
        "effort": "low",
        "language": "zh",
        "asset": {"name": "beach.mp4", "kind": kind, "duration_ms": 9000, "width": 1280, "height": 720, "has_audio": True},
        "frames": [{"at_ms": 750 + 1500 * i, "media_type": "image/jpeg", "data": PIXEL} for i in range(6)],
        "transcript": {
            "text": "今天我们来看海。",
            "segments": [{"start_ms": 0, "end_ms": 2790, "text": "今天我们来看海。"}],
            "truncated": False,
        },
    }
    if kind == "image":
        req["asset"] = {"name": "pic.jpg", "kind": "image", "width": 1024, "height": 768}
        req["frames"] = req["frames"][:1]
        req["transcript"] = None
    if kind == "audio":
        req["asset"] = {"name": "talk.m4a", "kind": "audio", "duration_ms": 9000}
        req["frames"] = []
    req.update(extra)
    return req


def message(reply, model="claude-haiku-5-5", stop="end_turn"):
    text = reply if isinstance(reply, str) else json.dumps(reply, ensure_ascii=False)
    return {
        "model": model,
        "stop_reason": stop,
        "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}],
        "usage": {"input_tokens": 400, "output_tokens": 300, "cache_creation_input_tokens": 900},
    }


GOOD = {
    "summary": "海边日落，一个人沿着沙滩走向镜头。",
    "tags": ["海滩", "日落", "人物", "远景"],
    "shots": [
        {"start_seconds": 0, "end_seconds": 4.2, "description": "远景，海面和落日"},
        {"start_seconds": 4.2, "end_seconds": 9, "description": "人物走近，中景"},
    ],
    "quality": {"usable": True, "notes": "前 1 秒手抖"},
}


def run_main(req, client, env_key=FAKE_KEY):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "req.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(req, f, ensure_ascii=False)
        out = io.StringIO()
        env = {"ANTHROPIC_API_KEY": env_key} if env_key else {}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch("sys.stderr", io.StringIO()):
            code = um.main(["--request", path], client_factory=lambda t: client, out=out)
    return code, json.loads(out.getvalue())


class Request(unittest.TestCase):
    def test_one_call_with_labelled_frames_facts_transcript_cached_system_and_schema(self):
        client = FakeClient(message(GOOD))
        code, result = run_main(request(), client)
        self.assertEqual(code, 0, result)
        self.assertEqual(len(client.calls), 1)
        params = client.calls[0]
        self.assertEqual(params["model"], "claude-haiku-5-5")
        self.assertEqual(params["output_config"]["effort"], "low")
        self.assertEqual(params["output_config"]["format"]["schema"], um.SCHEMA)
        self.assertEqual(params["thinking"], {"type": "adaptive"})
        system = params["system"]
        self.assertEqual(system[0]["cache_control"], {"type": "ephemeral"})
        self.assertEqual(system[0]["text"], um.SYSTEM, "the cached prefix does not vary per file")
        self.assertNotIn("betas", params, "Haiku has no server-side fallback")
        content = params["messages"][0]["content"]
        images = [b for b in content if b["type"] == "image"]
        self.assertEqual(len(images), 6)
        self.assertEqual(content[0]["text"], "Frame 1 of 6, at 0.75 s:")
        last = content[-1]["text"]
        self.assertIn("File name: beach.mp4", last)
        self.assertIn("Length: 9 s", last)
        self.assertIn("Size: 1280x720", last)
        self.assertIn("[0 s - 2.79 s] 今天我们来看海。", last)
        self.assertIn("Simplified Chinese", last)

    def test_sonnet_and_opus_get_the_refusal_fallback(self):
        for model in ("claude-sonnet-5-5", "claude-opus-5-5"):
            params = um.request_params(request(model=model))
            self.assertEqual(params["fallbacks"], "default", model)

    def test_the_payload_holds_only_what_the_request_gives(self):
        # Privacy: the only strings sent are the fixed instructions, the labels and the
        # request's own fields; nothing is looked up from disk or the environment.
        req = request()
        params = um.request_params(req)
        self.assertEqual(set(params), {"model", "max_tokens", "system", "messages", "thinking", "output_config"})
        sent = json.dumps(params["messages"], ensure_ascii=False)
        for word in ("/Users", "/Volumes", "/tmp", os.getcwd(), "project", "media.json"):
            self.assertNotIn(word, sent, word)
        images = [b["source"]["data"] for b in params["messages"][0]["content"] if b["type"] == "image"]
        self.assertEqual(images, [f["data"] for f in req["frames"]])
        texts = [b["text"] for b in params["messages"][0]["content"] if b["type"] == "text"]
        for t in texts[:-1]:
            self.assertRegex(t, r"^Frame \d+ of 6, at [\d.]+ s:$")

    def test_a_picture_has_one_image_and_no_transcript_block(self):
        params = um.request_params(request("image"))
        content = params["messages"][0]["content"]
        self.assertEqual([b["type"] for b in content], ["text", "image", "text"])
        self.assertEqual(content[0]["text"], "The picture:")
        self.assertNotIn("<transcript>", content[-1]["text"])

    def test_a_sound_file_is_described_from_its_transcript(self):
        params = um.request_params(request("audio"))
        content = params["messages"][0]["content"]
        self.assertEqual([b["type"] for b in content], ["text"])
        self.assertIn("<transcript>", content[0]["text"])

    def test_bad_requests_are_usage_errors_before_any_call(self):
        for bad in (
            request(asset={"kind": "font"}),
            request(frames=[]),
            request("audio", transcript={"text": "  ", "segments": []}),
            request(frames=[{"at_ms": 0, "data": PIXEL}] * 13),
            request(effort="extreme"),
        ):
            client = FakeClient(message(GOOD))
            code, result = run_main(bad, client)
            self.assertEqual(code, 1)
            self.assertEqual(result["error"]["kind"], "usage", result)
            self.assertEqual(client.calls, [])

    def test_no_key_no_call(self):
        client = FakeClient(message(GOOD))
        code, result = run_main(request(), client, env_key=None)
        self.assertEqual((code, result["error"]["kind"]), (1, "no_api_key"))
        self.assertEqual(client.calls, [])


class Reply(unittest.TestCase):
    def test_a_good_reply_becomes_milliseconds_with_usage_and_cost(self):
        code, result = run_main(request(), FakeClient(message(GOOD)))
        self.assertEqual(code, 0)
        self.assertEqual(result["summary"], GOOD["summary"])
        self.assertEqual(result["tags"], GOOD["tags"])
        self.assertEqual(
            result["shots"],
            [
                {"start_ms": 0, "end_ms": 4200, "text": "远景，海面和落日"},
                {"start_ms": 4200, "end_ms": 9000, "text": "人物走近，中景"},
            ],
        )
        self.assertEqual(result["quality"], {"usable": True, "notes": "前 1 秒手抖"})
        usage = result["usage"]
        self.assertEqual((usage["input_tokens"], usage["output_tokens"]), (400, 300))
        # 400 * 0.10 + 900 * 0.125 + 300 * 0.50, per million.
        self.assertAlmostEqual(usage["cost_usd"], (40 + 112.5 + 150) / 1e6, places=6)
        self.assertEqual(result["warnings"], [])

    def test_shot_times_are_clamped_ordered_and_made_not_to_overlap(self):
        reply = dict(GOOD)
        reply["shots"] = [
            {"start_seconds": 6, "end_seconds": 12.5, "description": "末尾越界"},
            {"start_seconds": -1, "end_seconds": 3, "description": "开头为负"},
            {"start_seconds": 2.5, "end_seconds": 6.5, "description": "与前后重叠"},
            {"start_seconds": 20, "end_seconds": 30, "description": "完全在外"},
            {"start_seconds": 1, "end_seconds": 2, "description": "   "},
            {"start_seconds": "x", "end_seconds": 2, "description": "坏时间"},
        ]
        code, result = run_main(request(), FakeClient(message(reply)))
        self.assertEqual(code, 0, result)
        self.assertEqual(
            [(s["start_ms"], s["end_ms"], s["text"]) for s in result["shots"]],
            [(0, 3000, "开头为负"), (3000, 6500, "与前后重叠"), (6500, 9000, "末尾越界")],
        )
        for s in result["shots"]:
            self.assertTrue(0 <= s["start_ms"] < s["end_ms"] <= 9000)
        self.assertTrue(any("moved" in w for w in result["warnings"]))

    def test_tags_are_deduplicated_and_capped(self):
        reply = dict(GOOD, tags=[" 海滩 ", "海滩"] + [f"t{i}" for i in range(10)])
        _, result = run_main(request(), FakeClient(message(reply)))
        self.assertEqual(len(result["tags"]), um.MAX_TAGS)
        self.assertEqual(result["tags"][:2], ["海滩", "t0"])

    def test_a_picture_or_sound_file_has_no_shots(self):
        for kind in ("image", "audio"):
            _, result = run_main(request(kind), FakeClient(message(GOOD)))
            self.assertEqual(result["shots"], [], kind)
            self.assertTrue(any("dropped" in w for w in result["warnings"]))

    def test_unusable_replies_are_bad_reply_failures_with_their_usage(self):
        for reply in ("not json", [1, 2], dict(GOOD, summary=" "), dict(GOOD, tags="海"), dict(GOOD, shots={})):
            code, result = run_main(request(), FakeClient(message(reply)))
            self.assertEqual(code, 1)
            self.assertEqual(result["error"]["kind"], "bad_reply", reply)
            self.assertEqual(result["usage"]["output_tokens"], 300, "a failed call still costs")

    def test_missing_quality_defaults_to_usable(self):
        reply = {k: v for k, v in GOOD.items() if k != "quality"}
        _, result = run_main(request(), FakeClient(message(reply)))
        self.assertEqual(result["quality"], {"usable": True, "notes": ""})

    def test_refusal_and_max_tokens_are_reported(self):
        refusal = message(GOOD, stop="refusal")
        refusal["stop_details"] = {"category": "bio"}
        _, result = run_main(request(), FakeClient(refusal))
        self.assertEqual(result["error"]["kind"], "refusal")
        _, result = run_main(request(), FakeClient(message("{", stop="max_tokens")))
        self.assertEqual(result["error"]["kind"], "max_tokens")

    def test_api_errors_map_like_the_other_helpers(self):
        import anthropic
        import httpx2 as httpx

        request_ = httpx.Request("POST", "https://api.anthropic.com/v1/messages")
        response = httpx.Response(429, request=request_, json={"error": {"message": "slow down"}})
        error = anthropic.RateLimitError("slow down", response=response, body=None)
        code, result = run_main(request(), FakeClient(error=error))
        self.assertEqual((code, result["error"]["kind"]), (1, "rate_limit"))


if __name__ == "__main__":
    unittest.main()
