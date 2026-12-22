#!/usr/bin/env python3
"""Another AI than Claude for every Vimmer AI feature, over the "OpenAI-compatible" chat API
(POST <base>/chat/completions) that OpenAI, Gemini, DeepSeek, Qwen, OpenRouter, Ollama and most
others offer.

It is on when VIMMER_AI_BASE_URL is set. Then VIMMER_AI_MODEL is the model for every request
(whatever Claude model the caller named) and VIMMER_AI_API_KEY the key (none: no Authorization
header, e.g. a local Ollama). generate_storyboard.make_client / call_api, which all helpers go
through, use the client here instead of the anthropic SDK; it takes the same request and returns
the same kind of message, so the helpers do not know the difference.

Services differ in what they accept, so a refused request (400 / 422) is asked again without the
part it refused: the JSON schema (the schema is also in the prompt), the output limit, the usage
report. The reply is checked by the caller either way.

    openai_compat.py --check    one tiny request with the configured model
    openai_compat.py --models   the model names the service lists

Both print one JSON object. The key is never printed.
"""

import json
import os
import re
import sys
import time

ENV_BASE_URL = "VIMMER_AI_BASE_URL"
ENV_MODEL = "VIMMER_AI_MODEL"
ENV_KEY = "VIMMER_AI_API_KEY"

FORMATS = ("json_schema", "json_object", None)
RETRY_STATUS = (408, 429, 500, 502, 503, 504, 529)
MAX_RETRIES = 2


class CompatError(Exception):
    """A failed request: `kind` is one of the helpers' failure kinds."""

    def __init__(self, kind, message):
        super().__init__(message)
        self.kind = kind
        self.message = message


def _env(name):
    return os.environ.get(name, "").strip()


def active():
    return bool(_env(ENV_BASE_URL))


def _content(blocks):
    """Anthropic content (a string or blocks) as OpenAI content."""
    if isinstance(blocks, str):
        return blocks
    parts = []
    for b in blocks or []:
        if b.get("type") == "text":
            parts.append({"type": "text", "text": b.get("text", "")})
        elif b.get("type") == "image":
            src = b.get("source") or {}
            url = src.get("url") or f"data:{src.get('media_type', 'image/jpeg')};base64,{src.get('data', '')}"
            parts.append({"type": "image_url", "image_url": {"url": url}})
        elif b.get("type") not in ("thinking", "redacted_thinking"):
            raise CompatError("bad_request", f"cannot send a {b.get('type')} block to this AI service")
    if all(p["type"] == "text" for p in parts):
        # Plain text: some services take only a string.
        return "\n\n".join(p["text"] for p in parts)
    return parts


def schema_of(params):
    fmt = (params.get("output_config") or {}).get("format") or {}
    return fmt.get("schema") if fmt.get("type") == "json_schema" else None


def build_body(params, model, fmt, limit_name, limit, usage):
    """The chat/completions body for an Anthropic Messages request."""
    system = _content(params.get("system") or "")
    schema = schema_of(params)
    if schema is not None:
        system += (
            "\n\nReply with one JSON object only: no explanation, no Markdown fence. "
            "It must match this JSON schema:\n" + json.dumps(schema, ensure_ascii=False)
        )
    messages = [{"role": "system", "content": system}] if system else []
    messages += [{"role": m["role"], "content": _content(m["content"])} for m in params["messages"]]
    body = {"model": model, "messages": messages, "stream": True}
    if usage:
        body["stream_options"] = {"include_usage": True}
    if limit_name and limit:
        body[limit_name] = limit
    if schema is not None and fmt == "json_schema":
        body["response_format"] = {
            "type": "json_schema",
            "json_schema": {"name": "reply", "schema": schema, "strict": False},
        }
    elif schema is not None and fmt == "json_object":
        body["response_format"] = {"type": "json_object"}
    return body


def clean_text(text, is_json):
    """The reply without a model's written-out thinking and, for JSON, without a code fence."""
    text = re.sub(r"^\s*<think>.*?</think>", "", text, flags=re.S).strip()
    if is_json:
        fenced = re.search(r"```(?:json)?\s*\n(.*?)\n?\s*```", text, flags=re.S)
        if fenced and not text.startswith("{"):
            text = fenced.group(1).strip()
        if not text.startswith("{") and "{" in text and text.rstrip().endswith("}"):
            text = text[text.index("{"):]
    return text


def _error_text(raw):
    """The service's own words from an error reply, short."""
    try:
        data = json.loads(raw)
        if isinstance(data, list) and data:
            data = data[0]
        err = data.get("error", data) if isinstance(data, dict) else data
        if isinstance(err, dict):
            err = err.get("message") or err.get("msg") or json.dumps(err, ensure_ascii=False)
        raw = str(err)
    except ValueError:
        pass
    return " ".join(raw.split())[:400]


