// P3 接口地址偏好 (docs/P3-接口地址偏好-报告.md): the words for both values of the preference — the
// preferences status line and notes, the analysis and cut-from-media confirmations, the assistant's
// failure hints — and the mocked shell's report. Reports carry presence only; no key value exists here.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./support/tsx.mjs";
import {
  DEFAULT_ENDPOINT_MODE, ENDPOINT_MODES, endpointNotes, endpointStatusText, keyFormatHint, type EndpointReport,
} from "../editor/src/endpoint.ts";
import type { EditFailure } from "../editor/src/assistant.ts";
import type { UnderstandingEstimate } from "../editor/src/studio/types.ts";
// After the resolver hooks: these import extension-less modules.
const { confirmFacts, destinationText } = await import("../editor/src/studio/assetInsight.ts");
const { failureHint } = await import("../editor/src/assistant.ts");
const cf = await import("../editor/src/cutFromMedia.ts");
const { fakeCutEstimate } = await import("../editor/src/studio/fakeCut.ts");

const anthropic = (extra: Partial<EndpointReport> = {}): EndpointReport => ({
  mode: "anthropic", custom: false, endpoint: null, malformed: false, baseUrlOrigin: "default",
  credentialVar: "ANTHROPIC_API_KEY", credentialPresent: true, credentialOrigin: "environment", apiKeyPresent: true,
  shellOnly: [], ignored: [], note: null, keyLooksWrong: false, ...extra,
});
const ignoring = anthropic({
  ignored: ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN"],
  note: "ANTHROPIC_BASE_URL (localhost:11434) and ANTHROPIC_AUTH_TOKEN from the environment are ignored; requests go to the official Anthropic endpoint (api.anthropic.com) using ANTHROPIC_API_KEY.",
});
const environment: EndpointReport = {
  mode: "environment", custom: true, endpoint: "localhost:11434", malformed: false, baseUrlOrigin: "environment",
  credentialVar: "ANTHROPIC_AUTH_TOKEN", credentialPresent: true, credentialOrigin: "environment", apiKeyPresent: true,
  shellOnly: [], ignored: [], note: null, keyLooksWrong: false,
};
const fail = (kind: string): EditFailure => ({ ok: false, error: { kind, message: "x" } } as EditFailure);

test("the preference offers anthropic (default) and environment, each with one line", () => {
  assert.equal(DEFAULT_ENDPOINT_MODE, "anthropic");
  assert.deepEqual(ENDPOINT_MODES.map((m) => m.value), ["anthropic", "environment"]);
  for (const m of ENDPOINT_MODES) assert.ok(m.hint.length > 0 && !m.hint.includes("\n"), m.value);
  assert.match(ENDPOINT_MODES[0].hint, /api\.anthropic\.com/);
});

test("status line and notes, in both modes", () => {
  const a = endpointStatusText(ignoring, "environment variable $ANTHROPIC_API_KEY");
  assert.match(a, /^Endpoint: Anthropic official \(api\.anthropic\.com\) · Credential: Found/);
  assert.deepEqual(endpointNotes(ignoring), [ignoring.note]);
  assert.match(endpointNotes(ignoring)[0], /ANTHROPIC_BASE_URL \(localhost:11434\) and ANTHROPIC_AUTH_TOKEN from the environment are ignored/);
  assert.deepEqual(endpointNotes(anthropic()), []);
  assert.match(endpointStatusText(anthropic({ credentialPresent: false, apiKeyPresent: false }), "default"), /ANTHROPIC_API_KEY not found/);

  const wrong = anthropic({ keyLooksWrong: true });
  assert.match(endpointStatusText(wrong, "x"), /does not look like an Anthropic key/);
  assert.deepEqual(endpointNotes(wrong), [keyFormatHint(wrong)]);
  assert.match(keyFormatHint(wrong), /^ANTHROPIC_API_KEY does not look like an Anthropic key \(Anthropic keys start with sk-ant-\)/);

  assert.match(endpointStatusText(environment, "x"), /^Endpoint: Custom address localhost:11434 \(from ANTHROPIC_BASE_URL\) · Credential: Found \(ANTHROPIC_AUTH_TOKEN\)/);
  assert.deepEqual(endpointNotes(environment), []);
  // An older shell's report (no mode): the old wording.
  const { mode: _m, ...old } = anthropic();
  assert.equal(endpointStatusText({ ...old, custom: false } as EndpointReport, "environment variable"), "Found (environment variable; not stored here)");
});

test("the analysis and cut confirmations name the destination in both modes", () => {
  assert.equal(destinationText(ignoring), "the Anthropic endpoint");
  assert.equal(destinationText(null), "the Anthropic endpoint");
  assert.equal(destinationText(environment), "the endpoint you configured, localhost:11434 (from ANTHROPIC_BASE_URL; not official Anthropic)");
  const e: UnderstandingEstimate = { model: "claude-haiku-5-5", items: [{ id: "m_1", images: 1, inputTokens: 10, transcript: false }], totalUsd: 0.001, skipped: [], problem: null } as unknown as UnderstandingEstimate;
  assert.match(confirmFacts({ ...e, endpoint: ignoring }, {}).statement, /to the Anthropic endpoint \(Claude Haiku 5\.5\)/);
  assert.match(confirmFacts({ ...e, endpoint: environment }, {}).statement, /to the endpoint you configured, localhost:11434/);
  const args = { intent: "回顾", ids: null, targetSeconds: null, orientation: null, model: "claude-sonnet-5-5" as const };
  assert.match(cf.confirmStatement(fakeCutEstimate([], args, false, ignoring)), /to the Anthropic endpoint \(Claude Sonnet 5\.5\)/);
  assert.match(cf.confirmStatement(fakeCutEstimate([], args, false, environment)), /to the endpoint you configured, localhost:11434/);
});

test("the assistant's failure hints follow the mode", () => {
  // anthropic: an auth token in the environment is not used; a key without sk-ant- is called out.
  assert.match(failureHint(fail("no_api_key"), ignoring)!, /Requests go to the Anthropic endpoint and need ANTHROPIC_API_KEY; ANTHROPIC_AUTH_TOKEN from the environment is not used/);
  assert.match(failureHint(fail("no_api_key"), anthropic())!, /^Set ANTHROPIC_API_KEY in ~\/\.zshrc/);
  assert.match(failureHint(fail("auth"), anthropic({ keyLooksWrong: true }))!, /does not look like an Anthropic key \(those start with sk-ant-\)/);
  assert.equal(failureHint(fail("auth"), anthropic()), "Check ANTHROPIC_API_KEY in ~/.zshrc: Claude did not accept it.");
  assert.equal(failureHint(fail("connection"), ignoring), null);
  // environment with a custom address: the address and the credential variable.
  for (const kind of ["no_api_key", "auth", "connection"]) {
    assert.match(failureHint(fail(kind), environment)!, /^Using a custom endpoint localhost:11434 \(ANTHROPIC_BASE_URL\) with credential ANTHROPIC_AUTH_TOKEN/);
  }
});
