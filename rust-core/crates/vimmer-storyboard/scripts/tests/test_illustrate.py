"""Tests for illustrate.py. No network: API replies are hand-made message dicts.

    ~/.local/share/vimmer/llm-venv/bin/python -m unittest discover -s \
        rust-core/crates/vimmer-storyboard/scripts/tests -v
"""

import base64
import hashlib
import io
import json
import os
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import illustrate as il  # noqa: E402
from test_generate_storyboard import FAKE_KEY, FakeClient, fixture  # noqa: E402

STYLE = {
    "name": "Dusk",
    "palette": ["#141a2e", "#d9a441"],
    "background": "gradient",
    "line": "none",
    "shapes": "flat",
    "composition": "upper half",
    "mood": "calm",
    "motifs": "moon",
}


def message(text, model="claude-opus-5-5", stop="end_turn", out=3000):
    return {
        "model": model,
        "stop_reason": stop,
        "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}],
        "usage": {"input_tokens": 1500, "output_tokens": out},
    }


def request(kind="scene", **extra):
    req = {
        "kind": kind,
        "model": "claude-opus-5-5",
        "effort": "medium",
        "title": "西安钟楼",
        "language": "zh",
        "orientation": "landscape",
        "width": 1920,
        "height": 1080,
    }
    if kind == "scene":
        req["style"] = STYLE
        req["scene"] = {"text": "西安钟楼，古城的中心。", "image_prompt": "黄昏时分的钟楼"}
    else:
        req["scenes"] = [{"text": "a", "image_prompt": "p1"}, {"text": "b", "image_prompt": ""}]
    req.update(extra)
    return req


def run_main(req, client, env_key=FAKE_KEY):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "req.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(req, f, ensure_ascii=False)
        out = io.StringIO()
        env = {"ANTHROPIC_API_KEY": env_key} if env_key else {}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch("sys.stderr", io.StringIO()):
            code = il.main(["--request", path], client_factory=lambda t: client, out=out)
    return code, json.loads(out.getvalue())


class Prompts(unittest.TestCase):
    def test_layout_bands_follow_the_canvas(self):
        land = il.layout({"width": 1920, "height": 1080})
        self.assertEqual(land["calm_y"], 594)
        self.assertEqual(land["text_band"], "45%")
        port = il.layout({"width": 1080, "height": 1920})
        self.assertEqual(port["calm_y"], 1114)
        self.assertEqual(port["margin"], 65)

    def test_scene_system_prompt_carries_canvas_style_and_rules(self):
        system = il.system_prompt(request())
        self.assertIn('viewBox="0 0 1920 1080"', system)
        self.assertIn("y > 594", system)
        self.assertIn("- palette: #141a2e, #d9a441", system)
        self.assertIn("- motifs: moon", system)
        for rule in ("script", "foreignObject", "#id", "No text"):
            self.assertIn(rule, system)
        self.assertNotIn("{", system.replace("{style}", ""))

    def test_style_prompt_lists_every_scene(self):
        req = request("style", orientation="portrait", width=1080, height=1920)
        system = il.system_prompt(req)
        self.assertIn("1080x1920 (portrait)", system)
        msgs = il.style_messages(req)
        self.assertIn("1. text: a\n   picture: p1", msgs[0]["content"])
        self.assertIn("picture: (none; picture the scene text)", msgs[0]["content"])

    def test_scene_prompt_falls_back_to_the_text_and_replays_history(self):
        req = request(
            scene={"text": "只有文字。", "image_prompt": " "},
            history=[{"assistant": "<svg>bad", "feedback": "no viewBox"}],
        )
        msgs = il.scene_messages(req)
        self.assertEqual([m["role"] for m in msgs], ["user", "assistant", "user"])
        self.assertIn("<picture>只有文字。</picture>", msgs[0]["content"])
        self.assertEqual(msgs[1]["content"], "<svg>bad")
        self.assertIn("no viewBox", msgs[2]["content"])

    def test_request_params(self):
        scene = il.request_params(request())
        self.assertEqual(scene["thinking"], {"type": "adaptive"})
        self.assertEqual(scene["output_config"], {"effort": "medium"})
        self.assertEqual(scene["max_tokens"], il.DEFAULT_MAX_TOKENS[("simple", "scene")])
        self.assertEqual(scene["fallbacks"], "default")
        self.assertNotIn("temperature", scene)
        style = il.request_params(request("style", max_tokens=5000))
        self.assertEqual(style["output_config"]["format"]["type"], "json_schema")
        self.assertEqual(style["max_tokens"], 5000)
        haiku = il.request_params(request(model="claude-haiku-5-5"))
        self.assertNotIn("fallbacks", haiku)