def _smaller_limit(text, limit):
    """The largest output limit a refusal names that is below `limit`, or None."""
    numbers = [int(n.replace(",", "")) for n in re.findall(r"\d[\d,]*\d", text)]
    return max((n for n in numbers if 1024 <= n < limit), default=None)


class Client:
    """One service, from the environment."""

    def __init__(self, timeout_secs, transport=None, sleep=time.sleep):
        # Comes with the anthropic SDK: httpx2 since 2.x, httpx before.
        try:
            import httpx2 as httpx
        except ImportError:
            import httpx

        self.httpx = httpx
        self.base = _env(ENV_BASE_URL).rstrip("/")
        self.model = _env(ENV_MODEL)
        self.key = _env(ENV_KEY)
        self.sleep = sleep
        headers = {"Authorization": f"Bearer {self.key}"} if self.key else {}
        # Redirects are not followed: the key goes to the configured address only.
        self.http = httpx.Client(
            timeout=httpx.Timeout(timeout_secs, connect=20.0), headers=headers, transport=transport
        )
        self.host = httpx.URL(self.base).host

    def _scrub(self, text):
        return text.replace(self.key, "[api key removed]") if len(self.key) >= 8 else text

    def _failure(self, status, text):
        text = self._scrub(text)
        kinds = {
            400: ("bad_request", "bad request"),
            401: ("auth", "the API key was rejected"),
            402: ("api_error", "the account has no credit"),
            403: ("permission", "permission denied"),
            404: ("not_found", "not found, check the address and the model name"),
            422: ("bad_request", "bad request"),
            429: ("rate_limit", "rate limited or out of credit"),
        }
        kind, what = kinds.get(status, ("api_error", "API error"))
        return CompatError(kind, f"{self.host}: {what} ({status}): {text}")

    def _send(self, body):
        """One request with retries. Returns (status, error text) or (200, message parts)."""
        for attempt in range(MAX_RETRIES + 1):
            try:
                with self.http.stream("POST", f"{self.base}/chat/completions", json=body) as r:
                    if r.status_code == 200:
                        return 200, self._read(r)
                    r.read()
                    status, text = r.status_code, _error_text(r.text)
                    wait = r.headers.get("retry-after", "")
            except self.httpx.TimeoutException:
                raise CompatError("timeout", f"the request to {self.host} timed out")
            except (self.httpx.HTTPError, self.httpx.InvalidURL) as e:
                raise CompatError("connection", self._scrub(f"could not reach {self.host or self.base}: {type(e).__name__}: {e}"))
            if status not in RETRY_STATUS or attempt == MAX_RETRIES:
                return status, text
            self.sleep(min(float(wait), 60.0) if re.fullmatch(r"\d+(\.\d+)?", wait) else 2.0 * 2**attempt)
        raise AssertionError("unreachable")

    def _read(self, response):
        """Text, finish reason, usage and model of a reply, streamed or whole."""
        out = {"text": "", "finish": None, "usage": {}, "model": None, "refusal": ""}
        done = False

        def take(data):
            if data.get("error"):
                raise CompatError("api_error", self._scrub(f"{self.host}: {_error_text(json.dumps(data))}"))
            out["model"] = data.get("model") or out["model"]
            out["usage"] = data.get("usage") or out["usage"]
            for choice in (data.get("choices") or [])[:1]:
                part = choice.get("delta") or choice.get("message") or {}
                out["text"] += part.get("content") or ""
                out["refusal"] += part.get("refusal") or ""
                out["finish"] = choice.get("finish_reason") or out["finish"]

        if "event-stream" not in response.headers.get("content-type", ""):
            raw = response.read().decode("utf-8", "replace")
            if not raw.lstrip().startswith("data:"):
                try:
                    take(json.loads(raw))
                except (ValueError, AttributeError):
                    raise CompatError("api_error", f"{self.host} did not answer like an OpenAI-compatible service; check the address")
                return out
            lines = raw.splitlines()
        else:
            lines = response.iter_lines()
        for line in lines:
            if not line.startswith("data:"):
                continue
            data = line[5:].strip()
            if data == "[DONE]":
                done = True
                break
            try:
                chunk = json.loads(data)
            except ValueError:
                raise CompatError("api_error", f"{self.host} sent a reply that is not JSON")
            take(chunk)
        if not done and not out["finish"]:
            raise CompatError("connection", f"the reply from {self.host} was cut off")
        return out

    def complete(self, params):
        """An Anthropic Messages request answered by this service, as an Anthropic message."""
        if not self.model:
            raise CompatError("bad_request", "no AI model is chosen; set one in Preferences")
        has_schema = schema_of(params) is not None
        fmt = 0 if has_schema else len(FORMATS) - 1
        limit_name, limit, usage = "max_tokens", params.get("max_tokens"), True
        # Every refusal takes something away, so this ends.
        for _ in range(12):
            status, got = self._send(build_body(params, self.model, FORMATS[fmt], limit_name, limit, usage))
            if status == 200:
                return self._message(got, has_schema)
            low = got.lower()
            if status not in (400, 422):
                raise self._failure(status, got)
            if limit_name == "max_tokens" and "max_completion_tokens" in low:
                limit_name = "max_completion_tokens"
            elif limit_name and re.search(r"max_(completion_|new_|output_)?tokens|output tokens", low):
                limit = _smaller_limit(got, limit)
                limit_name = limit_name if limit else None
            elif usage and "stream_options" in low:
                usage = False
            elif FORMATS[fmt] and re.search(r"response_format|json|schema|format", low):
                fmt += 1
            else:
                raise self._failure(status, got)
        raise self._failure(status, got)

    def _message(self, got, is_json):
        finish = got["finish"]
        stop = {"length": "max_tokens", "content_filter": "refusal"}.get(finish, "end_turn")
        if got["refusal"] and not got["text"]:
            stop = "refusal"
        usage = got["usage"]
        prompt = usage.get("prompt_tokens") or 0
        cached = min((usage.get("prompt_tokens_details") or {}).get("cached_tokens") or 0, prompt)
        return {
            "type": "message",
            "role": "assistant",
            "model": got["model"] or self.model,
            "stop_reason": stop,
            "stop_details": {"category": "declined", "explanation": got["refusal"] or None} if stop == "refusal" else None,
            "content": [{"type": "text", "text": clean_text(got["text"], is_json)}],
            "usage": {
                "input_tokens": prompt - cached,
                "output_tokens": usage.get("completion_tokens") or 0,
                "cache_read_input_tokens": cached,
                "cache_creation_input_tokens": 0,
            },
        }

    def models(self):
        try:
            r = self.http.get(f"{self.base}/models")
        except self.httpx.TimeoutException:
            raise CompatError("timeout", f"the request to {self.host} timed out")
        except (self.httpx.HTTPError, self.httpx.InvalidURL) as e:
            raise CompatError("connection", self._scrub(f"could not reach {self.host or self.base}: {type(e).__name__}: {e}"))
        if r.status_code != 200:
            raise self._failure(r.status_code, _error_text(r.text))
        try:
            names = [str(m["id"]) for m in r.json().get("data") or []]
        except (ValueError, KeyError, TypeError, AttributeError):
            raise CompatError("api_error", f"{self.host} did not answer like an OpenAI-compatible service; check the address")
        # Gemini lists "models/gemini-…"; requests take the name without the prefix.
        return sorted({n.removeprefix("models/") for n in names})


