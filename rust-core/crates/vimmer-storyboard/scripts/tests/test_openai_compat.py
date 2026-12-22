"""Tests for openai_compat.py against a small HTTP server on this machine that is as picky as real
services are. No outside network."""

import io
import json
import os
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import edit_timeline as et  # noqa: E402
import generate_storyboard as gs  # noqa: E402
import openai_compat as oc  # noqa: E402

KEY = "fake-key-for-the-test"
SCHEMA = {"type": "object", "properties": {"a": {"type": "integer"}}}


def params(schema=True, **extra):
    p = {
        "model": "claude-opus-5-5",
        "max_tokens": 32000,
        "system": [{"type": "text", "text": "Be brief.", "cache_control": {"type": "ephemeral"}}],
        "messages": [{"role": "user", "content": "hi"}],
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": "low"},
    }
    if schema:
        p["output_config"]["format"] = {"type": "json_schema", "schema": SCHEMA}
    p.update(extra)
    return p


class Service:
    """`rules(body)` returns None (answer) or (status, message)."""

    def __init__(self, text='{"a": 1}', rules=None, finish="stop", stream=True, cut=False):
        self.seen, self.auth, self.gets = [], [], 0
        service = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def reply(self, status, body, kind="application/json", **headers):
                raw = body.encode()
                self.send_response(status)
                self.send_header("content-type", kind)
                self.send_header("content-length", str(len(raw)))
                for k, v in headers.items():
                    self.send_header(k.replace("_", "-"), v)
                self.end_headers()
                self.wfile.write(raw)

            def do_GET(self):
                self.reply(200, json.dumps({"data": [{"id": "models/b"}, {"id": "a"}]}))

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["content-length"])))
                service.seen.append(body)
                service.auth.append(self.headers.get("authorization"))
                bad = rules(body) if rules else None
                if bad:
                    return self.reply(bad[0], json.dumps({"error": {"message": bad[1]}}), **(bad[2] if len(bad) > 2 else {}))
                usage = {"prompt_tokens": 50, "completion_tokens": 7, "prompt_tokens_details": {"cached_tokens": 20}}
                if not stream:
                    return self.reply(200, json.dumps({"model": "m-1", "choices": [{"message": {"content": text}, "finish_reason": finish}], "usage": usage}))
                chunks = [{"model": "m-1", "choices": [{"delta": {"content": c}}]} for c in text]
                chunks.insert(0, {"choices": [{"delta": {"reasoning_content": "hmm", "content": None}}]})
                if not cut:
                    chunks += [{"choices": [{"delta": {}, "finish_reason": finish}]}, {"choices": [], "usage": usage}]
                out = "".join(f"data: {json.dumps(c)}\n\n" for c in chunks) + ("" if cut else "data: [DONE]\n\n")
                self.reply(200, out, "text/event-stream")

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"

    def __enter__(self):
        env = {oc.ENV_BASE_URL: self.url + "/", oc.ENV_MODEL: "my-model", oc.ENV_KEY: KEY, "ANTHROPIC_API_KEY": "", "NO_PROXY": "*"}
        self.env = mock.patch.dict(os.environ, env)
        self.env.start()
        return self

    def __exit__(self, *a):
        self.env.stop()
        self.server.shutdown()
        self.server.server_close()