class DetailLevels(unittest.TestCase):
    def test_simple_prompts_are_unchanged(self):
        # `simple` must stay byte for byte what it was before the detail levels (2026-11-16), so
        # its pictures keep their look; a missing `detail` means `simple`.
        digest = lambda s: hashlib.sha256(s.encode()).hexdigest()  # noqa: E731
        self.assertEqual(
            digest(il.STYLE_SYSTEM),
            "96591a77a14a33c3150d202d85a0397491440fc8d9a59e379aa62a45adfc4b40",
        )
        self.assertEqual(
            digest(il.SCENE_SYSTEM),
            "0468a5e0a762abb88d09bc79e819fbd1e04ba9d57ef1d1b706b1265ecf41903e",
        )
        for kind in ("style", "scene"):
            req = request(kind)
            self.assertEqual(il.request_params(req), il.request_params(dict(req, detail="simple")))
        self.assertIn("a few dozen well-chosen shapes", il.system_prompt(request()))
        style = il.request_params(request("style"))
        self.assertEqual(style["output_config"]["format"]["schema"], il.STYLE_SCHEMA)

    def test_rich_scene_prompt(self):
        req = request(detail="rich", style=dict(STYLE, lighting="key light upper right"))
        system = il.system_prompt(req)
        self.assertIn("never clip art", system)
        self.assertIn("feTurbulence", system)
        self.assertIn("15-25 KB", system)
        self.assertIn("y > 594", system)
        self.assertIn("- lighting: key light upper right", system)
        self.assertIn('viewBox="0 0 1920 1080"', system)
        for rule in ("script", "foreignObject", "#id", "No text"):
            self.assertIn(rule, system)
        self.assertNotIn("a few dozen", system)
        self.assertNotIn("{", system.replace("{style}", ""))
        params = il.request_params(req)
        self.assertEqual(params["max_tokens"], il.DEFAULT_MAX_TOKENS[("rich", "scene")])
        self.assertGreater(params["max_tokens"], il.DEFAULT_MAX_TOKENS[("simple", "scene")])

    def test_rich_style_asks_for_light_depth_and_texture(self):
        req = request("style", detail="rich", orientation="portrait", width=1080, height=1920)
        system = il.system_prompt(req)
        self.assertIn("1080x1920 (portrait)", system)
        self.assertIn("One key light", system)
        schema = il.request_params(req)["output_config"]["format"]["schema"]
        self.assertIs(schema, il.RICH_STYLE_SCHEMA)
        for key in ("lighting", "depth", "texture"):
            self.assertIn(key, schema["required"])
            self.assertNotIn(key, il.STYLE_SCHEMA["required"])
        self.assertEqual(set(schema["required"]), set(schema["properties"]))

    def test_rich_style_fields_are_printed_in_order(self):
        style = dict(STYLE, texture="grain 0.08", lighting="upper right", depth="five layers")
        lines = il.format_style(style).splitlines()
        self.assertEqual(
            [line.split(":")[0] for line in lines[-3:]], ["- lighting", "- depth", "- texture"]
        )

    def test_recorded_rich_reply(self):
        # A real rich reply (claude-opus-5-5, effort medium, 2026-11-16, zh-xian scene 1).
        data = fixture("recorded_rich_zh_scene.json")
        result = il.interpret(data, request(detail="rich"))
        self.assertEqual(result["stop_reason"], "end_turn")
        self.assertTrue(result["svg"].startswith("<svg"))
        self.assertTrue(result["svg"].endswith("</svg>"))
        self.assertIn("feTurbulence", result["svg"])
        out = result["usage"]["output_tokens"]
        self.assertAlmostEqual(
            result["usage"]["cost_usd"], (result["usage"]["input_tokens"] * 4 + out * 20) / 1e6
        )

    def test_recorded_rich_style(self):
        data = fixture("recorded_rich_zh_style.json")
        result = il.interpret(data, request("style", detail="rich"))
        for key in il.RICH_STYLE_SCHEMA["required"]:
            self.assertTrue(result["style"][key], key)

    def test_unknown_detail_is_a_usage_error(self):
        code, result = run_main(request(detail="fancy"), FakeClient(message("x")))
        self.assertEqual(code, 1)
        self.assertEqual(result["error"]["kind"], "usage")

    def test_rich_request_runs(self):
        client = FakeClient(message('<svg viewBox="0 0 1920 1080"><rect/></svg>'))
        code, result = run_main(request(detail="rich"), client)
        self.assertEqual(code, 0)
        self.assertIn("never clip art", client.calls[0]["system"])


