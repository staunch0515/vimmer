"""Tests for edit_timeline.py. No network: API replies are hand-made message dicts.

    ~/.local/share/vimmer/llm-venv/bin/python -m unittest discover -s \
        rust-core/crates/vimmer-storyboard/scripts/tests -v
"""

import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import edit_timeline as et  # noqa: E402
from test_generate_storyboard import FakeClient  # noqa: E402

# Not shaped like a real key on purpose.
TEST_KEY = "test-key-not-real"
PROMPT = os.path.join(os.path.dirname(HERE), "..", "prompts", "edit.md")
EXAMPLE = os.path.join(os.path.dirname(HERE), "..", "examples", "zh-xian.timeline.json")

REPLY = {
    "status": "edited",
    "explanation": "第二段缩短到 3 秒。",
    "patch": [{"op": "replace", "path": "/scenes/1/duration_ms", "from": "", "value_json": "3000"}],
}


def message(text, model="claude-opus-5-5", stop="end_turn"):
    return {
        "model": model,
        "stop_reason": stop,
        "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}],
        "usage": {
            "input_tokens": 300,
            "output_tokens": 200,
            "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": 2500,
        },
    }


def timeline():
    with open(EXAMPLE, encoding="utf-8") as f:
        return json.load(f)


def request(**extra):
    req = {
        "timeline": timeline(),
        "instruction": "第二段节奏快一点",
        "scene_id": None,
        "assets": ["assets/sample.png", "assets/design.png"],
        "model": "claude-opus-5-5",
        "effort": "low",
    }
    req.update(extra)
    return req


def run_main(req, client, env_key=TEST_KEY, record=None):
    out = io.StringIO()
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "req.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(req, f, ensure_ascii=False)
        argv = ["--request", path, "--prompt-file", PROMPT]
        if record:
            argv += ["--record", os.path.join(d, record)]
        env = {"ANTHROPIC_API_KEY": env_key} if env_key else {}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch("sys.stderr", io.StringIO()):
            code = et.main(argv, client_factory=lambda timeout: client, out=out)
        recorded = None
        if record:
            with open(os.path.join(d, record), encoding="utf-8") as f:
                recorded = json.load(f)
    return code, json.loads(out.getvalue()), recorded