class CompatTest(unittest.TestCase):
    def ask(self, p=None):
        self.waits = []
        client = gs.make_client(10)
        client.sleep = self.waits.append
        return gs.call_api(client, p or params())

    def test_a_request_is_translated_and_the_reply_reads_like_claudes(self):
        with Service() as s:
            got = self.ask()
            result = gs.interpret(got, "claude-opus-5-5")
        body = s.seen[0]
        self.assertEqual(body["model"], "my-model")
        self.assertEqual(s.auth, [f"Bearer {KEY}"])
        self.assertEqual(body["messages"][0]["role"], "system")
        self.assertIn('"properties"', body["messages"][0]["content"])
        self.assertEqual(body["messages"][1], {"role": "user", "content": "hi"})
        self.assertNotIn("thinking", body)
        self.assertEqual((result["storyboard_json"], result["model"]), ('{"a": 1}', "m-1"))
        self.assertEqual(result["warnings"], [])
        u = result["usage"]
        self.assertEqual((u["input_tokens"], u["cache_read_input_tokens"], u["output_tokens"], u["cost_usd"]), (30, 20, 7, 0.0))

    def test_what_a_service_refuses_is_left_out(self):
        def rules(b):
            if "max_tokens" in b:
                return 400, "Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead."
            if b.get("max_completion_tokens", 0) > 8192:
                return 400, "Invalid max_completion_tokens value, the valid range is [1, 8,192]"
            if "stream_options" in b:
                return 400, "unknown field stream_options"
            if (b.get("response_format") or {}).get("type") == "json_schema":
                return 422, "This response_format type is unavailable now"

        with Service(rules=rules) as s:
            self.assertEqual(self.ask()["content"][0]["text"], '{"a": 1}')
        self.assertEqual(s.seen[-1]["max_completion_tokens"], 8192)
        self.assertEqual(s.seen[-1]["response_format"], {"type": "json_object"})
        self.assertNotIn("stream_options", s.seen[-1])

    def test_a_refusal_that_cannot_be_worked_around_ends(self):
        with Service(rules=lambda b: (400, f"max_tokens json schema stream_options: no, {KEY}")) as s:
            with self.assertRaises(gs.Failure) as e:
                self.ask()
        self.assertEqual(e.exception.kind, "bad_request")
        self.assertNotIn(KEY, e.exception.message)
        self.assertLess(len(s.seen), 8)

    def test_failures_have_the_helpers_kinds(self):
        for status, kind, calls in [(401, "auth", 1), (404, "not_found", 1), (429, "rate_limit", 3), (500, "api_error", 3)]:
            with Service(rules=lambda b: (status, "no", {"retry_after": "1"})) as s, self.subTest(status):
                with self.assertRaises(gs.Failure) as e:
                    self.ask()
                self.assertEqual(e.exception.kind, kind)
                self.assertEqual((len(s.seen), self.waits), (calls, [1.0] * (calls - 1)))

    def test_fences_thinking_whole_replies_and_stop_reasons(self):
        for text in ['```json\n{"a": 1}\n```', '<think>{x}</think>\n{"a": 1}', 'Here it is:\n```\n{"a": 1}\n```', 'Sure: {"a": 1}']:
            for stream in (True, False):
                with Service(text=text, stream=stream), self.subTest(text, stream=stream):
                    self.assertEqual(json.loads(self.ask()["content"][0]["text"]), {"a": 1})
        with Service(finish="length"):
            self.assertEqual(self.ask()["stop_reason"], "max_tokens")
        with Service(finish="content_filter"):
            with self.assertRaises(gs.Failure) as e:
                gs.interpret(self.ask(), "x")
            self.assertEqual(e.exception.kind, "refusal")
        with Service(cut=True):
            with self.assertRaises(gs.Failure) as e:
                self.ask()
            self.assertEqual(e.exception.kind, "connection")

    def test_pictures_are_sent_as_data_urls(self):
        image = {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}}
        with Service() as s:
            self.ask(params(messages=[{"role": "user", "content": [{"type": "text", "text": "see"}, image]}]))
        self.assertEqual(s.seen[0]["messages"][1]["content"][1]["image_url"]["url"], "data:image/png;base64,QUJD")

    def test_a_whole_helper_runs_without_an_anthropic_key(self):
        from test_edit_timeline import PROMPT, REPLY, request

        with Service(text=json.dumps(REPLY)) as s:
            got = et.run(request(), PROMPT)
        self.assertTrue(got["ok"])
        self.assertEqual((s.seen[0]["model"], got["model"]), ("my-model", "m-1"))

    def test_check_and_models(self):
        def run(arg):
            out = io.StringIO()
            code = oc.main([arg], out)
            return code, json.loads(out.getvalue())

        with Service(text='{"ready": true}'):
            self.assertEqual(run("--check"), (0, {"ok": True, "model": "m-1"}))
            self.assertEqual(run("--models"), (0, {"ok": True, "models": ["a", "b"]}))
        with Service(text="I am ready"):
            code, got = run("--check")
            self.assertEqual((code, got["error"]["kind"]), (1, "no_text"))

    def test_off_by_default(self):
        with mock.patch.dict(os.environ, {oc.ENV_BASE_URL: "", "ANTHROPIC_API_KEY": ""}):
            self.assertFalse(oc.active())
            with self.assertRaises(gs.Failure) as e:
                gs.require_key()
            self.assertEqual(e.exception.kind, "no_api_key")


if __name__ == "__main__":
    unittest.main()