PNG = b"\x89PNG\r\n\x1a\n" + b"fake picture bytes"
FIRST_SVG = '<svg viewBox="0 0 1920 1080"><rect width="9" height="9"/></svg>'


def review_request(png_path, **extra):
    req = request("scene", **extra)
    req.update(kind="review", svg=FIRST_SVG, image_path=png_path)
    return req


class Review(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.png = os.path.join(self.dir.name, "pic.png")
        with open(self.png, "wb") as f:
            f.write(PNG)

    def test_the_request_shows_the_picture_with_the_checklist_and_the_source(self):
        params = il.request_params(review_request(self.png, detail="rich"))
        self.assertEqual(params["output_config"], {"effort": "medium"})
        self.assertEqual(params["max_tokens"], 48000)
        system = params["system"]
        self.assertIn("REVIEWING", system)
        self.assertIn("recognisable", system)
        self.assertIn("y > 594", system)
        self.assertIn("- palette: #141a2e, #d9a441", system)  # the style guide is still there
        content = params["messages"][0]["content"]
        self.assertEqual(content[0]["type"], "image")
        self.assertEqual(content[0]["source"]["media_type"], "image/png")
        self.assertEqual(base64.b64decode(content[0]["source"]["data"]), PNG)
        self.assertIn(FIRST_SVG, content[1]["text"])
        self.assertIn("西安钟楼，古城的中心。", content[1]["text"])
        self.assertIn("黄昏时分的钟楼", content[1]["text"])

    def test_fine_and_revised_replies(self):
        for text in ("FINE", "fine.", "`FINE`", "**FINE**"):
            code, result = run_main(review_request(self.png), FakeClient(message(text, out=40)))
            self.assertEqual((code, result["kind"], result["verdict"]), (0, "review", "fine"), text)
            self.assertNotIn("svg", result)
        fixed = '<svg viewBox="0 0 1920 1080"><circle r="5"/></svg>'
        client = FakeClient(message("Moved the moon.\n```svg\n" + fixed + "\n```"))
        code, result = run_main(review_request(self.png), client)
        self.assertEqual((code, result["verdict"], result["svg"]), (0, "revised", fixed))
        self.assertGreater(result["usage"]["cost_usd"], 0)

    def test_an_unreadable_answer_is_a_failure_that_keeps_the_usage(self):
        code, result = run_main(review_request(self.png), FakeClient(message("Looks nice to me")))
        self.assertEqual((code, result["error"]["kind"]), (1, "bad_reply"))
        self.assertGreater(result["usage"]["cost_usd"], 0)

    def test_bad_review_requests(self):
        missing = review_request(os.path.join(self.dir.name, "none.png"))
        code, result = run_main(missing, FakeClient(message("FINE")))
        self.assertEqual((code, result["error"]["kind"]), (1, "input"))
        no_svg = review_request(self.png)
        del no_svg["svg"]
        code, result = run_main(no_svg, FakeClient(message("FINE")))
        self.assertEqual((code, result["error"]["kind"]), (1, "usage"))
        no_style = review_request(self.png)
        del no_style["style"]
        code, result = run_main(no_style, FakeClient(message("FINE")))
        self.assertEqual((code, result["error"]["kind"]), (1, "usage"))

    def test_the_default_effort_is_medium(self):
        self.assertEqual(il.DEFAULT_EFFORT, "medium")
        req = request()
        del req["effort"]
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "r.json")
            with open(path, "w", encoding="utf-8") as f:
                json.dump(req, f)
            self.assertEqual(il.load_request(path)["effort"], "medium")