class EditHelperTest(unittest.TestCase):
    def test_ok_reply_is_passed_through_with_usage_and_cost(self):
        client = FakeClient(message(json.dumps(REPLY, ensure_ascii=False)))
        code, result, recorded = run_main(request(), client, record="r.json")
        self.assertEqual(code, 0)
        self.assertTrue(result["ok"])
        self.assertEqual(json.loads(result["reply_json"]), REPLY)
        self.assertNotIn("storyboard_json", result)
        # 300 in * 4 + 2500 cache read * 0.2 + 200 out * 20, per million.
        self.assertAlmostEqual(result["usage"]["cost_usd"], (1200 + 500 + 4000) / 1e6, places=7)
        self.assertEqual(recorded["model"], "claude-opus-5-5")

    def test_request_shape(self):
        client = FakeClient(message(json.dumps(REPLY)))
        run_main(request(scene_id="scene-02"), client)
        params = client.calls[0]
        self.assertEqual(params["model"], "claude-opus-5-5")
        self.assertEqual(params["thinking"], {"type": "adaptive"})
        self.assertEqual(params["output_config"]["effort"], "low")
        self.assertEqual(params["output_config"]["format"]["schema"], et.EDIT_SCHEMA)
        self.assertEqual(params["fallbacks"], "default")
        system = params["system"]
        self.assertEqual(system[0]["cache_control"], {"type": "ephemeral"})
        self.assertNotIn("# Timeline editing prompt", system[0]["text"])
        self.assertIn("JSON Patch", system[0]["text"])
        user = params["messages"][0]["content"]
        self.assertIn("Selected scene: scene-02", user)
        self.assertIn("2. id=scene-02 path=/scenes/1", user)
        self.assertIn("- assets/design.png", user)
        self.assertIn("<instruction>\n第二段节奏快一点\n</instruction>", user)
        self.assertIn('"id": "scene-01"', user)

    def test_assets_show_project_files_first_with_kind_length_and_size(self):
        req = request(assets=[
            {"path": "assets/clip1.mp4", "kind": "video", "origin": "project",
             "duration_ms": 12400, "width": 1080, "height": 1920},
            {"path": "assets/voice.wav", "kind": "audio", "origin": "project", "duration_ms": 3000},
            {"path": "assets/logo.png", "kind": "image", "origin": "project", "width": 512, "height": 256},
            {"path": "assets/broken.mov", "kind": "video", "origin": "project"},
            {"path": "assets/sfx/pop.wav", "kind": "audio", "origin": "library"},
            "assets/old-style.png",
        ])
        user = et.build_user_message(req)
        self.assertIn("- assets/clip1.mp4 — video, 12.4 s, 1080×1920", user)
        self.assertIn("- assets/voice.wav — audio, 3.0 s", user)
        self.assertIn("- assets/logo.png — image, 512×256", user)
        self.assertIn("- assets/broken.mov — video\n", user)
        self.assertIn("- assets/sfx/pop.wav — audio\n", user)
        self.assertIn("- assets/old-style.png\n", user)
        project = user.index("Project files")
        library = user.index("Shared library files")
        self.assertLess(project, user.index("assets/clip1.mp4"))
        self.assertLess(user.index("assets/broken.mov"), library)
        self.assertLess(library, user.index("assets/sfx/pop.wav"))

    def test_project_files_with_ids_are_listed_by_id_with_name_path_and_size(self):
        req = request(assets=[
            {"path": "assets/clips/IMG_3103.mp4", "id": "m_3f9a1c2e", "bytes": 62970330,
             "kind": "video", "origin": "project", "duration_ms": 30327, "width": 1080, "height": 1920},
            {"path": "assets/voice.wav", "id": "m_00000002", "bytes": 4096, "kind": "audio",
             "origin": "project", "duration_ms": 3000},
            {"path": "assets/sfx/pop.wav", "kind": "audio", "origin": "library"},
        ])
        user = et.build_user_message(req)
        self.assertIn("name each by its `asset:` id", user)
        self.assertIn(
            "- asset:m_3f9a1c2e — IMG_3103.mp4 (assets/clips/IMG_3103.mp4), video, 30.3 s, 1080×1920, 60.1 MB", user)
        self.assertIn("- asset:m_00000002 — voice.wav (assets/voice.wav), audio, 3.0 s, 4 KB", user)
        self.assertIn("- assets/sfx/pop.wav — audio\n", user, "library files stay paths")

    def test_prompt_says_project_files_are_named_by_id_and_library_files_by_path(self):
        with open(PROMPT, encoding="utf-8") as f:
            text = f.read()
        self.assertIn("is written `asset:m_3f9a1c2e` (its id; it keeps working when the file is renamed)", text)
        self.assertIn("a shared library file by its path", text)

    def test_assets_without_a_project_keep_the_old_heading(self):
        user = et.build_user_message(request(assets=[{"path": "assets/a.png", "kind": "image", "origin": "library"}]))
        self.assertIn("Asset files available (use exactly these paths):\n- assets/a.png — image", user)
        self.assertNotIn("Project files", user)
        none = et.build_user_message(request(assets=[]))
        self.assertIn("Asset files available: only the paths already used in the timeline.", none)

    def test_prompt_tells_how_to_use_clip_lengths_and_project_files(self):
        with open(PROMPT, encoding="utf-8") as f:
            text = f.read()
        self.assertIn("prefer a project file over a library file", text)
        self.assertIn("compare the clip's length with the scene's `duration_ms`", text)

    def test_music_library_and_current_track_are_listed(self):
        req = {
            "timeline": {"resolution": {"width": 1920, "height": 1080}, "scenes": [],
                         "music": {"pick": {"mood": "calm"}}},
            "instruction": "换一首轻快点的音乐",
            "music_tracks": [
                {"id": "another-august", "title": "Another August",
                 "moods": ["calm", "reflective"], "energy": 0.2},
                {"id": "calm-drift", "title": "Calm Drift", "moods": ["calm", "ambient"],
                 "energy": 0.15, "placeholder": True},
                {"id": "overdrive", "moods": ["upbeat"], "energy": 0.8},
            ],
            "music_now": "another-august",
        }
        user = et.build_user_message(req)
        self.assertIn("Music library (for music.pick", user)
        self.assertIn('- another-august: moods calm, reflective; energy 0.2; "Another August"\n', user)
        self.assertIn(
            '- calm-drift: moods calm, ambient; energy 0.15; "Calm Drift"; synthesized placeholder,'
            " played only when no real track has the mood\n",
            user,
        )
        self.assertIn("- overdrive: moods upbeat; energy 0.8\n", user)
        self.assertIn("The music pick plays the track another-august now.", user)
        del req["music_tracks"], req["music_now"]
        self.assertNotIn("Music library", et.build_user_message(req))

    def test_scene_table_lists_layers_by_index(self):
        t = timeline()
        t["scenes"][1]["layers"] = [
            {"id": "logo", "kind": "icon", "src": "assets/icons/star.svg", "x": 0, "y": 0, "width": 0.1, "height": 0.1},
            {"id": "note", "kind": "text", "text": "hi", "x": 0, "y": 0, "width": 0.5},
        ]
        lines, _ = et.scene_table(t)
        self.assertIn("layers=[0:logo(icon),1:note(text)]", lines[1])
        self.assertNotIn("layers=", lines[0])

    def test_scene_table_shows_templates_and_brand(self):
        t = {"resolution": {"width": 1920, "height": 1080}, "brand": {"colors": {"primary": "#f00"}},
             "scenes": [{"id": "q", "duration_ms": 5000, "template": {"name": "quote", "params": {"quote": "Hi"}}}]}
        lines, _ = et.scene_table(t)
        self.assertIn('template=quote params={"quote": "Hi"}', lines[0])
        msg = et.build_user_message({"timeline": t, "instruction": "x"})
        self.assertIn("brand: yes.", msg)

    def test_scene_table_names_a_background_video(self):
        t = timeline()
        t["scenes"][0]["image"] = None
        t["scenes"][0]["video"] = {"src": "assets/clips/counter-6s.mp4", "speed": 2}
        lines, _ = et.scene_table(t)
        self.assertIn("video=assets/clips/counter-6s.mp4", lines[0])
        self.assertNotIn("video=", lines[1])

    def test_scene_table_shows_a_spoken_line_only_when_set(self):
        t = timeline()
        before, _ = et.scene_table(t)
        self.assertFalse(any("spoken=" in line for line in before))
        t["scenes"][1]["narration"] = {"voice": None, "text": "这是另一句台词。"}
        lines, _ = et.scene_table(t)
        self.assertIn('spoken="这是另一句台词。"', lines[1])
        self.assertEqual(lines[0], before[0])
        self.assertEqual(lines[1].split("  spoken=")[0], before[1])

    def test_scene_table_shows_a_text_layout_only_when_set(self):
        t = timeline()
        before, _ = et.scene_table(t)
        self.assertFalse(any("layout=" in line for line in before))
        t["scenes"][1]["text_layout"] = {"size": 120, "position": "top", "paging": "auto"}
        lines, _ = et.scene_table(t)
        self.assertIn('layout={"size":120,"position":"top","paging":"auto"}', lines[1])
        self.assertEqual(lines[0], before[0])

    def test_prompt_documents_text_layout(self):
        with open(PROMPT, encoding="utf-8") as f:
            prompt = f.read()
        for needle in ["`text_layout`", "字大一点", "标题放到上面", "这一幕的长文字分页显示", '"auto"', '"manual"',
                       "40..160", "Never write `text_pages`"]:
            self.assertIn(needle, prompt)

    def test_a_reply_that_sets_the_spoken_line_passes_through(self):
        reply = {
            "status": "edited",
            "explanation": "第二段的台词改了，屏幕文字不变。",
            "patch": [{"op": "add", "path": "/scenes/1/narration/text", "from": "",
                       "value_json": json.dumps("它已经有六百多年历史了。", ensure_ascii=False)}],
        }
        client = FakeClient(message(json.dumps(reply, ensure_ascii=False)))
        code, result, _ = run_main(request(instruction="第二段台词改成：它已经有六百多年历史了"), client)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(result["reply_json"]), reply)

    def test_prompt_documents_the_spoken_line(self):
        with open(PROMPT, encoding="utf-8") as f:
            prompt = f.read()
        self.assertIn("/scenes/i/narration/text", prompt)
        self.assertIn("台词", prompt)

    def test_prompt_documents_the_look(self):
        with open(PROMPT, encoding="utf-8") as f:
            prompt = f.read()
        for want in ["`look`", "加点雪花", "整体调成温暖色调", "film_grain", "tech_blue", "`auto`"]:
            self.assertIn(want, prompt)

    def test_scene_table_shows_a_look_only_when_set(self):
        t = timeline()
        before, _ = et.scene_table(t)
        self.assertFalse(any("look=" in line for line in before))
        t["scenes"][1]["look"] = {"overlays": [{"kind": "snow", "intensity": 0.6}]}
        lines, _ = et.scene_table(t)
        self.assertIn('look={"overlays":[{"kind":"snow","intensity":0.6}]}', lines[1])
        self.assertEqual(lines[0], before[0])

    def test_avatar_summary_only_when_set(self):
        t = timeline()
        self.assertEqual(et.avatar_summary(t), [])
        lines_before, _ = et.scene_table(t)
        t["brand"] = {"avatar": {"photo": "b.png"}}
        self.assertEqual(et.avatar_summary(t), ['Narrator avatar (数字人讲解人) at /brand/avatar: {"photo":"b.png"}'])
        t["avatar"] = {"photo": "me.png", "corner": "top_left"}
        self.assertEqual(
            et.avatar_summary(t), ['Narrator avatar (数字人讲解人) at /avatar: {"photo":"me.png","corner":"top_left"}']
        )
        t["scenes"][1]["avatar"] = {"enabled": False}
        lines, _ = et.scene_table(t)
        self.assertIn('avatar={"enabled":false}', lines[1])
        self.assertEqual(lines[0], lines_before[0])
        req = request()
        self.assertNotIn("Narrator avatar", str(et.build_user_message(req)))
        req["timeline"]["avatar"] = {"photo": "me.png"}
        self.assertIn("Narrator avatar (数字人讲解人) at /avatar", str(et.build_user_message(req)))

    def test_system_prompt_is_identical_across_requests(self):
        a, b = FakeClient(message("{}")), FakeClient(message("{}"))
        run_main(request(), a)
        run_main(request(instruction="switch to vertical", scene_id="scene-03"), b)
        self.assertEqual(a.calls[0]["system"], b.calls[0]["system"])

    def test_history_turns_carry_the_validator_error(self):
        client = FakeClient(message(json.dumps(REPLY)))
        hist = [{"assistant": '{"status":"edited"}', "feedback": "op 0 (add /x): `x` is not a field"}]
        run_main(request(history=hist), client)
        msgs = client.calls[0]["messages"]
        self.assertEqual([m["role"] for m in msgs], ["user", "assistant", "user"])
        self.assertIn("`x` is not a field", msgs[2]["content"])
        self.assertIn("original timeline", msgs[2]["content"])

    def test_without_a_conversation_the_messages_are_as_before_chats(self):
        # Recorded from main's script before chats existed; must stay byte for byte.
        with open(os.path.join(HERE, "fixtures", "messages_before_chat.json"), encoding="utf-8") as f:
            expected = json.load(f)["messages"]
        hist = [{"assistant": '{"status":"edited"}', "feedback": "op 0 (add /x): `x` is not a field"}]
        for extra in ({}, {"conversation": None}, {"conversation": {"turns": [], "dropped": 3}}):
            req = request(scene_id="scene-02", history=hist, **extra)
            self.assertEqual(et.build_messages(req), expected, extra)
        client = FakeClient(message(json.dumps(REPLY)))
        run_main(request(scene_id="scene-02", history=hist), client)
        self.assertEqual(client.calls[0]["messages"], expected)

    def test_a_conversation_goes_before_the_instruction_as_compact_text(self):
        conv = {
            "dropped": 2,
            "turns": [
                {"user": "加个转场", "status": "clarify", "reply": "要哪种转场？淡入还是擦除？", "changes": []},
                {"user": "淡入", "status": "edited", "reply": "第二段加了淡入。",
                 "changes": ["scene-02: transition_in none -> fade 500 ms"], "decision": "accepted"},
                {"user": "第三段慢一点", "status": "edited", "reply": "第三段延长到 5 秒。",
                 "changes": ["scene-03: duration 4000 -> 5000 ms"], "decision": "rejected"},
                {"user": "第四段也是", "status": "edited", "reply": "第四段延长。",
                 "changes": ["scene-04: duration 4000 -> 5000 ms"], "decision": "ignored"},
            ],
        }
        hist = [{"assistant": "{}", "feedback": "bad"}]
        client = FakeClient(message(json.dumps(REPLY)))
        run_main(request(instruction="再快一点", conversation=conv, history=hist), client)
        msgs = client.calls[0]["messages"]
        # One user message plus the retry loop, as before: the chat is not extra turns.
        self.assertEqual([m["role"] for m in msgs], ["user", "assistant", "user"])
        user = msgs[0]["content"]
        block = user[user.index("<conversation>"): user.index("</conversation>")]
        self.assertLess(user.index("</timeline>"), user.index("<conversation>"))
        self.assertLess(user.index("</conversation>"), user.index("<instruction>\n再快一点\n</instruction>"))
        self.assertIn("(2 older turns not shown.)", block)
        self.assertIn("User: 加个转场\nAssistant (clarify): 要哪种转场？淡入还是擦除？", block)
        self.assertIn("Assistant (edited; the user ACCEPTED it, so it is in the current timeline): 第二段加了淡入。", block)
        self.assertIn("  Changes: scene-02: transition_in none -> fade 500 ms", block)
        self.assertIn("the user REJECTED it, so it was not applied", block)
        self.assertIn("moved on without accepting it", block)
        # Old timelines are never resent: one <timeline> only.
        self.assertEqual(user.count("<timeline>"), 1)
        # The system prompt (cached) does not change with the chat.
        plain = FakeClient(message(json.dumps(REPLY)))
        run_main(request(), plain)
        self.assertEqual(client.calls[0]["system"], plain.calls[0]["system"])

    def test_one_dropped_turn_reads_naturally_and_none_says_nothing(self):
        turn = {"user": "a", "status": "refused", "reply": "no"}
        self.assertIn("(1 older turn not shown.)", "\n".join(et.conversation_block({"turns": [turn], "dropped": 1})))
        self.assertNotIn("not shown", "\n".join(et.conversation_block({"turns": [turn]})))
        self.assertEqual(et.conversation_block({"turns": []}), [])

    def test_prompt_explains_the_conversation(self):
        with open(PROMPT, encoding="utf-8") as f:
            system = et.build_system_prompt(f.read())
        self.assertIn("<conversation>", system)

    def test_haiku_has_no_fallback(self):
        client = FakeClient(message(json.dumps(REPLY), model="claude-haiku-5-5"))
        run_main(request(model="claude-haiku-5-5"), client)
        self.assertNotIn("fallbacks", client.calls[0])

    def test_no_key_and_bad_requests(self):
        code, result, _ = run_main(request(), FakeClient(message("{}")), env_key=None)
        self.assertEqual((code, result["error"]["kind"]), (1, "no_api_key"))
        code, result, _ = run_main(request(instruction="  "), FakeClient(message("{}")))
        self.assertEqual(result["error"]["kind"], "usage")
        code, result, _ = run_main(request(effort="huge"), FakeClient(message("{}")))
        self.assertEqual(result["error"]["kind"], "usage")
        req = request()
        del req["timeline"]
        code, result, _ = run_main(req, FakeClient(message("{}")))
        self.assertEqual(result["error"]["kind"], "usage")

    def test_refusal_and_max_tokens_are_failures(self):
        refusal = message("", stop="refusal")
        refusal["stop_details"] = {"category": "cyber"}
        code, result, _ = run_main(request(), FakeClient(refusal))
        self.assertEqual((code, result["error"]["kind"]), (1, "refusal"))
        code, result, _ = run_main(request(), FakeClient(message("{", stop="max_tokens")))
        self.assertEqual(result["error"]["kind"], "max_tokens")

    def test_key_never_appears_in_output(self):
        client = FakeClient(message(json.dumps(REPLY)))
        _, result, _ = run_main(request(), client)
        self.assertNotIn(TEST_KEY, json.dumps(result))

    def test_schema_is_strict(self):
        def walk(node):
            if node.get("type") == "object":
                self.assertIs(node.get("additionalProperties"), False)
                self.assertEqual(sorted(node["required"]), sorted(node["properties"]))
                for child in node["properties"].values():
                    walk(child)
            if node.get("type") == "array":
                walk(node["items"])

        walk(et.EDIT_SCHEMA)


if __name__ == "__main__":
    unittest.main()


class VoiceoverListing(unittest.TestCase):
    def test_voiceover_clips_are_listed_only_when_present(self):
        t = {"fps": 30, "resolution": {"width": 1920, "height": 1080},
             "scenes": [{"id": "a", "duration_ms": 3000, "text": "Hi"}], "subtitles": []}
        msg = et.build_user_message({"timeline": t, "instruction": "x"})
        self.assertNotIn("Voice-over track", msg)
        t["voiceover"] = [{"id": "vo-1", "source": "assets/recordings/vo-1.wav", "start_ms": 500,
                           "trim_start_ms": 120, "gain": 1.5}]
        msg = et.build_user_message({"timeline": t, "instruction": "x"})
        self.assertIn("- 0: vo-1 at 500 ms, file assets/recordings/vo-1.wav, trimmed 120/0 ms, gain 1.5", msg)

    def test_prompt_documents_the_voiceover_track(self):
        prompt = (Path(__file__).resolve().parents[2] / "prompts" / "edit.md").read_text()
        self.assertIn("`voiceover`", prompt)
        self.assertIn("旁白音轨", prompt)