def main(argv=None, out=None, client_factory=Client):
    argv = sys.argv[1:] if argv is None else argv
    out = out or sys.stdout
    try:
        if not active():
            raise CompatError("usage", f"{ENV_BASE_URL} is not set")
        try:
            client = client_factory(60.0)
        except ImportError:
            raise CompatError("sdk_missing", "the AI helper's Python packages are not installed; run rust-core/crates/vimmer-storyboard/scripts/install_llm.sh")
        if argv == ["--models"]:
            result = {"ok": True, "models": client.models()}
        elif argv == ["--check"]:
            reply = client.complete(
                {
                    "max_tokens": 2000,
                    "messages": [{"role": "user", "content": 'Set "ready" to true.'}],
                    "output_config": {
                        "format": {
                            "type": "json_schema",
                            "schema": {
                                "type": "object",
                                "properties": {"ready": {"type": "boolean"}},
                                "required": ["ready"],
                                "additionalProperties": False,
                            },
                        }
                    },
                }
            )
            text = reply["content"][0]["text"]
            try:
                good = isinstance(json.loads(text), dict)
            except ValueError:
                good = False
            if not good:
                raise CompatError("no_text", f"{reply['model']} answered, but not with the JSON Vimmer needs; try another model")
            result = {"ok": True, "model": reply["model"]}
        else:
            raise CompatError("usage", "--check or --models")
    except CompatError as e:
        result = {"ok": False, "error": {"kind": e.kind, "message": e.message}}
    out.write(json.dumps(result, ensure_ascii=False) + "\n")
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