class Replies(unittest.TestCase):
    def test_extract_svg_tolerates_fences_and_preambles(self):
        svg = '<svg viewBox="0 0 1 1"><rect/></svg>'
        self.assertEqual(il.extract_svg(svg), svg)
        self.assertEqual(il.extract_svg("Here:\n```svg\n" + svg + "\n```"), svg)
        self.assertIsNone(il.extract_svg("no picture"))
        self.assertIsNone(il.extract_svg('<svg viewBox="0 0 1 1"><rect/>'))

    def test_scene_reply_with_usage(self):
        result = il.interpret(message("```\n<svg viewBox='0 0 2 1'></svg>\n```"), request())
        self.assertTrue(result["ok"])
        self.assertEqual(result["svg"], "<svg viewBox='0 0 2 1'></svg>")
        self.assertAlmostEqual(result["usage"]["cost_usd"], (1500 * 4 + 3000 * 20) / 1e6)

    def test_incomplete_svg_is_returned_for_a_correction(self):
        result = il.interpret(message("<svg><rect"), request())
        self.assertEqual(result["svg"], "<svg><rect")

    def test_style_reply(self):
        result = il.interpret(message(json.dumps(STYLE)), request("style"))
        self.assertEqual(result["style"]["name"], "Dusk")
        with self.assertRaises(il.gs.Failure) as e:
            il.interpret(message("not json"), request("style"))
        self.assertEqual(e.exception.kind, "bad_reply")

    def test_refusal_and_max_tokens_keep_usage(self):
        refusal = message("", stop="refusal")
        refusal["stop_details"] = {"category": "cyber"}
        with self.assertRaises(il.gs.Failure) as e:
            il.interpret(refusal, request())
        self.assertEqual(e.exception.kind, "refusal")
        self.assertGreater(e.exception.usage["cost_usd"], 0)
        with self.assertRaises(il.gs.Failure) as e:
            il.interpret(message("<svg", stop="max_tokens"), request())
        self.assertEqual(e.exception.kind, "max_tokens")


class MainProgram(unittest.TestCase):
    def test_scene_success(self):
        client = FakeClient(message('<svg viewBox="0 0 1920 1080"><rect/></svg>'))
        code, result = run_main(request(), client)
        self.assertEqual(code, 0)
        self.assertEqual(result["kind"], "scene")
        self.assertTrue(result["svg"].startswith("<svg"))
        self.assertEqual(client.calls[0]["model"], "claude-opus-5-5")

    def test_sonnet_is_priced_as_sonnet(self):
        client = FakeClient(message("<svg></svg>", model="claude-sonnet-5-5"))
        _, result = run_main(request(model="claude-sonnet-5-5"), client)
        self.assertAlmostEqual(result["usage"]["cost_usd"], (1500 * 2 + 3000 * 10) / 1e6)

    def test_missing_key_fails_before_any_call(self):
        client = FakeClient(message("<svg></svg>"))
        code, result = run_main(request(), client, env_key=None)
        self.assertEqual(code, 1)
        self.assertEqual(result["error"]["kind"], "no_api_key")
        self.assertEqual(client.calls, [])

    def test_bad_requests(self):
        for bad in (
            request(kind="poster"),
            request(width=10),
            request(effort="extreme"),
            request(style=None),
            request("style", scenes=[]),
        ):
            code, result = run_main(bad, FakeClient(message("x")))
            self.assertEqual(code, 1, bad)
            self.assertEqual(result["error"]["kind"], "usage", bad)

    def test_output_never_contains_the_key(self):
        client = FakeClient(message("<svg></svg>"))
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "req.json")
            rec = os.path.join(d, "rec.json")
            with open(path, "w") as f:
                json.dump(request(), f)
            out = io.StringIO()
            err = io.StringIO()
            with mock.patch.dict(os.environ, {"ANTHROPIC_API_KEY": FAKE_KEY}, clear=True), \
                    mock.patch("sys.stderr", err):
                il.main(["--request", path, "--record", rec], lambda t: client, out)
            with open(rec) as f:
                recorded = f.read()
        for text in (out.getvalue(), err.getvalue(), recorded):
            self.assertNotIn(FAKE_KEY, text)


if __name__ == "__main__":
    unittest.main()
