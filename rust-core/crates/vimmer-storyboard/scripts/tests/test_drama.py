"""The short drama's helpers: the script check, the money rules (against a local stand-in for
fal.ai) and the timeline. No network, no key."""

import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
import wave
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))

import drama_shots as ds  # noqa: E402
import generate_storyboard as gs  # noqa: E402
import write_drama as wd  # noqa: E402


def script(**over):
    return {
        "title": "没人来的面馆", "mood": "Warm",
        "characters": [{"id": "Owner", "name": "老板娘", "look": "woman, 38"}, {"id": "friend", "name": "朋友", "look": "man, 35"}],
        "places": [{"id": "shop", "look": "small noodle shop"}],
        "shots": [
            {"seconds": 5, "place": "shop", "characters": ["owner"], "picture": "owner at a table", "action": "She sighs.", "speaker": "owner", "line": "广告费花了三万，一个客人都没来。", "sound": "rain", "caption": "", "cut": "cut"},
            {"seconds": 4, "place": "shop", "characters": ["friend", "owner"], "picture": "friend across", "action": "He smiles.", "speaker": "friend", "line": "花钱让人看，不如花钱让人答题。", "sound": "", "caption": "", "cut": "cut"},
            {"seconds": 4, "place": "shop", "characters": ["owner"], "picture": "owner at the counter", "action": "The door opens.", "speaker": "", "line": "", "sound": "bell", "caption": "第二天早上", "cut": "fade"},
        ],
        **over,
    }


class Fake(BaseHTTPRequestHandler):
    """fal.ai's queue as its documentation describes it."""

    jobs, posts, refuse, vague, fail, polls, sound = {}, [], None, False, False, 1, None

    def log_message(self, *a):
        pass

    def reply(self, code, value, raw=None):
        body = raw if raw is not None else json.dumps(value).encode()
        self.send_response(code)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        Fake.posts.append((self.path[1:], body, self.headers["Authorization"]))
        if Fake.refuse:
            return self.reply(*Fake.refuse)
        if Fake.vague:
            return self.reply(502, {"detail": "bad gateway"})
        i = str(len(Fake.posts))
        Fake.jobs[i] = [0, self.path]
        base = f"http://127.0.0.1:{self.server.server_port}/r/{i}"
        self.reply(200, {"request_id": i, "status_url": base + "/status", "response_url": base})

    def do_GET(self):
        if self.path.startswith("/file"):
            return self.reply(200, None, Fake.sound or b"file " + self.path.encode())
        i = self.path.split("/")[2]
        if self.path.endswith("/status"):
            Fake.jobs[i][0] += 1
            return self.reply(200, {"status": "COMPLETED" if Fake.jobs[i][0] > Fake.polls else "IN_PROGRESS"})
        if Fake.fail:
            return self.reply(422, {"detail": [{"msg": "content policy violation"}]})
        if Fake.jobs[i][1].endswith("create-voice"):
            return self.reply(200, {"voice_id": f"v{i}"})
        if "seed-tts" in Fake.jobs[i][1]:
            return self.reply(200, {"audio": {"url": f"http://127.0.0.1:{self.server.server_port}/file{i}"}})
        f = {"url": f"http://127.0.0.1:{self.server.server_port}/file{i}"}
        self.reply(200, {"images": [f]} if "banana" in Fake.jobs[i][1] else {"video": f})


class Money(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), Fake)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        ds.BASE = f"http://127.0.0.1:{cls.server.server_port}"
        ds.POLL_SECS = 0.01

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        Fake.jobs, Fake.posts, Fake.refuse, Fake.vague, Fake.fail, Fake.polls = {}, [], None, False, False, 1
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = self.tmp.name
        ds.Drama(self.dir).write("drama.json", ds.tidy(script(), "zh", "kling"))

    def run_stage(self, stage, limit=100.0, again=None):
        dr, events = ds.Drama(self.dir), []
        return ds.Run(dr, ds.Fal("secret-key"), limit, events.append).go(stage, again), events

    def stills(self):
        """The first two stages: the characters, then every shot's picture."""
        self.assertTrue(self.run_stage("cast")[0]["ok"])
        end, _ = self.run_stage("pictures")
        self.assertTrue(end["ok"], end)

    def states(self):
        return {i["id"]: i["state"] for i in ds.view(ds.Drama(self.dir))["items"]}

    def test_pictures_then_shots_each_paid_once(self):
        v = ds.view(ds.Drama(self.dir))
        self.assertEqual(v["price"], {"cast": 0.16, "pictures": 0.24, "voices": 0.0, "shots": 2.36})
        end, _ = self.run_stage("cast", 0.16)
        self.assertTrue(end["ok"], end)
        self.assertEqual(len(Fake.posts), 2)
        end, _ = self.run_stage("pictures", 0.24)
        self.assertTrue(end["ok"], end)
        self.assertEqual(len(Fake.posts), 5)
        # Picture 3 is drawn from its character and from the place's first picture.
        third = [b for e, b, _ in Fake.posts if "counter" in b["prompt"]][0]
        self.assertEqual(len(third["image_urls"]), 2)
        end, _ = self.run_stage("shots", v["price"]["shots"])
        self.assertTrue(end["ok"], end)
        self.assertEqual(len(Fake.posts), 8)
        # Several are sent at once: any of them may arrive first.
        shot = next(p for p in Fake.posts[5:] if "广告费花了三万" in p[1]["prompt"])
        self.assertEqual(shot[0], "fal-ai/kling-video/v3/pro/image-to-video")
        self.assertTrue(shot[1]["start_image_url"].startswith(ds.BASE))
        self.assertEqual(ds.view(ds.Drama(self.dir))["price"], {"cast": 0, "pictures": 0, "voices": 0, "shots": 0})
        self.run_stage("cast")
        self.run_stage("pictures")
        self.run_stage("shots")
        self.assertEqual(len(Fake.posts), 8)
        self.assertNotIn("secret-key", (Path(self.dir) / "drama" / "state.json").read_text())

    def test_nothing_beyond_the_confirmed_price(self):
        end, _ = self.run_stage("cast", 0.1)
        self.assertFalse(end["ok"])
        self.assertEqual(len(Fake.posts), 1)

    def test_each_stage_waits_for_the_one_before(self):
        for stage in ("pictures", "shots"):
            with self.assertRaises(ds.Problem):
                self.run_stage(stage)
        self.assertEqual(Fake.posts, [])
        self.run_stage("cast")
        with self.assertRaises(ds.Problem):
            self.run_stage("shots")
        self.assertEqual(len(Fake.posts), 2)

    def test_scenes_are_drawn_from_their_props(self):
        d = script(props=[{"id": "Sign", "name": "答题牌", "look": 'a green sign with "扫码答题"'}, {"id": "bag", "name": "袋子", "look": "a bag"}])
        d["shots"][2]["props"] = ["sign"]
        dr = ds.Drama(self.dir)
        dr.write("drama.json", ds.tidy(d, "zh", "kling"))
        self.assertTrue(self.run_stage("cast", 0.32)[0]["ok"])
        prop = [b for _, b, _ in Fake.posts if "扫码答题" in b["prompt"]]
        self.assertEqual([(b["aspect_ratio"], "vertical" in b["prompt"], "No readable text" in b["prompt"]) for b in prop], [("1:1", False, False)])
        self.assertTrue(self.run_stage("pictures")[0]["ok"])
        third = [b for _, b, _ in Fake.posts if "counter" in b["prompt"]][0]
        # Its character, the prop, the place's first picture; and the words that are on the prop.
        self.assertEqual(len(third["image_urls"]), 3)
        self.assertIn('only readable writing in the picture is "扫码答题"', third["prompt"])
        # Another look of the prop: only it and the shot that shows it are to be made again.
        d["props"][0]["look"] = 'a red sign with "扫码答题"'
        dr.write("drama.json", ds.tidy(d, "zh", "kling"))
        self.assertEqual([k for k, v in self.states().items() if v == "old"], ["prop-sign", "picture-shot-3"])
        with self.assertRaises(ds.Problem):
            self.run_stage("pictures")

    def test_an_empty_balance_stops_the_run_and_costs_nothing(self):
        Fake.refuse = (403, {"detail": "User is locked. Reason: Exhausted balance."})
        end, _ = self.run_stage("cast")
        self.assertIn("balance", end["halted"])
        self.assertLessEqual(len(Fake.posts), 2)
        self.assertEqual(ds.Drama(self.dir).sent_usd(), 0)
        Fake.refuse = None
        self.assertTrue(self.run_stage("cast")[0]["ok"])

    def test_an_unclear_sending_is_never_repeated_by_itself(self):
        Fake.vague = True
        self.run_stage("cast")
        n = len(Fake.posts)
        self.assertEqual(n, 2)
        Fake.vague = False
        self.run_stage("cast")
        self.assertEqual(len(Fake.posts), n)
        self.assertEqual(self.states()["character-owner"], "unclear")
        self.assertAlmostEqual(ds.Drama(self.dir).sent_usd(), 0.16)
        self.run_stage("cast", 0.08, "character-owner")
        self.assertEqual(self.states()["character-owner"], "done")
        self.assertAlmostEqual(ds.Drama(self.dir).sent_usd(), 0.24)

    def test_a_stopped_run_picks_its_requests_up_again(self):
        Fake.polls = 10**6
        threading.Timer(0.3, lambda: (Path(self.dir) / "drama" / "stop").write_text("")).start()
        end, _ = self.run_stage("cast")
        self.assertTrue(end["cancelled"])
        self.assertEqual(self.states()["character-owner"], "sent")
        Fake.polls = 0
        # The two that were sent cost nothing more.
        self.assertTrue(self.run_stage("cast", 0)[0]["ok"])
        self.assertEqual(len(Fake.posts), 2)

    def test_making_one_again_makes_only_that_one(self):
        self.stills()
        self.run_stage("shots")
        n = len(Fake.posts)
        self.run_stage("shots", 1, "shot-2")
        self.assertEqual(len(Fake.posts), n + 1)
        self.assertTrue((Path(self.dir) / "assets/drama/shot-2-1.mp4").is_file())
        self.assertTrue((Path(self.dir) / "assets/drama/shot-2-2.mp4").is_file())
        self.run_stage("pictures", 1, "picture-shot-3")
        s = self.states()
        self.assertEqual((s["shot-2"], s["shot-3"]), ("done", "old"))

    def test_a_shot_can_be_filmed_alone_before_the_others(self):
        self.stills()
        n = len(Fake.posts)
        end, _ = self.run_stage("shots", 1, "shot-2")
        self.assertTrue(end["ok"])
        self.assertEqual(len(Fake.posts), n + 1)
        s = self.states()
        self.assertEqual((s["shot-1"], s["shot-2"], s["shot-3"]), ("none", "done", "none"))

    def test_an_edited_line_makes_only_its_shot_old(self):
        self.stills()
        self.run_stage("shots")
        d = script()
        d["shots"][1]["line"] = "花钱让人答题。"
        for n, s in enumerate(d["shots"], 1):
            s["id"] = f"shot-{n}"
        ds.Drama(self.dir).write("drama.json", ds.tidy(d, "zh", "kling"))
        self.assertEqual([k for k, v in self.states().items() if v != "done"], ["shot-2"])

    def test_a_refused_result_is_told_and_not_retried_by_itself_in_the_run(self):
        self.stills()
        Fake.fail = True
        end, _ = self.run_stage("shots")
        self.assertEqual(len(end["problems"]), 3)
        self.assertIn("content check", end["problems"]["shot-1"])
        self.assertEqual(len(Fake.posts), 8)

    def test_the_key_goes_nowhere_else(self):
        fal = ds.Fal("secret-key")
        for url in ("https://evil.example/x", "http://127.0.0.1:1/x"):
            with self.assertRaises(ds.Problem):
                fal.call("GET", url)


class Script(unittest.TestCase):
    def test_tidy(self):
        d = ds.tidy(script(), "zh", "kling")
        self.assertEqual([s["id"] for s in d["shots"]], ["shot-1", "shot-2", "shot-3"])
        self.assertEqual(d["characters"][0]["id"], "owner")
        # A four-second shot grows to hold its line.
        self.assertEqual(d["shots"][1]["seconds"], 5)
        self.assertEqual(ds.tidy(d, "zh", "kling"), d)
        # A few words take three seconds with Kling, four with Seedance, which starts there.
        short = script()
        short["shots"][2].update(speaker="owner", line="来了！", seconds=3, about="老板娘抬头。")
        self.assertEqual([ds.tidy(short, "zh", m)["shots"][2]["seconds"] for m in ("kling", "seedance")], [3, 4])
        self.assertNotIn("老板娘抬头", json.dumps(ds.jobs(ds.tidy(short, "zh", "kling")), ensure_ascii=False))

    def test_only_quoted_words_are_drawn(self):
        def prompts(look):
            d = ds.tidy(script(places=[{"id": "shop", "look": look}]), "zh", "kling")
            return {j["id"]: j["body"]["prompt"] for j in ds.jobs(d)}
        plain, sign = prompts("small noodle shop"), prompts('small noodle shop, a sign with "扫码答题"')
        self.assertIn("No readable text", plain["picture-shot-1"])
        self.assertNotIn("first frame", plain["shot-1"])
        self.assertIn('only readable writing in the picture is "扫码答题"', sign["picture-shot-1"])
        self.assertNotIn("No readable text", sign["picture-shot-1"])
        self.assertIn("exactly as in the first frame", sign["shot-1"])
        # People are drawn as before, so they are not made again.
        self.assertEqual(plain["character-owner"], sign["character-owner"])

    def test_problems_in_words(self):
        def bad(part, language="zh", model="kling", **over):
            with self.assertRaises(ds.Problem) as e:
                ds.tidy(script(**over), language, model)
            self.assertIn(part, str(e.exception))
        shots = script()["shots"]
        bad("no shots", shots=[])
        bad("at a place that does not exist", shots=[{**shots[0], "place": "moon"}])
        bad("characters that do not exist", shots=[{**shots[0], "characters": ["ghost"]}])
        bad("props that do not exist", shots=[{**shots[0], "props": ["ghost"]}])
        bad("Prop “sign” has no description", props=[{"id": "sign", "name": "sign", "look": " "}])
        bad("no speaker", shots=[{**shots[0], "speaker": ""}])
        bad("too long", shots=[{**shots[0], "line": "很" * 80}])
        bad("Choose Seedance", language="ja")
        ds.tidy(script(), "ja", "seedance")

    def test_left_out_lines_of_the_users_script(self):
        d = ds.tidy(script(), "zh", "kling")
        text = """第一场 面馆 夜
老板娘（叹气）：广告费花了三万，一个客人都没来。
朋友：花钱让人看，不如花钱让人答题！（笑）答对的人，才真的记住你。
旁白：第二天早上
时间：晚上八点"""
        self.assertEqual(ds.left_out(text, d), ["答对的人", "才真的记住你"])
        d["shots"][2]["line"] = "答对的人才"
        d["shots"][2]["caption"] = "第二天早上"
        self.assertEqual(ds.left_out(text, d), ["才真的记住你"])
        # A line that goes on in the next shot is whole.
        d["shots"][1]["line"], d["shots"][2]["line"] = "花钱让人看，不如花钱让人答题！答对的人，才真的", "记住你。"
        self.assertEqual(ds.left_out(text, d), [])
        self.assertEqual(ds.left_out("她说：“关门吧。”", d), ["关门吧"])
        self.assertIsNone(ds.left_out("老板娘叹了口气。", d))
        # A name in a row of its own, the words under it in quotation marks, with notes between.
        english = """CHARACTERS
- MAYA: a tired manager

SCENE 1
Visual: Maya stares at a "live" dashboard.
PRESENTER (counting on his fingers, slowing down for the weight of it):
"Banner ads? People skip them."
  [card: BANNER BLINDNESS]
"Video ads — the same." ✓
Maya, slowly uncrossing her arms and looking up at him: "...Yeah. I can't."
On-screen text: "QuizBuks"
"""
        e = {"characters": [{"name": "Presenter"}, {"name": "Maya"}], "shots": [{"line": "Banner ads?", "caption": ""}]}
        self.assertEqual(ds.left_out(english, e), ["People skip them", "Video ads", "the same", "Yeah", "I can't", "QuizBuks"])
        # The list of characters is not spoken.
        self.assertEqual(ds.left_out("人物：\n老板：四十多岁，深色西装\n\n第一场\n" + text, d), ds.left_out(text, d))

    def test_the_users_own_script_is_asked_for_whole(self):
        req = {"material": "老板娘：你好。", "follow": True, "language": "zh", "seconds": 30, "model": "claude-opus-5-5"}
        p = wd.request_params(req, "s")
        self.assertIn("<script>", p["messages"][0]["content"])
        self.assertNotIn("30 seconds", p["messages"][0]["content"])
        self.assertEqual(p["max_tokens"], wd.MAX_TOKENS_FOLLOW)

    def test_line_pieces(self):
        self.assertEqual(ds.pieces("广告费花了三万，一个客人都没来。", "zh"), ["广告费花了三万", "一个客人都没来"])
        self.assertEqual(ds.pieces("嗯，好的！真的吗？", "zh"), ["嗯，好的！", "真的吗？"])
        self.assertEqual(ds.pieces("Well, nobody came.", "en"), ["Well, nobody came"])

    def test_cues_follow_the_speech(self):
        c = ds.cues([(1.0, 2.0), (3.0, 4.0)], "一二三四，五六七八。", "zh", 10, 5)
        self.assertEqual([(x["start_ms"], x["end_ms"]) for x in c], [(11000, 12300), (13000, 14300)])
        # No pause: by the share of the words.
        c = ds.cues([(1.0, 3.0)], "一二三四，五六七八。", "zh", 0, 5)
        self.assertEqual([(x["start_ms"], x["end_ms"]) for x in c], [(1000, 2000), (2000, 3300)])

    def test_writer_request_and_reply(self):
        with tempfile.TemporaryDirectory() as tmp:
            f = Path(tmp) / "r.json"
            f.write_text(json.dumps({"material": "x", "language": "zh", "seconds": 30, "model": "claude-opus-5-5"}))
            req = wd.load_request(f)
            params = wd.request_params(req, "s")
            self.assertIn("about 8 shots", params["messages"][0]["content"])
            f.write_text(json.dumps({"material": " ", "language": "zh", "seconds": 30, "model": "m"}))
            with self.assertRaises(gs.Failure):
                wd.load_request(f)


@unittest.skipIf(subprocess.run(["which", "ffmpeg"], capture_output=True).returncode, "no ffmpeg")
class Video(unittest.TestCase):
    def test_timeline_from_shots(self):
        with tempfile.TemporaryDirectory() as tmp:
            dr = ds.Drama(tmp)
            dr.write("drama.json", ds.tidy(script(), "zh", "kling"))
            # Before anything is made: what each shot is about, spoken by the free voices.
            first = ds.timeline(dr, "ffmpeg")
            self.assertEqual([(x.get("video"), x["image"], bool(x.get("narration"))) for x in first["scenes"]], [(None, None, True), (None, None, True), (None, None, False)])
            dr.files.mkdir(parents=True)
            made = {}
            for i in dr.status(dr.script()):
                name = f"{i['id']}-1.{i['ext']}"
                (dr.files / name).write_bytes(b"x")
                made[i["id"]] = {"status": "done", "key": i["key"], "usd": i["usd"], "take": 1, "file": name, "url": "u"}
            # The keys follow the pictures' takes: settle them in order.
            dr.state["jobs"] = made
            for _ in range(3):
                for i in dr.status(dr.script()):
                    made[i["id"]]["key"] = i["key"]
            # A noise at 0.5 s, then speech from 2.0 to 4.5 s.
            tone = "aevalsrc='0.3*sin(2*PI*400*t)*(between(t,0.5,0.6)+between(t,2,4.5))':d=5"
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", tone, "-c:a", "aac", str(dr.files / "shot-1-1.mp4")], check=True)
            t = ds.timeline(dr, "ffmpeg")
            self.assertEqual([s["duration_ms"] for s in t["scenes"]], [5000, 5000, 4000])
            # Shot 2 is said by 2.6 s: it is cut half a second later, a shot without words is not.
            tone = "aevalsrc='0.3*sin(2*PI*400*t)*between(t,0.3,2.6)':d=5"
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", tone, "-c:a", "aac", str(dr.files / "shot-2-1.mp4")], check=True)
            cut = ds.timeline(dr, "ffmpeg")
            self.assertAlmostEqual(cut["scenes"][1]["duration_ms"], 3100, delta=120)
            self.assertEqual(cut["scenes"][2]["duration_ms"], 4000)
            self.assertLessEqual(cut["subtitles"][-1]["end_ms"], 5000 + cut["scenes"][1]["duration_ms"])
            # Shown for one second: the middle of what was filmed, and nothing is filmed again.
            d = dr.script()
            d["shots"][2]["show"] = 1
            d["shots"][0]["show"] = 1
            short = ds.tidy(d, "zh", "kling")
            self.assertEqual([s["show"] for s in short["shots"]], [0, 0, 1])
            self.assertEqual(ds.jobs(short), ds.jobs(dr.script()))
            short["shots"].append({**short["shots"][2], "id": "shot-9"})
            made["shot-9"], made["picture-shot-9"] = made["shot-3"], made["picture-shot-3"]
            dr.write("drama.json", short)
            quick = ds.timeline(dr, "ffmpeg")["scenes"]
            self.assertEqual([(s["duration_ms"], s["video"]["trim_start_ms"]) for s in quick[2:]], [(1000, 1500)] * 2)
            # The same caption runs on over both.
            a, b = quick[2]["layers"][0], quick[3]["layers"][0]
            self.assertEqual((a["end_ms"], "exit" in a, b["start_ms"], "enter" in b, "exit" in b), (1000, False, 0, False, True))
            self.assertEqual(t["scenes"][2]["transition_in"]["kind"], "fade")
            self.assertEqual(t["scenes"][2]["layers"][0]["text"], "第二天早上")
            # Nobody speaks: at the subtitles' place, on a box, to the end of the shot.
            words = t["scenes"][2]["layers"][0]
            self.assertEqual((words["y"], words["end_ms"], "background" in words), (0.76, t["scenes"][2]["duration_ms"], True))
            first = t["subtitles"][0]
            self.assertAlmostEqual(first["start_ms"], 2000, delta=150)
            self.assertEqual(len(t["subtitles"]), 4)
            self.assertTrue(all(a["end_ms"] <= b["start_ms"] for a, b in zip(t["subtitles"], t["subtitles"][1:])))


def mixed():
    """One video of everything: filmed, drawn, text and the user's own, by people and a narrator."""
    s = script()
    a, b, c = s["shots"]
    s["narrator"] = "male"
    s["characters"][0]["voice"], s["characters"][1]["voice"] = "female", "male"
    s["shots"] = [
        {**a, "see": "film"},
        {**b, "see": "draw", "line": "朋友说，花钱让人看，不如花钱让人答题。", "speaker": "narrator"},
        {**b, "see": "draw"},
        {"see": "text", "seconds": 4, "big": "周三 全场八折\n满300 送100", "points": ["羽绒服 半价", "只限会员"], "speaker": "narrator", "line": "周三全场八折，满三百送一百。", "about": "三条优惠", "caption": "元旦活动"},
        {**c, "see": "own", "own": "assets/shop.png", "phone": True},
        {**c, "see": "film", "speaker": "narrator", "line": "从那天起，店里坐满了人。", "caption": ""},
    ]
    return s


class Mixed(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dr = ds.Drama(self.tmp.name)

    def test_only_what_is_seen_is_made(self):
        d = ds.tidy(mixed(), "zh", "kling")
        self.assertEqual([j["id"] for j in ds.jobs(d) if j["kind"] in ("picture", "shot")], ["picture-shot-1", "picture-shot-2", "picture-shot-3", "picture-shot-6", "shot-1", "shot-6"])
        prompt = next(j for j in ds.jobs(d) if j["id"] == "shot-6")["body"]["prompt"]
        self.assertIn("Nobody speaks", prompt)
        self.assertNotIn("坐满", prompt)
        # Heard but never seen: not drawn.
        d["shots"] = d["shots"][3:5]
        self.assertEqual([j["kind"] for j in ds.jobs(ds.tidy(d, "zh", "kling"))], [])

    def test_voices_differ_and_stay(self):
        d = ds.tidy(mixed(), "zh", "kling")
        self.assertEqual([d["narrator"]] + [c["voice"] for c in d["characters"]], ["zm_009", "zf_001", "zm_010"])
        same = ds.changed(d, {"characters": [{**d["characters"][0], "voice": "female", "look": "woman, 40"}]})
        self.assertEqual((same["characters"][0]["voice"], same["narrator"]), ("zf_001", "zm_009"))
        other = ds.changed(d, {"narrator": "female", "characters": [{**d["characters"][1], "voice": "female"}]})
        self.assertEqual((other["narrator"][:2], other["characters"][1]["voice"][:2]), ("zf", "zf"))
        # An earlier drama has none: they are chosen by the looks, the same each time.
        self.assertEqual([c["voice"][:2] for c in ds.tidy(script(), "zh", "kling")["characters"]], ["zf", "zm"])

    def test_how_much_is_filmed(self):
        d = ds.tidy(mixed(), "zh", "kling")
        self.dr.write("drama.json", d)
        v = ds.view(self.dr)
        a = v["amounts"]
        self.assertEqual([(a[k]["filmed"], a[k]["on"]) for k in ("none", "key", "all")], [(0, False), (2, True), (4, False)])
        # Two people and four stills, then the shots.
        self.assertEqual(a["none"]["usd"], 0.48)
        self.assertAlmostEqual(a["key"]["usd"], ds.cents_up(0.48 + 0.168 * v["seconds"]), places=2)
        self.assertGreater(a["all"]["usd"], a["key"]["usd"])
        none = ds.as_filmed(d, "none")
        self.assertEqual([s["see"] for s in none["shots"]], ["draw", "draw", "draw", "text", "own", "draw"])
        # The key shots are remembered, and the same pictures serve them.
        self.assertEqual(ds.as_filmed(none, "key")["shots"], d["shots"])
        pictures = lambda x: [(j["id"], ds.digest(j, {})) for j in ds.jobs(x) if j["kind"] == "picture"]
        self.assertEqual(pictures(none), pictures(d))
        # A person's long line is no problem from off the picture, but too long to film.
        none["shots"][0]["line"] = "这是一句很长的话，" * 12
        none = ds.tidy(none, "zh", "kling", none)
        self.dr.write("drama.json", none)
        self.assertIn("too long", ds.view(self.dr)["amounts"]["all"]["why"])

    def test_filming_a_drawn_shot_makes_room_for_its_line(self):
        d = ds.tidy(mixed(), "zh", "kling")
        d["shots"][2]["seconds"] = 2
        d = ds.tidy(d, "zh", "kling", d)
        self.assertEqual(d["shots"][2]["seconds"], 2)
        d["shots"][2]["see"] = "film"
        self.assertGreaterEqual(ds.tidy(d, "zh", "kling", ds.as_filmed(d, "none"))["shots"][2]["seconds"], 4)

    def test_the_narrators_new_words_do_not_film_a_shot_again(self):
        d = ds.tidy(mixed(), "zh", "kling")
        new = ds.changed(d, {"shots": [{"id": "shot-6", "line": "从那天起，店里每天都坐满了人，老板娘笑得合不拢嘴，朋友也天天来。"}]})
        shot = lambda x: next(j["body"] for j in ds.jobs(x) if j["id"] == "shot-6")
        self.assertEqual(shot(new), shot(d))

    def test_a_shot_changes_its_kind_with_what_it_has(self):
        d = ds.tidy(mixed(), "zh", "kling")
        d["shots"][0]["see"], d["shots"][3]["see"], d["shots"][1]["see"] = "text", "draw", "own"
        got = ds.tidy(d, "zh", "kling", d)["shots"]
        self.assertEqual((got[0]["big"], got[3]["picture"], got[1]["own"]), ("广告费花了三万，一个客人都没来。", "三条优惠", ""))
        # And back again: nothing was lost.
        self.assertEqual(got[0]["picture"], "owner at a table")
        for bad in ({"see": "dance"}, {"see": "own", "own": "/etc/passwd"}, {"see": "own", "own": "assets/../x.png"}, {"see": "text", "big": "x" * 81}, {"points": ["a"] * 6}):
            with self.assertRaises(ds.Problem):
                ds.tidy({**d, "shots": [{**d["shots"][0], **bad}]}, "zh", "kling")

    def test_a_wide_video(self):
        d = ds.tidy(mixed(), "zh", "kling", None, "landscape")
        body = next(j["body"] for j in ds.jobs(d) if j["kind"] == "picture")
        self.assertEqual((body["aspect_ratio"], "horizontal 16:9" in body["prompt"]), ("16:9", True))
        self.assertEqual(ds.changed(d, {})["format"], "landscape")
        self.dr.write("drama.json", d)
        self.assertEqual(ds.timeline(self.dr, "ffmpeg")["resolution"], {"width": 1920, "height": 1080})

    def test_the_sample_has_every_voice_before_anything_is_filmed(self):
        d = ds.tidy(mixed(), "zh", "kling")
        self.dr.write("drama.json", d)
        self.dr.files.mkdir(parents=True)
        (self.dr.project / "assets/shop.png").write_bytes(b"\x89PNG\r\n\x1a\n" + b"\0" * 8 + (1170).to_bytes(4, "big") + (2532).to_bytes(4, "big"))
        for n in (1, 2, 3):
            (self.dr.files / f"p{n}.png").write_bytes(b"x")
            self.dr.state["jobs"][f"picture-shot-{n}"] = {"status": "done", "key": "k", "usd": 0.08, "file": f"p{n}.png"}
        t = ds.timeline(self.dr, "ffmpeg")
        s = t["scenes"]
        self.assertEqual([x["image"] for x in s], ["assets/drama/p1.png", "assets/drama/p2.png", "assets/drama/p3.png", None, None, None])
        self.assertEqual([(x.get("narration") or {}).get("voice") for x in s], ["zf_001", "zm_009", "zm_010", "zm_009", None, "zm_009"])
        self.assertEqual(len({x["motion"] for x in s[:3]}), 3)
        self.assertEqual([x["id"] for x in s[3]["layers"] if x["kind"] == "text"], ["text-label", "text-big-1", "text-big-2", "text-point-1", "text-point-2"])
        self.assertEqual([x["src"] for x in s[4]["layers"] if x["kind"] == "image"], ["assets/shop.png"])
        self.assertEqual((t["settings"], t["subtitles"]), ({"subtitles": {"auto": "on"}}, []))
        for x in s:
            self.assertTrue(all(0 <= y.get("start_ms", 0) < y.get("end_ms", x["duration_ms"]) <= x["duration_ms"] for y in x.get("layers", [])))

    def test_the_ai_sees_no_files_and_may_choose_own_only_when_it_is_there(self):
        import change_drama as cd

        d = ds.tidy(mixed(), "zh", "kling")
        told = cd.shown(d)
        self.assertNotIn("shop.png", told)
        self.assertEqual((json.loads(told)["narrator"], json.loads(told)["characters"][0]["voice"]), ("male", "female"))
        self.assertNotIn("own", wd.SHOT["see"]["enum"])
        # A changed shot keeps the file it does not know of.
        new = ds.changed(d, {"shots": [{k: v for k, v in d["shots"][4].items() if k not in ("own", "phone", "key")} | {"about": "新的"}]})
        self.assertEqual((new["shots"][4]["own"], new["shots"][4]["phone"]), ("assets/shop.png", True))


class Kept(unittest.TestCase):
    """What is sent to an AI is on the disk before it goes."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name) / "sent"
        os.environ[gs.ENV_SENT_DIR] = str(self.dir)
        self.addCleanup(os.environ.pop, gs.ENV_SENT_DIR, None)
        self.addCleanup(setattr, gs, "_send", gs._send)
        self.params = {"model": "m", "messages": [{"role": "user", "content": [{"type": "text", "text": "王大妈：为啥送鸡蛋？"}, {"type": "image", "source": {}}]}]}

    def files(self):
        return sorted(p.read_text(encoding="utf-8") for p in self.dir.iterdir())

    def test_kept_before_it_is_sent_and_the_reply_added(self):
        def send(client, params):
            self.assertEqual(self.files(), ["王大妈：为啥送鸡蛋？\n[image]\n"])
            return {"model": "m", "content": [{"type": "thinking", "thinking": "x"}, {"type": "text", "text": "好"}]}

        gs._send = send
        gs.call_api(None, self.params)
        self.assertEqual(self.files(), ["王大妈：为啥送鸡蛋？\n[image]\n\n===== m =====\n好\n"])

    def test_kept_when_the_request_fails_and_never_over_another(self):
        def send(client, params):
            raise gs.Failure("timeout", "x")

        gs._send = send
        for _ in range(3):
            with self.assertRaises(gs.Failure):
                gs.call_api(None, self.params)
        self.assertEqual(len(self.files()), 3)

    def test_not_sent_when_it_cannot_be_kept(self):
        self.dir.write_text("a file, not a folder")
        gs._send = lambda c, p: self.fail("sent")
        with self.assertRaises(gs.Failure) as e:
            gs.call_api(None, self.params)
        self.assertIn("not sent", e.exception.message)


class CommandLine(unittest.TestCase):
    def test_take_view_and_a_missing_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = lambda args, text="": subprocess.run([sys.executable, "-I", str(HERE.parent / "drama_shots.py"), *args, "--dir", tmp], input=text.encode(), capture_output=True, env={k: v for k, v in os.environ.items() if k != "VIMMER_FAL_KEY"})
            got = json.loads(run(["take"], json.dumps(script(), ensure_ascii=False)).stdout)
            self.assertEqual(got["drama"]["title"], "没人来的面馆")
            self.assertEqual([m["speaks"] for m in got["models"]], [True, True])
            self.assertEqual(json.loads(run(["view"]).stdout), got)
            r = run(["run", "--stage", "pictures", "--limit", "1"])
            self.assertEqual((r.returncode, json.loads(r.stdout)["error"]), (1, "No fal.ai key is saved."))



def shot_of(d, i):
    return next(s for s in d["shots"] if s["id"] == i)


class Changing(unittest.TestCase):
    def setUp(self):
        self.d = ds.tidy(script(props=[{"id": "sign", "name": "牌子", "look": "a green sign"}]), "zh", "kling")

    def test_only_what_is_named_changes(self):
        new = ds.changed(self.d, {"shots": [{"id": "shot-2", "line": "花钱让人答题。"}]})
        self.assertEqual(ds.differences(self.d, new), {"changed": ["shot-2"], "added": [], "removed": [], "moved": False})
        self.assertEqual(shot_of(new, "shot-2")["picture"], "friend across")
        # Saved by an earlier version, without the newer fields.
        for x in self.d["shots"] + self.d["characters"]:
            x.pop("screens", None)
            x.pop("about", None)
        self.assertEqual(ds.differences(self.d, new)["changed"], ["shot-2"])

    def test_a_shot_is_added_moved_and_removed(self):
        extra = {**shot_of(self.d, "shot-3"), "id": "new", "after": "shot-1", "caption": ""}
        new = ds.changed(self.d, {"shots": [extra], "move": [{"id": "shot-3", "after": "start"}], "remove": ["shot-2"]}, ["picture-shot-9"])
        # The id of a shot removed earlier, whose files are still there, is not used again.
        self.assertEqual([s["id"] for s in new["shots"]], ["shot-3", "shot-1", "shot-10"])
        diff = ds.differences(self.d, new)
        self.assertEqual((diff["added"], diff["removed"], diff["moved"]), (["shot-10"], ["shot-2"], True))

    def test_a_removed_prop_leaves_its_shots_and_a_missing_person_is_told(self):
        d = ds.changed(self.d, {"shots": [{"id": "shot-1", "props": ["sign"]}]})
        self.assertEqual(shot_of(ds.changed(d, {"remove": ["sign"]}), "shot-1")["props"], [])
        with self.assertRaises(ds.Problem):
            ds.changed(self.d, {"remove": ["friend"]})

    def test_a_filmed_shot_keeps_its_length_until_its_line_changes(self):
        self.d["shots"][0]["seconds"] = 3
        same = ds.changed(self.d, {"title": "新名字"})
        self.assertEqual(same["shots"][0]["seconds"], 3)
        longer = ds.changed(self.d, {"shots": [{"id": "shot-1", "line": "广告费花了三万，一个客人都没来啊。"}]})
        self.assertGreaterEqual(longer["shots"][0]["seconds"], 5)

    def test_own_pictures_are_checked_and_kept_through_a_change(self):
        self.d["shots"][0]["screens"] = [{"file": "assets/a.png", "at": "一个客人"}]
        d = ds.tidy(self.d, "zh", "kling")
        self.assertEqual(d["shots"][0]["screens"], [{"file": "assets/a.png", "at": "一个客人", "phone": True}])
        self.assertEqual(shot_of(ds.changed(d, {"shots": [{"id": "shot-1", "sound": "wind"}]}), "shot-1")["screens"], d["shots"][0]["screens"])
        # Laying a picture over a shot does not have it filmed again.
        self.assertEqual([j["body"] for j in ds.jobs(d)], [j["body"] for j in ds.jobs(ds.tidy(script(props=[{"id": "sign", "name": "牌子", "look": "a green sign"}]), "zh", "kling"))])
        for bad in ("../x.png", "assets/../../x.png", "/etc/x.png", "assets/a.sh"):
            self.d["shots"][0]["screens"] = [{"file": bad}]
            with self.assertRaises(ds.Problem):
                ds.tidy(self.d, "zh", "kling")

    def test_undo_goes_back_one_save_at_a_time(self):
        with tempfile.TemporaryDirectory() as t:
            dr = ds.Drama(t)
            for title in ("一", "二", "三"):
                dr.save_script({**self.d, "title": title})
            dr.save_script(dr.script())  # nothing changed: nothing to go back to
            self.assertTrue(ds.view(dr)["canUndo"])
            dr.undo()
            self.assertEqual(dr.script()["title"], "二")
            dr.undo()
            self.assertFalse(ds.view(dr)["canUndo"])
            with self.assertRaises(ds.Problem):
                dr.undo()

    def test_the_change_command_saves_nothing(self):
        with tempfile.TemporaryDirectory() as t:
            ds.Drama(t).write("drama.json", self.d)
            r = subprocess.run([sys.executable, "-I", str(HERE.parent / "drama_shots.py"), "change", "--dir", t], input=json.dumps({"answer": "改好了", "remove": ["shot-2"]}).encode(), capture_output=True)
            v = json.loads(r.stdout)
            self.assertEqual((v["answer"], v["changes"]["removed"], len(v["drama"]["shots"])), ("改好了", ["shot-2"], 2))
            self.assertEqual(ds.Drama(t).script(), self.d)


class Asking(unittest.TestCase):
    """The two helpers that ask the AI, with a stand-in for it."""

    def setUp(self):
        os.environ["ANTHROPIC_API_KEY"] = "test"
        self.addCleanup(os.environ.pop, "ANTHROPIC_API_KEY", None)
        self.sent = []

    def ai(self, *replies):
        left = list(replies)

        def send(client, params):
            self.sent.append(params)
            return {"model": params["model"], "stop_reason": "end_turn", "content": [{"type": "text", "text": json.dumps(left.pop(0), ensure_ascii=False)}], "usage": {"input_tokens": 1000, "output_tokens": 100}}

        old = gs.call_api
        gs.call_api = send
        self.addCleanup(setattr, gs, "call_api", old)

    def test_a_change_that_does_not_fit_is_asked_again_once(self):
        import change_drama as cd

        d = ds.tidy(script(), "zh", "kling")
        self.ai({"remove": ["friend"]}, {"remove": ["friend", "shot-2"], "answer": "好"})
        r = cd.run({"drama": d, "change": "去掉朋友", "model": "claude-opus-5-5"}, wd.DEFAULT_PROMPT_FILE, str(HERE.parent.parent / "prompts/drama_change.md"), lambda t: None)
        self.assertEqual(json.loads(r["reply_json"])["answer"], "好")
        self.assertEqual(r["usage"]["input_tokens"], 2000)
        self.assertIn("someone who does not exist: friend", self.sent[1]["messages"][0]["content"])
        self.assertIn('"number": 2', self.sent[0]["messages"][0]["content"])
        self.ai({"remove": ["friend"]}, {"remove": ["friend"]})
        with self.assertRaises(gs.Failure):
            cd.run({"drama": d, "change": "去掉朋友", "model": "claude-opus-5-5"}, wd.DEFAULT_PROMPT_FILE, str(HERE.parent.parent / "prompts/drama_change.md"), lambda t: None)

    def test_a_storyboard_that_cannot_be_used_is_asked_again_once(self):
        req = {"material": "x", "language": "zh", "seconds": 30, "model": "claude-opus-5-5"}
        good, empty = script(), {**script(), "shots": []}
        write = lambda **more: wd.run({**req, **more}, wd.DEFAULT_PROMPT_FILE, lambda t: None)
        self.ai(good)
        self.assertEqual((json.loads(write()["reply_json"]), len(self.sent)), (good, 1))
        self.assertEqual(self.sent[0]["output_config"]["format"]["schema"]["properties"]["shots"]["minItems"], 1)
        self.assertEqual(wd.schema([{}])["properties"]["shots"]["minItems"], 1)
        # No shots, a single one, someone who does not exist: once more, with the reason.
        ghost = {**good, "characters": []}
        for bad, why in ((empty, "has no shots"), ({**good, "shots": good["shots"][:1]}, "only one shot"), (ghost, "does not exist")):
            self.sent.clear()
            self.ai(bad, good)
            r = write()
            self.assertEqual((json.loads(r["reply_json"]), r["usage"]["input_tokens"], len(self.sent)), (good, 2000, 2), why)
            self.assertIn(why, self.sent[1]["messages"][0]["content"])
        # Never a third time; the app says what is wrong.
        self.sent.clear()
        self.ai(empty, empty, good)
        self.assertEqual((json.loads(write()["reply_json"])["shots"], len(self.sent)), ([], 2))
        # A script of one shot is one; in a series people may come from the series.
        self.sent.clear()
        self.ai({**good, "shots": good["shots"][:1]}, ghost)
        write(follow=True)
        write(series={"name": "s"})
        self.assertEqual(len(self.sent), 2)

    def test_a_look_says_what_is_wrong_and_how_to_draw_it(self):
        import check_drama as ck

        with tempfile.NamedTemporaryFile(suffix=".jpg") as f:
            f.write(b"jpeg")
            f.flush()
            req = {"language": "zh", "want": {"picture": "x"}, "facts": ["Speech recognition heard: \"啊\"."], "images": [{"label": "The finished picture", "file": f.name}]}
            prompt = str(HERE.parent.parent / "prompts/drama_check.md")
            self.ai({"seen": "", "fine": False, "why": "店员站错了", "fix": "The clerk stands behind the table."}, {"seen": "", "fine": True, "why": "x", "fix": "y"})
            a = ck.run(req, prompt, lambda t: None)
            self.assertEqual((a["fine"], a["why"], a["fix"]), (False, "店员站错了", "The clerk stands behind the table."))
            a = ck.run(req, prompt, lambda t: None)
            self.assertEqual((a["fine"], a["why"], a["fix"]), (True, "", ""))
        self.assertEqual([b["type"] for b in self.sent[0]["messages"][0]["content"]], ["text", "image", "text"])


class Looking(Money):
    """The run with a judge. The money tests above run here again with one that finds all fine."""

    def judge(self, *wrong, times=99):
        seen = []

        def look(item, name):
            seen.append(name)
            bad = item["id"] in wrong and sum(n.startswith(item["id"] + "-") for n in seen) <= times
            return {"ok": not bad, "why": "错了" if bad else "", "fix": "Only the clerk holds eggs." if bad else ""}

        self.seen = seen
        return look

    def run_stage(self, stage, limit=100.0, again=None, only=None, judge=None):
        dr, events = ds.Drama(self.dir), []
        return ds.Run(dr, ds.Fal("secret-key"), limit, events.append, judge or self.judge()).go(stage, again, only), events

    def test_a_wrong_picture_is_drawn_again_before_others_are_drawn_from_it(self):
        self.run_stage("cast")
        end, _ = self.run_stage("pictures", judge=self.judge("picture-shot-1", times=1))
        self.assertTrue(end["ok"])
        self.assertEqual(self.seen[:2], ["picture-shot-1-1.png", "picture-shot-1-2.png"])
        self.assertEqual(len(self.seen), 4)
        self.assertIn("Only the clerk holds eggs.", Fake.posts[3][1]["prompt"])
        self.assertNotIn("Only the clerk", Fake.posts[2][1]["prompt"])
        self.assertEqual({k: v for k, v in self.states().items() if k.startswith("picture")}, {f"picture-shot-{n}": "done" for n in (1, 2, 3)})

    def test_it_stops_after_two_more_tries_and_says_what_is_wrong(self):
        self.run_stage("cast")
        self.run_stage("pictures", judge=self.judge("picture-shot-2"))
        self.assertEqual(sum(n.startswith("picture-shot-2") for n in self.seen), 3)
        i = next(i for i in ds.view(ds.Drama(self.dir))["items"] if i["id"] == "picture-shot-2")
        self.assertEqual((i["state"], i["check"]), ("done", {"ok": False, "why": "错了"}))

    def test_drawing_again_stays_within_the_confirmed_price(self):
        self.run_stage("cast")
        end, _ = self.run_stage("pictures", 0.24, judge=self.judge("picture-shot-1"))
        self.assertTrue(end["ok"], end)
        self.assertEqual(len(self.seen), 3)

    def test_a_wrong_shot_is_marked_and_not_filmed_again(self):
        self.stills()
        n = len(Fake.posts)
        end, _ = self.run_stage("shots", judge=self.judge("shot-2"))
        self.assertTrue(end["ok"])
        self.assertEqual(len(Fake.posts), n + 3)

    def test_a_few_chosen_shots(self):
        self.stills()
        end, _ = self.run_stage("shots", only=["shot-1", "shot-3"])
        self.assertTrue(end["ok"])
        s = self.states()
        self.assertEqual((s["shot-1"], s["shot-2"], s["shot-3"]), ("done", "none", "done"))

    def test_what_was_not_looked_at_is_looked_at_later(self):
        self.stills()
        dr = ds.Drama(self.dir)
        for k in ("picture-shot-1", "picture-shot-2"):
            dr.state["jobs"][k].pop("check")
        dr.state["jobs"]["picture-shot-3"]["check"] = {"ok": None, "why": "no key"}
        dr.save_state()
        end = ds.check(ds.Drama(self.dir), self.judge("picture-shot-2"), lambda e: None)
        self.assertEqual((end["checked"], end["wrong"]), (3, 1))
        self.assertEqual(ds.check(ds.Drama(self.dir), self.judge(), lambda e: None)["checked"], 0)


class Voices(Money):
    """`same_voice`: a voice is made once for each person who speaks on film. (The tests of the
    money rules run again with it.)"""

    def setUp(self):
        super().setUp()
        self.plain = ds.view(ds.Drama(self.dir))
        self.speak()

    def speak(self):
        ds.Drama(self.dir).write("drama.json", ds.tidy(script(same_voice=True), "zh", "kling"))
        folder = Path(self.dir) / "drama" / "voices"
        folder.mkdir(exist_ok=True)
        for v in self.voices_of():
            (folder / f"{v}.wav").write_bytes(b"RIFF" + v.encode())

    def voices_of(self):
        return [c["voice"] for c in ds.Drama(self.dir).script()["characters"]]

    def test_pictures_then_shots_each_paid_once(self):
        v = ds.view(ds.Drama(self.dir))
        self.assertEqual((v["price"]["cast"], v["price"]["pictures"]), (self.plain["price"]["cast"], self.plain["price"]["pictures"]))
        made = {i["id"]: i for i in v["items"]}
        self.assertAlmostEqual(made["shot-1"]["usd"], 0.196 * v["drama"]["shots"][0]["seconds"], 3)
        self.assertAlmostEqual(made["shot-3"]["usd"], 0.168 * 4, 3)
        self.assertEqual((made["shot-1"]["voices"], made["shot-3"]["voices"]), (["voice-owner"], []))
        self.stills()
        n = len(Fake.posts)
        end, _ = self.run_stage("shots", v["price"]["shots"])
        self.assertTrue(end["ok"], end)
        sent = Fake.posts[n:]
        voices = [b for e, b, _ in sent if e == ds.MAKE_VOICE]
        self.assertEqual(len(voices), 2)
        self.assertEqual({b["voice_url"] for b in voices}, {ds.inline(Path(self.dir) / "drama" / "voices" / f"{x}.wav", "audio/wav") for x in self.voices_of()})
        with_voice = [b for _, b, _ in sent if "elements" in b]
        self.assertEqual(len(with_voice), 2)
        for b in with_voice:
            e = b["elements"][0]
            self.assertTrue(e["voice_id"].startswith("v") and e["frontal_image_url"] == e["reference_image_urls"][0])
            self.assertIn("@Element1, ", b["prompt"])
        self.assertEqual(ds.view(ds.Drama(self.dir))["price"]["shots"], 0)
        self.run_stage("shots")
        self.assertEqual(len(Fake.posts), n + 5)

    def test_making_one_again_makes_only_that_one(self):
        self.stills()
        n = len(Fake.posts)
        # A shot alone comes with its voice; the next time the voice is there.
        end, _ = self.run_stage("shots", again="shot-1")
        self.assertTrue(end["ok"], end)
        self.assertEqual([e == ds.MAKE_VOICE for e, _, _ in Fake.posts[n:]], [True, False])
        self.run_stage("shots", again="shot-1")
        self.assertEqual(len(Fake.posts), n + 3)

    def test_an_unclear_sending_is_never_repeated_by_itself(self):
        self.stills()
        n = len(Fake.posts)
        Fake.vague = True
        self.run_stage("shots")
        Fake.vague = False
        self.run_stage("shots")
        s = self.states()
        # Neither the voices nor the shots that wait for them are sent on.
        self.assertEqual((s["voice-owner"], s["shot-1"]), ("unclear", "none"))
        self.assertEqual(len([p for p in Fake.posts[n:] if p[0] == ds.MAKE_VOICE]), 2)

    def test_a_shot_can_be_filmed_alone_before_the_others(self):
        self.stills()
        n = len(Fake.posts)
        end, _ = self.run_stage("shots", 1, "shot-2")
        self.assertTrue(end["ok"])
        self.assertEqual(len(Fake.posts), n + 2)
        s = self.states()
        self.assertEqual((s["voice-owner"], s["voice-friend"], s["shot-1"], s["shot-2"]), ("none", "done", "none", "done"))

    def test_an_edited_line_makes_only_its_shot_old(self):
        self.stills()
        self.run_stage("shots")
        d = ds.Drama(self.dir).script()
        d["shots"][1]["line"] = "花钱让人答题。"
        ds.Drama(self.dir).write("drama.json", ds.tidy(d, "zh", "kling"))
        self.assertEqual([k for k, v in self.states().items() if v != "done"], ["shot-2"])

    def test_a_refused_result_is_told_and_not_retried_by_itself_in_the_run(self):
        self.stills()
        n = len(Fake.posts)
        Fake.fail = True
        end, _ = self.run_stage("shots")
        # What waits for a voice is not sent.
        self.assertEqual(sorted(end["problems"]), ["shot-3", "voice-friend", "voice-owner"])
        self.assertFalse(end["ok"])
        self.assertEqual(len(Fake.posts), n + 3)

    def test_another_voice_makes_its_shots_old(self):
        self.stills()
        self.run_stage("shots")
        dr = ds.Drama(self.dir)
        d = dr.script()
        d["characters"][0]["voice"] = "zf_099"
        dr.write("drama.json", d)
        s = self.states()
        self.assertEqual((s["voice-owner"], s["shot-1"], s["shot-2"], s["shot-3"], s["character-owner"]), ("old", "old", "done", "done", "done"))
        end, _ = self.run_stage("shots")
        self.assertIn("could not be made", str(end["problems"]))

    def test_seedance_has_none(self):
        d = ds.tidy(script(same_voice=True), "zh", "seedance")
        self.assertNotIn("voice", {j["kind"] for j in ds.jobs(d)})

    def test_a_picture_too_old_at_the_service_is_sent_from_here(self):
        self.stills()
        dr = ds.Drama(self.dir)
        for j in dr.state["jobs"].values():
            j["at"] = 1.0
        dr.save_state()
        n = len(Fake.posts)
        self.run_stage("shots")
        shots = [b for e, b, _ in Fake.posts[n:] if e != ds.MAKE_VOICE]
        self.assertTrue(all(b["start_image_url"].startswith("data:image/png;base64,") for b in shots))


def recording(folder, name, seconds):
    f = Path(folder) / "drama" / "speech" / name
    f.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(f), "wb") as w:
        w.setparams((1, 2, 8000, 0, "NONE", ""))
        w.writeframes(b"\0\0" * round(8000 * seconds))


class Presenter(Money):
    """One person speaks to the viewer: a still moved to their free voice. (The tests of the money
    rules run again with the last shot made so.)"""

    LINE = "大家好，我来告诉你三件事。"

    def setUp(self):
        super().setUp()
        raw = script()
        raw["shots"][2].update(see="present", speaker="owner", line=self.LINE, characters=["owner", "friend"])
        for s in raw["shots"][:2]:
            s["see"] = "film"
        self.put(raw)
        recording(self.dir, self.name(), 4.2)

    def put(self, raw):
        ds.Drama(self.dir).write("drama.json", ds.tidy(raw, "zh", "kling"))

    def name(self):
        return ds.speech_name(ds.Drama(self.dir).script()["characters"][0]["voice"], self.LINE)

    def test_it_is_made_from_the_still_and_the_voice(self):
        d = ds.Drama(self.dir).script()
        s = d["shots"][2]
        self.assertEqual((s["see"], s["presenter"], s["characters"]), ("film", True, ["owner"]))
        self.stills()
        item = next(i for i in ds.view(ds.Drama(self.dir))["items"] if i["id"] == "shot-3")
        # By the recording's length, rounded up.
        self.assertAlmostEqual(item["usd"], 0.115 * 5, 4)
        self.assertEqual(item["speech"], {"name": self.name(), "voice": d["characters"][0]["voice"], "line": self.LINE, "there": True})
        n = len(Fake.posts)
        end, _ = self.run_stage("shots", again="shot-3")
        self.assertTrue(end["ok"], end)
        (path, body, _), = Fake.posts[n:]
        self.assertEqual(path, "fal-ai/kling-video/ai-avatar/v2/pro")
        self.assertEqual(sorted(body), ["audio_url", "image_url", "prompt"])
        self.assertTrue(body["audio_url"].startswith("data:audio/wav;base64,"))
        self.assertIn("looks straight into the camera", next(b["prompt"] for e, b, _ in Fake.posts if "bell" not in str(b) and "counter" in str(b)))
        # The video shows it as long as the recording is.
        old, ds.speech_parts = ds.speech_parts, lambda f, file, seconds, line, language: [(0.1, seconds - 0.2)]
        self.addCleanup(setattr, ds, "speech_parts", old)
        t = ds.timeline(ds.Drama(self.dir), "ffmpeg")["scenes"][2]
        self.assertEqual((t["duration_ms"], t["video"]["volume"], "narration" in t), (4200, 1, False))

    def test_without_the_recording_nothing_is_sent(self):
        self.stills()
        (Path(self.dir) / "drama" / "speech" / self.name()).unlink()
        n = len(Fake.posts)
        end, _ = self.run_stage("shots", again="shot-3")
        self.assertIn("could not be spoken", end["problems"]["shot-3"])
        self.assertEqual(len(Fake.posts), n)

    def test_another_line_voice_or_model_makes_it_old(self):
        self.stills()
        self.run_stage("shots")
        for change in (lambda d: d["shots"][2].update(line="别的话。"), lambda d: d["characters"][0].update(voice="zf_099"), lambda d: d.update(avatar="standard")):
            dr = ds.Drama(self.dir)
            before = dr.script()
            d = json.loads(json.dumps(before))
            change(d)
            self.put(d)
            s = self.states()
            self.assertEqual((s["shot-3"], s["shot-1"], s["picture-shot-3"]), ("old", "done", "done"))
            dr.write("drama.json", before)

    def test_it_can_wait_as_a_picture_and_needs_words(self):
        d = ds.Drama(self.dir).script()
        none = ds.as_filmed(d, "none")
        self.assertEqual((none["shots"][2]["see"], none["shots"][2]["presenter"]), ("draw", True))
        self.assertEqual(ds.as_filmed(none, "all")["shots"][2], d["shots"][2])
        none["shots"][2]["speaker"] = "narrator"
        self.assertFalse(ds.tidy(none, "zh", "kling")["shots"][2]["presenter"])
        d["shots"][2]["line"] = ""
        with self.assertRaisesRegex(ds.Problem, "presenter"):
            ds.tidy(d, "zh", "kling")

    def test_the_ai_knows_it_as_a_kind_of_its_own(self):
        import change_drama as cd

        d = ds.Drama(self.dir).script()
        shown = json.loads(cd.shown(d))
        self.assertEqual([s["see"] for s in shown["shots"]], ["film", "film", "present"])
        self.assertNotIn("presenter", json.dumps(shown))
        new = ds.changed(d, {"shots": [shown["shots"][2], {**shown["shots"][0], "see": "present"}]})
        self.assertEqual(new["shots"][2], d["shots"][2])
        self.assertTrue(new["shots"][0]["presenter"])

    def test_pictures_then_shots_each_paid_once(self):
        price = ds.view(ds.Drama(self.dir))["price"]["shots"]
        self.stills()
        n = len(Fake.posts)
        self.assertTrue(self.run_stage("shots", price)[0]["ok"])
        self.run_stage("shots")
        self.assertEqual((len(Fake.posts), ds.view(ds.Drama(self.dir))["price"]["shots"]), (n + 3, 0))

    # The third shot has a line here.
    def test_an_edited_line_makes_only_its_shot_old(self):
        self.stills()
        self.run_stage("shots")
        d = ds.Drama(self.dir).script()
        d["shots"][1]["line"] = "花钱让人答题。"
        self.put(d)
        self.assertEqual([k for k, v in self.states().items() if v != "done"], ["shot-2"])


class GivenPictures(Money):
    """People and props as in the user's own pictures. (The tests of the money rules run again with
    a phone's screen as a prop.)"""

    def setUp(self):
        super().setUp()
        self.file("assets/me.jpg", b"me")
        self.file("assets/app.png", b"app")

    def file(self, name, data):
        f = Path(self.dir) / name
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_bytes(data)

    def give(self):
        dr = ds.Drama(self.dir)
        d = dr.script()
        d["characters"][0].update(image="assets/me.jpg", look="")
        d["props"] = [{"id": "app", "name": "手机", "image": "assets/app.png", "phone": True}]
        d["shots"][0]["props"] = ["app"]
        dr.write("drama.json", ds.tidy(d, "zh", "kling"))

    def test_they_cost_nothing_and_everything_is_drawn_from_them(self):
        self.give()
        v = ds.view(ds.Drama(self.dir))
        items = {i["id"]: i for i in v["items"]}
        self.assertEqual([(items[i]["state"], items[i]["file"], items[i]["own"]) for i in ("character-owner", "prop-app")], [("done", "assets/me.jpg", True), ("done", "assets/app.png", True)])
        self.assertEqual(v["price"]["cast"], 0.08)
        self.stills()
        cast, first = Fake.posts[0], next(b for e, b, _ in Fake.posts if e == ds.PICTURE_EDIT)
        self.assertIn("man, 35", cast[1]["prompt"])
        self.assertEqual(first["image_urls"][:2], [ds.inline(Path(self.dir) / "assets/me.jpg", "image/jpeg"), ds.inline(Path(self.dir) / "assets/app.png", "image/png")])
        self.assertIn("what the screen of a phone shows", first["prompt"])
        self.assertIn("exactly as in its reference image", first["prompt"])
        # Nobody looks at them again.
        self.assertEqual(ds.check(ds.Drama(self.dir), lambda i, f: {"ok": True}, lambda e: None)["checked"], 4)

    def test_people_behind_somebody_in_a_photo_stay_out_of_the_scenes(self):
        def asked():
            d = ds.Drama(self.dir).script()
            return {j["of"]: j["body"]["prompt"] for j in ds.jobs(d) if j["kind"] == "picture"}, d["shots"]
        before, _ = asked()
        self.assertFalse([p for p in before.values() if "stays out" in p or "not its people" in p])
        self.give()
        now, shots = asked()
        for s in shots:
            if s["id"] in now:
                who = s["characters"]
                self.assertIn(f"The only people in the new picture are {' and '.join(who)}," if len(who) > 1 else f"The only person in the new picture is {who[0]}," if who else "Nobody is in the new picture,", now[s["id"]])
        self.assertIn("the main person in reference image 1", now["shot-1"])

    def test_another_picture_makes_what_shows_it_old_and_without_it_the_drawn_one_is_back(self):
        self.stills()
        before = ds.Drama(self.dir).script()
        n = len(Fake.posts)
        self.give()
        s = self.states()
        self.assertEqual((s["character-owner"], s["picture-shot-1"]), ("done", "old"))
        ds.Drama(self.dir).write("drama.json", before)
        self.assertEqual(set(self.states()[k] for k in ("character-owner", "picture-shot-1", "picture-shot-2")), {"done"})
        self.assertEqual(len(Fake.posts), n)

    def test_a_replaced_file_makes_what_shows_it_old(self):
        self.give()
        self.stills()
        self.assertEqual(self.states()["picture-shot-1"], "done")
        self.file("assets/me.jpg", b"another")
        self.assertEqual(self.states()["picture-shot-1"], "old")

    def test_a_missing_picture_is_said(self):
        self.give()
        (Path(self.dir) / "assets/me.jpg").unlink()
        i = next(i for i in ds.view(ds.Drama(self.dir))["items"] if i["id"] == "character-owner")
        self.assertEqual((i["state"], i["file"]), ("failed", None))
        self.assertIn("Choose it again", i["why"])

    def test_a_look_is_needed_only_without_a_picture(self):
        self.give()
        d = ds.Drama(self.dir).script()
        self.assertEqual(d["props"][0]["look"], ds.AS_GIVEN)
        d["props"][0]["image"] = ""
        with self.assertRaisesRegex(ds.Problem, "no description"):
            ds.tidy(d, "zh", "kling")
        d["props"][0]["image"] = "../x.png"
        with self.assertRaises(ds.Problem):
            ds.tidy(d, "zh", "kling")

    def test_the_ai_gives_them_by_id_and_cannot_lose_them(self):
        import change_drama as cd

        self.give()
        files = [{"id": "file-1", "file": "assets/app.png", "name": "app.png", "kind": "image", "seconds": None}]
        d = ds.Drama(self.dir).script()
        shown = json.loads(cd.shown(d, files))
        self.assertEqual((shown["props"][0]["image"], shown["characters"][0]["image"]), ("file-1", "the user's own picture"))
        for x in ("", "the user's own picture"):
            new = ds.changed(d, ds.named({"characters": [{**shown["characters"][0], "about": "新", "image": x}]}, files, True))
            self.assertEqual((new["characters"][0]["image"], new["characters"][0]["about"]), ("assets/me.jpg", "新"))
        new = ds.changed(d, ds.named({"props": [{"id": "sign", "name": "牌", "about": "", "look": "a sign", "image": "file-1", "phone": False}]}, files, True))
        self.assertEqual((new["props"][1]["image"], new["props"][1]["phone"]), ("assets/app.png", False))
        props = wd.schema(files)["properties"]["props"]["items"]["properties"]
        self.assertIn("phone", props)
        self.assertNotIn("image", wd.schema([])["properties"]["props"]["items"]["properties"])


class ManyVideos(unittest.TestCase):
    """Series and versions: what is made goes on, what is paid is paid once."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.at = Path(self.tmp.name)

    def drama(self, name="one", raw=None, language="zh", made=True):
        dr = ds.Drama(self.at / name)
        d = ds.tidy(raw or script(), language, "kling")
        dr.write("drama.json", d)
        dr.files.mkdir(parents=True, exist_ok=True)
        if made:
            for i in dr.status(d):
                f = f"{i['id']}-1.{i['ext']}"
                (dr.files / f).write_bytes(i["id"].encode())
                # From what they are made of on.
                dr.state["jobs"][i["id"]] = {"status": "done", "key": next(x for x in dr.status(d) if x["id"] == i["id"])["key"], "file": f, "url": "u", "usd": i["usd"], "take": 1, "at": 1e12}
            dr.save_state()
        return dr

    def states(self, dr):
        return {i["id"]: i["state"] for i in ds.view(dr)["items"]}

    def test_the_next_video_has_the_same_people(self):
        dr = self.drama()
        self.assertEqual(set(self.states(dr).values()), {"done"})
        folder = self.at / "series"
        folder.mkdir()
        (folder / "series.json").write_text('{"name": "面馆", "jobs": {}}', encoding="utf-8")
        s = ds.keep_series(dr, folder)
        self.assertEqual((s["name"], [c["id"] for c in s["characters"]], sorted(s["jobs"])), ("面馆", ["owner", "friend"], ["character-friend", "character-owner"]))
        # The writer lists one of them with no look, uses the other without listing, and adds one.
        raw = script(characters=[{"id": "owner", "name": "someone", "look": ""}, {"id": "guest", "name": "客人", "look": "woman, 60"}], places=[])
        raw["shots"][2].update(characters=["guest"], speaker="guest", line="真好吃。")
        two = ds.Drama(self.at / "two")
        d = ds.tidy(ds.of_series(two, raw, folder, "zh"), "zh", "kling")
        two.save_script(d)
        self.assertEqual([(c["id"], c["name"]) for c in d["characters"]], [("owner", "老板娘"), ("guest", "客人"), ("friend", "朋友")])
        self.assertEqual([c["voice"] for c in d["characters"] if c["id"] != "guest"], [c["voice"] for c in dr.script()["characters"]])
        self.assertEqual((d["places"], d["narrator"]), (dr.script()["places"], dr.script()["narrator"]))
        s = self.states(ds.Drama(self.at / "two"))
        self.assertEqual((s["character-owner"], s["character-friend"], s["character-guest"]), ("done", "done", "none"))
        self.assertEqual((two.files / "character-owner-1.png").read_bytes(), b"character-owner")
        v = ds.view(ds.Drama(self.at / "two"))
        self.assertEqual((v["price"]["cast"], v["sentUsd"]), (0.08, 0))
        # The new one is kept too; those who are not in this video stay.
        self.assertEqual({c["id"] for c in ds.keep_series(ds.Drama(self.at / "two"), folder)["characters"]}, {"owner", "friend", "guest"})
        kept = json.loads((folder / "series.json").read_text(encoding="utf-8"))
        self.assertEqual(sorted(kept["jobs"]), ["character-friend", "character-owner"])
        self.assertEqual(len(list((folder / "files").iterdir())), 2)

    def test_own_pictures_go_along_with_a_series(self):
        raw = script()
        raw["characters"][0]["image"] = "assets/me.jpg"
        (self.at / "one" / "assets").mkdir(parents=True)
        (self.at / "one" / "assets" / "me.jpg").write_bytes(b"me")
        dr = self.drama(raw=raw)
        folder = self.at / "series"
        folder.mkdir()
        (folder / "series.json").write_text('{"name": "x", "jobs": {}}', encoding="utf-8")
        ds.keep_series(dr, folder)
        two = ds.Drama(self.at / "two")
        next_one = script()
        next_one["characters"][0]["id"] = "owner"
        d = ds.tidy(ds.of_series(two, next_one, folder, "zh"), "zh", "kling")
        two.save_script(d)
        image = d["characters"][0]["image"]
        self.assertTrue(image.startswith("assets/drama/own-character-owner-") and image.endswith(".jpg"))
        self.assertEqual((self.at / "two" / image).read_bytes(), b"me")
        self.assertEqual(self.states(ds.Drama(self.at / "two"))["character-owner"], "done")

    def test_the_writer_is_told_of_the_series(self):
        req = {"material": "老板娘涨价了", "language": "zh", "seconds": 30, "model": "m", "effort": "low", "series": {"name": "面馆", "characters": [{"id": "owner", "name": "老板娘", "look": "woman, 38"}], "props": [], "places": [{"id": "shop", "look": "small shop"}], "episodes": [{"title": "第一集", "text": "没人来。"}]}}
        said = json.dumps(wd.request_params(req, "x"), ensure_ascii=False)
        for w in ("面馆", "id owner, 老板娘: woman, 38", "id shop: small shop", "第一集: 没人来。"):
            self.assertIn(w, said)
        self.assertNotIn("<series>", json.dumps(wd.request_params({**req, "series": None}, "x")))

    def test_another_shape_keeps_the_people(self):
        dr = self.drama()
        ds.version(dr, {"format": "landscape"})
        dr = ds.Drama(self.at / "one")
        s = self.states(dr)
        self.assertEqual({v for k, v in s.items() if k.startswith("character")}, {"done"})
        self.assertEqual({v for k, v in s.items() if "shot" in k}, {"old"})
        self.assertEqual(ds.view(dr)["sentUsd"], 0)

    def test_another_language_changes_voices_and_model(self):
        dr = self.drama()
        ds.version(dr, {"language": "ja"})
        d = ds.Drama(self.at / "one").script()
        self.assertEqual((d["model"], d["characters"][0]["voice"][:2], d["characters"][1]["voice"][:2]), ("seedance", "jf", "jm"))

    def test_words_are_replaced_where_they_stand_alone(self):
        d = ds.tidy(script(), "zh", "kling")
        d["shots"][0].update(line="周三5折，15元起，5.5元也行。", big="Buy 5 now")
        d["shots"][1]["line"] = "红店和绿店"
        x = ds.said_otherwise(d, [("5", "8"), ("周三", "周五"), ("红店", "绿店"), ("绿店", "红店")])
        self.assertEqual((x["shots"][0]["line"], x["shots"][0]["big"], x["shots"][1]["line"]), ("周五8折，15元起，5.5元也行。", "Buy 8 now", "绿店和红店"))
        self.assertEqual(x["shots"][0]["id"], d["shots"][0]["id"])

    def test_a_video_for_each_row(self):
        raw = script()
        raw["shots"][1].update(see="draw", speaker="narrator", line="周三全场八折。")
        dr = self.drama(raw=raw)
        table = [["周五", "买一送一", "x"], ["周三", "全场八折", "x"], ["周日", "", "x"], ["周六", "送" * 400, "x"]]
        r = ds.rows(dr, ["日子", "优惠", "店"], table)
        self.assertEqual((r["base"], [c["find"] for c in r["columns"]], r["columns"][0]["uses"]), (1, ["周三", "全场八折", ""], ["shot-2"]))
        self.assertEqual([x["same"] for x in r["rows"]], [False, True, False, False])
        self.assertEqual(r["rows"][0]["title"], "周五")
        twice = ds.rows(dr, ["城市", "日子", "优惠"], [["北京", "周三", "全场八折"], ["北京", "周五", "全场八折"], ["北京", "周五", "半价"]])
        self.assertEqual([x["title"] for x in twice["rows"]], ["周三 全场八折", "周五 全场八折", "周五 半价"])
        # Only words are said differently: nothing is drawn again.
        self.assertEqual((r["rows"][0]["why"], r["rows"][0]["usd"]), (None, 0))
        self.assertIn("优惠", r["rows"][2]["why"])
        self.assertTrue(r["rows"][3]["why"])
        self.assertEqual(ds.rows(dr, ["日子", "优惠", "店"], table, ["", "八折", ""])["columns"][1]["uses"], ["shot-2"])
        ds.version(dr, {"replace": [["周三", "周五"], ["全场八折", "买一送一"]]})
        self.assertEqual(ds.Drama(self.at / "one").script()["shots"][1]["line"], "周五买一送一。")


class Hearing(unittest.TestCase):
    def test_a_voice_that_goes_on_to_the_end_is_cut_off(self):
        self.assertTrue(ds.cut_off([-45] * 20 + [-20] * 20))
        self.assertFalse(ds.cut_off([-45] * 20 + [-20] * 15 + [-40] * 5))
        # A crowd that is loud all the time.
        self.assertFalse(ds.cut_off([-22, -20] * 20))
        self.assertFalse(ds.cut_off([]))

    def test_figures_and_marks_do_not_matter(self):
        self.assertEqual(ds.bare("1月1号到7号！"), ds.bare("一月一号，到七号"))

    def test_the_local_facts_hold_without_the_ai(self):
        with tempfile.TemporaryDirectory() as t:
            dr = ds.Drama(t)
            d = ds.tidy(script(), "zh", "kling")
            dr.write("drama.json", d)
            j = ds.Judge(dr)
            j.small = lambda f, out, vf: str(out)
            j.heard = lambda f, w: "今天天气很好"
            j.ask = lambda *a: {"ok": None, "why": "no key"}
            old, ds.levels = ds.levels, lambda f, p: [-45] * 20 + [-20] * 20
            self.addCleanup(setattr, ds, "levels", old)
            v = j(next(i for i in ds.jobs(d) if i["id"] == "shot-1"), "shot-1-1.mp4")
            self.assertIs(v["ok"], False)
            self.assertIn("cut off", v["why"])
            self.assertIn("differs from the line", v["why"])


def tones(parts, rate=48000):
    """A recording: (seconds, loud) after each other."""
    import math

    data = bytearray()
    for seconds, loud in parts:
        for n in range(round(seconds * rate)):
            data += round(9000 * math.sin(n / 12) if loud else 0).to_bytes(2, "little", signed=True)
    out = io.BytesIO()
    with wave.open(out, "wb") as w:
        w.setparams((1, 2, rate, 0, "NONE", ""))
        w.writeframes(bytes(data))
    return out.getvalue()


def moving(line, animation="look-away", **more):
    return {"see": "animate", "animation": animation, "texts": ["曝光", "关注？"], "speaker": "narrator" if line else "", "line": line, "cut": "cut", **more}


class Animated(Money):
    """Animated shots, and the studio voices."""

    def test_pictures_then_shots_each_paid_once(self):
        pass  # The money rules of drawn and filmed shots are not run a second time here.

    def put(self, shots, **more):
        d = ds.tidy({"title": "x", "mood": "playful", "characters": [], "places": [], "shots": shots, **more}, "zh", "kling")
        ds.Drama(self.dir).write("drama.json", d)
        return d

    def build(self):
        dr = ds.Drama(self.dir)
        return ds.timeline(dr, "ffmpeg")

    def test_a_song_goes_back_where_it_sounds_the_same(self):
        # Four parts of 32 beats: A B A C. Longer by 60 beats: from the end of the second A to the end of the first.
        part = lambda k: [[1.0 if n == (k + b // 4 * k) % 12 else 0.0 for n in range(12)] + [k / 4, 1] for b in range(32)]
        song = part(1) + part(2) + part(1) + part(3)
        at, back, times = ds.da.longer(song, 60)
        self.assertEqual((back, times), (64, 1))
        self.assertTrue(72 <= at <= 88, at)
        self.assertGreaterEqual(ds.da.longer(song, 600)[1] * ds.da.longer(song, 600)[2], 600)
        self.assertIsNone(ds.da.longer(song[:20], 60))

    def test_a_recording_is_cut_where_its_lines_end(self):
        # Real pauses: many sentences are followed by one as long as that after a line.
        lines = [
            "もし、みんなが自分から動画を見たくなったら？しかも最後まで。",
            "商品を紹介する短い動画に、クイズを何問か付けて投稿します。",
            "「クイズでおトク」では、参加する人を「学者」と呼びます。動画を見たら挑戦です。",
            "正解すれば、報酬がもらえます。何を贈るかは、あなたが決めます。",
            "スキップしていては、合格できません。報酬はどれも、本当に理解した人に届きます。",
            "ちゃんと見る。勝ちたいから、最後まで見ます。",
            "本物の人。報酬は少しだけ、受け取りはお店で、ロボットには何の得もありません。",
            "届けたい人に。誰に挑戦してもらうかは、あなたが選べます。",
            "答えが見える。何が伝わり、何が伝わらなかったか、ひと目でわかります。",
        ]
        pauses = [
            (0.42, 0.8), (3.09, 3.73), (4.84, 5.61), (7.84, 7.98), (7.98, 8.43), (10.73, 11.45),
            (12.54, 12.94), (13.92, 14.31), (15.38, 16.35), (17.93, 18.6), (19.41, 19.73), (20.85,
            21.75), (22.76, 23.02), (24.04, 24.91), (25.97, 26.28), (27.23, 27.91), (28.85, 29.27),
            (31.49, 32.3), (32.95, 33.75), (34.44, 34.75), (35.81, 36.77), (37.6, 38.66), (39.95,
            40.52), (41.67, 42.24), (44.16, 45.2), (46.12, 46.79), (48.49, 48.87), (49.97, 50.76),
            (51.62, 52.39), (53.36, 53.75), (55.21, 55.71), (56.77, 57.26),
        ]
        gaps = ds.da.between(lines, pauses, pauses[0][1], 56.77, lambda x: ds.da.said_seconds(x, "ja"))
        self.assertEqual([a for a, _ in gaps], [4.84, 10.73, 17.93, 24.04, 31.49, 35.81, 44.16, 49.97])
        self.assertEqual(ds.da.sentences('It costs 3.5 dollars. "Really?" Yes.'), ["It costs 3.5 dollars.", ' "Really?"', " Yes."])
        self.assertEqual(ds.da.sentences("……うん、答えられない。"), ["……うん、答えられない。"])

    def test_the_catalogue_is_the_renderers(self):
        here = HERE.parent
        self.assertEqual((here / "animations.json").read_bytes(), (here.parents[3] / "remotion-renderer/src/animations/catalog.json").read_bytes())
        for a in ds.da.ANIMATIONS.values():
            at = [t for s in a["beats"] for c in s for t in c]
            self.assertEqual(at, sorted(at), a["id"])
            self.assertTrue(a["from"] < a["to"] and all(a["from"] <= t <= a["to"] + 0.05 for t in at) and all(a["from"] - 0.1 <= x[0] <= a["to"] + 0.1 for x in a["sfx"]), a["id"])
            self.assertLessEqual(len(a["sfx"]), 16)

    def test_what_is_wrong_is_said_and_older_storyboards_stay_as_they_are(self):
        with self.assertRaisesRegex(ds.Problem, "choose an animation"):
            self.put([moving("", "nothing")])
        with self.assertRaisesRegex(ds.Problem, "not a picture"):
            self.put([moving("", pics=["../x.png"])])
        d = self.put([moving("", texts=["曝光"])])
        s = d["shots"][0]
        self.assertEqual((s["texts"], s["pics"], s["caps"], s["seconds"]), (["曝光", ""], [""], False, 3))
        # Another kind for now: it remembers the animation.
        back = ds.tidy({**d, "shots": [{**s, "see": "text", "big": "x"}]}, "zh", "kling", d)["shots"][0]
        self.assertEqual((back["animation"], back["texts"]), ("look-away", ["曝光", ""]))
        self.assertNotIn("animation", ds.tidy(script(), "zh", "kling")["shots"][0])
        self.assertNotIn("music", ds.tidy(script(), "zh", "kling"))

    def test_the_movements_fall_on_the_words(self):
        a = ds.da.ANIMATIONS["look-away"]
        said = ds.da.cues(a, "你花钱买的是曝光。不是关注。", "zh", [(0.0, 3.0), (3.4, 4.4)])
        self.assertEqual([t for t, _ in said], [t for s in a["beats"] for c in s for t in c])
        self.assertEqual([m for _, m in said], [0.0, 3.0, 3.4, 4.4])
        # Built otherwise: only the whole is fitted.
        self.assertEqual(len(ds.da.cues(a, "买的是曝光", "zh", [(0.0, 3.0)])), 2)
        self.assertEqual(ds.da.here(a, said, 5.0, a["to"]), 5.0)
        self.assertAlmostEqual(ds.da.here(a, said, 5.0, a["beats"][1][0][0]), 3.4)

    def test_a_recording_makes_the_shot_and_a_free_voice_is_spoken_first(self):
        d = self.put([moving("你花钱买的是曝光。不是关注。"), moving("", "name-card", texts=["名字"])])
        dr = ds.Drama(self.dir)
        t = self.build()
        s = t["scenes"][0]
        self.assertTrue(s["layers"][0]["cue_parts"])
        self.assertEqual((s["narration"]["voice"], s["auto_subtitles"]), (d["narrator"], False))
        want = dr.to_speak(d)
        self.assertEqual([x["voice"] for x in want], [d["narrator"]])
        file = Path(self.dir) / "drama" / "speech" / want[0]["name"]
        file.parent.mkdir(parents=True)
        file.write_bytes(tones([(0.3, 0), (2.0, 1), (0.4, 0), (1.0, 1), (0.3, 0)]))
        self.assertEqual(ds.Drama(self.dir).to_speak(d), [])
        t = self.build()
        s, end = t["scenes"]
        self.assertTrue((Path(self.dir) / s["audio"]["source"]).is_file())
        self.assertNotIn("narration", s)
        layer = s["layers"][0]
        self.assertEqual(layer["cues"][0][0], 13.77)
        self.assertAlmostEqual(layer["cues"][2][1] - layer["cues"][0][1], 2400, delta=60)
        # The animation's own rest after the last word is kept.
        self.assertAlmostEqual(s["duration_ms"] - layer["cues"][-1][1], 760, delta=60)
        self.assertEqual((end["transition_in"]["kind"], end["duration_ms"]), ("slide_up", 8000))
        self.assertTrue(s["sfx"] and all(0 <= x["at_ms"] < s["duration_ms"] for x in s["sfx"]))
        self.assertEqual(t["subtitles"], [])

    def test_the_cuts_fall_on_the_users_song(self):
        self.put([moving(""), moving(""), moving("")], music={"file": "assets/song.mp3", "bpm": 120, "offset_ms": 100})
        t = self.build()
        at = 0
        for s in t["scenes"]:
            at += s["duration_ms"]
            self.assertAlmostEqual((at - 100) % 500, 0, delta=2)
        self.assertEqual(t["music"]["source"], "assets/song.mp3")
        self.assertEqual(ds.on_beat({}, 0, 9.03), 9.03)
        with self.assertRaises(ds.Problem):
            self.put([moving("")], music={"file": "/etc/x.mp3"})

    def test_a_studio_voice_says_its_lines_together_and_they_are_cut(self):
        lines = ["横幅广告？没人看。", "视频广告？全跳过。", "你买的是曝光。"]
        text = {"see": "text", "big": "x", "speaker": "narrator", "line": lines[1]}
        d = self.put([moving(lines[0]), text, moving(lines[2])], narrator="sm_xiao_tian_zh")
        v = ds.view(ds.Drama(self.dir))
        self.assertEqual([(i["id"], i["kind"], i["shots"]) for i in v["items"]], [("say-shot-1", "say", ["shot-1", "shot-2", "shot-3"])])
        self.assertEqual(v["price"]["voices"], 0.01)
        # Until then the free voice is heard.
        self.assertTrue(all(ds.VOICE.fullmatch(x["voice"]) and not ds.studio(x["voice"]) for x in v["toSpeak"]))
        self.assertFalse(ds.studio(self.build()["scenes"][1]["narration"]["voice"]))
        Fake.sound = tones([(0.2, 0), (0.7, 1), (0.2, 0), (0.7, 1), (0.6, 0), (0.7, 1), (0.2, 0), (0.7, 1), (0.6, 0), (1.3, 1), (0.3, 0)])
        self.addCleanup(setattr, Fake, "sound", None)
        end, _ = self.run_stage("voices", 0.01)
        self.assertTrue(end["ok"], end)
        path, body, _ = Fake.posts[-1]
        self.assertEqual((path, body["voice"], body["text"]), (ds.SAY, "xiao_tian_zh", "\n\n".join(lines)))
        dr = ds.Drama(self.dir)
        long = [dr.spoken(ds.speech_name(d["narrator"], x)) for x in lines]
        for got, want in zip(long, (1.6, 1.6, 1.3)):
            self.assertAlmostEqual(got, want + 0.3, delta=0.12)
        t = self.build()
        self.assertTrue(all(s["audio"] for s in t["scenes"]))
        # A text shot has subtitles, from the recording's own pauses.
        self.assertEqual([c["text"] for c in t["subtitles"]], ["视频广告？", "全跳过"])
        self.assertEqual(ds.view(dr)["price"]["voices"], 0)
        # Another line: only the voice is recorded again.
        self.put([moving(lines[0]), {**text, "line": "视频广告？也没人看。"}, moving(lines[2])], narrator="sm_xiao_tian_zh")
        self.assertEqual([i["state"] for i in ds.view(ds.Drama(self.dir))["items"]], ["old"])

    def test_lines_that_run_together_are_told(self):
        self.put([moving("一二三四五。"), moving("六七八九十。")], narrator="sm_xiao_tian_zh")
        Fake.sound = tones([(3.0, 1)])
        self.addCleanup(setattr, Fake, "sound", None)
        end, _ = self.run_stage("voices", 0.01)
        self.assertIn("run into each other", end["problems"]["say-shot-1"])

    def test_another_language_has_a_studio_voice_too(self):
        self.put([moving("你花钱买的是曝光。")], narrator="sf_ji_xin_zh")
        ds.version(ds.Drama(self.dir), {"language": "ja"})
        self.assertEqual(ds.Drama(self.dir).script()["narrator"], ds.STUDIO["ja"]["f"][0])

    def test_the_ai_knows_the_animations_and_cannot_lose_the_pictures(self):
        said = wd.rules(wd.DEFAULT_PROMPT_FILE)
        self.assertNotIn("{ANIMATIONS}", said)
        self.assertTrue(all(f"`{a}`" in said for a in ds.da.ANIMATIONS))
        files = [{"id": "file-1", "file": "assets/a.png", "kind": "image", "name": "a"}]
        d = ds.tidy(ds.named({"title": "x", "characters": [], "places": [], "shots": [moving("", "look-away", pics=["file-1"])]}, files), "zh", "kling")
        self.assertEqual(d["shots"][0]["pics"], ["assets/a.png"])
        self.assertTrue(ds.uses(d["shots"][0], "assets/a.png"))
        new = ds.changed(d, ds.named({"shots": [{"id": "shot-1", "texts": ["一", "二"], "pics": [""]}]}, []))
        self.assertEqual((new["shots"][0]["pics"], new["shots"][0]["texts"]), (["assets/a.png"], ["一", "二"]))


class Screens(unittest.TestCase):
    def png(self, folder, name, w, h):
        f = Path(folder) / "assets" / name
        f.parent.mkdir(exist_ok=True)
        f.write_bytes(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + w.to_bytes(4, "big") + h.to_bytes(4, "big"))

    def test_each_comes_on_with_its_words(self):
        with tempfile.TemporaryDirectory() as t:
            for n in "abc":
                self.png(t, n + ".png", 1170, 2532)
            s = {"line": "x", "screens": [{"file": "assets/a.png", "at": "全场八折", "phone": True}, {"file": "assets/b.png", "at": "满三百送一百", "phone": True}, {"file": "assets/c.png", "at": "羽绒服半价", "phone": True}]}
            said = [("周三会员日全场八折", 490), ("一月一号到七号", 2670), ("满三百送一百", 3900), ("羽绒服半价", 5270)]
            layers = ds.screen_layers(Path(t), s, 6.5, said)
            shown = [x for x in layers if x["kind"] == "image"]
            self.assertEqual([x["start_ms"] for x in shown], [800, 3900, 5270])
            self.assertEqual(shown[-1]["end_ms"], 6500)
            for x in shown:
                self.assertAlmostEqual(x["width"] * 1080 / (x["height"] * 1920), 1170 / 2532, places=2)
                self.assertLess(x["y"] + x["height"], 0.77)
            self.assertEqual(len(layers), 7)

    def test_without_words_they_share_the_time_and_leave_the_end_to_the_people(self):
        with tempfile.TemporaryDirectory() as t:
            self.png(t, "a.png", 1600, 900)
            layers = ds.screen_layers(Path(t), {"line": "", "screens": [{"file": "assets/a.png", "at": "", "phone": False}, {"file": "assets/gone.png", "at": "", "phone": True}]}, 4, [])
            self.assertEqual([x["id"] for x in layers], ["screen-dim", "screen-1"])
            self.assertEqual((layers[1]["start_ms"], layers[1]["end_ms"]), (800, 3300))
            self.assertLessEqual(layers[1]["width"], 0.861)


FILES = [
    {"id": "file-1", "file": "assets/shop.jpg", "name": "店面.jpg", "kind": "image", "width": 1200, "height": 1600, "frames": [{"at": 0, "file": "drama/files/file-1-1.jpg"}]},
    {"id": "file-2", "file": "assets/talk.mp4", "name": "talk.mp4", "kind": "video", "seconds": 12.4, "width": 1920, "height": 1080, "frames": [{"at": 1.5, "file": "drama/files/file-2-1.jpg"}, {"at": 7, "file": "drama/files/file-2-2.jpg"}],
     "said": [{"from": 0.5, "to": 3.5, "text": "大家好，我是老板。"}, {"from": 4.0, "to": 8.0, "text": "这家店开了二十年，从没涨过价。"}]},
]


class OwnFiles(unittest.TestCase):
    """The user's own pictures and clips, pages and tables in the box a video starts from."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.dr = ds.Drama(tmp.name)
        self.dr.write("files.json", FILES)
        (self.dir / "drama/files").mkdir()
        for f in FILES:
            for x in f["frames"]:
                (self.dir / x["file"]).write_bytes(b"jpeg")

    def raw(self):
        s = script()
        own = {"see": "own", "seconds": 4, "speaker": "", "line": "", "characters": [], "place": "", "picture": "", "action": "", "about": "老板说话"}
        s["shots"] = [{**s["shots"][0], "see": "film"}, {**own, "own": "file-2", "from": 3.8, "seconds": 5, "show": 4.4, "phone": True}, {**own, "own": "file-1", "from": 3}, {**own, "own": "file-9"}]
        s["files"] = [{"id": "file-1", "about": "店面的门口"}, {"id": "file-2", "about": "老板对着镜头说话"}]
        return s

    def test_the_writer_sees_the_files_and_no_path(self):
        req = {"material": "", "files": FILES, "dir": str(self.dir), "texts": [{"name": "example.com", "text": "满300送100"}], "learn": [{"name": "a.mp4", "text": "12 shots, 1.8 s each"}], "language": "zh", "seconds": 30, "model": "claude-opus-5-5"}
        (self.dir / "r.json").write_text(json.dumps(req))
        p = wd.request_params(wd.load_request(self.dir / "r.json"), "s")
        blocks = p["messages"][0]["content"]
        self.assertEqual([b["type"] for b in blocks], ["text", "text", "image", "text", "text", "image", "text", "image", "text"])
        told = "\n".join(b["text"] for b in blocks if b["type"] == "text")
        for part in ("file-2 (clip, 12.4 s, wide): talk.mp4", "[4-8] 这家店开了二十年", "file-1 (picture, upright)", "满300送100", "12 shots, 1.8 s each", "wrote no text"):
            self.assertIn(part, told)
        self.assertNotIn("assets/", told)
        self.assertNotIn(str(self.dir), told)
        shot = p["output_config"]["format"]["schema"]["properties"]["shots"]["items"]
        self.assertIn("own", shot["properties"]["see"]["enum"])
        # Without files there is no such kind of shot, and the message is plain text.
        p = wd.request_params({"material": "x", "language": "zh", "seconds": 30, "model": "m", "style": "tips"}, "s")
        self.assertNotIn("own", p["output_config"]["format"]["schema"]["properties"]["shots"]["items"]["properties"])
        self.assertIn(wd.STYLES["tips"], p["messages"][0]["content"])
        for bad in ({"style": "x"}, {"texts": [{"text": "x" * 40001}]}):
            (self.dir / "r.json").write_text(json.dumps({**req, **bad}))
            with self.assertRaises(gs.Failure):
                wd.load_request(self.dir / "r.json")

    def test_ids_become_files_inside_the_clip(self):
        d = ds.tidy(self.dr.take(self.raw()), "zh", "kling")
        self.assertEqual([(s["own"], s["from"], s["seconds"], s["show"], s["phone"]) for s in d["shots"][1:]], [("assets/talk.mp4", 3.8, 5, 4.4, False), ("assets/shop.jpg", 0, 4, 0, False), ("", 0, 4, 0, False)])
        self.assertEqual([f["about"] for f in self.dr.user_files()], ["店面的门口", "老板对着镜头说话"])
        self.assertEqual(ds.inside({"from": 10, "seconds": 5}, 12.4), {"from": 10, "seconds": 3, "show": 2.4})
        self.assertEqual(ds.inside({"from": 30, "seconds": 5}, 12.4), {"from": 0, "seconds": 5, "show": 0})
        with self.assertRaises(ds.Problem):
            ds.named({"shots": [{"own": "file-9"}]}, FILES, True)

    def test_a_clip_is_heard_with_subtitles_and_plays_from_its_place(self):
        for f in ("shop.jpg", "talk.mp4"):
            (self.dir / "assets" / f).parent.mkdir(exist_ok=True)
            (self.dir / "assets" / f).write_bytes(b"x")
        d = ds.tidy(self.dr.take(self.raw()), "zh", "kling")
        self.dr.write("drama.json", d)
        t = ds.timeline(self.dr, "ffmpeg")
        self.assertEqual((t["scenes"][1]["video"], t["scenes"][1]["duration_ms"]), ({"src": "assets/talk.mp4", "volume": 1, "trim_start_ms": 3800}, 4400))
        begin = t["scenes"][0]["duration_ms"]
        self.assertEqual("".join(c["text"] for c in t["subtitles"]), "这家店开了二十年从没涨过价")
        self.assertEqual(t["subtitles"][0]["start_ms"], begin + 200)
        self.assertLessEqual(t["subtitles"][-1]["end_ms"], begin + 4400)
        v = ds.view(self.dr)
        self.assertEqual([(f["id"], f["used"]) for f in v["files"]], [("file-1", 1), ("file-2", 1)])
        # The narrator over it: no subtitles of the clip.
        d["shots"][1].update(line="老板自己说。", speaker="narrator")
        self.dr.write("drama.json", ds.tidy(d, "zh", "kling"))
        self.assertEqual((ds.timeline(self.dr, "ffmpeg")["subtitles"], ds.timeline(self.dr, "ffmpeg")["scenes"][1]["video"]["volume"]), ([], 0.2))

    def test_a_change_in_words_can_use_them(self):
        import change_drama as cd

        d = ds.tidy(self.dr.take(self.raw()), "zh", "kling")
        told = cd.told(d, FILES, str(self.dir), "x")
        # Nobody has said what they show: they are looked at.
        self.assertEqual(sum(b["type"] == "image" for b in told), 3)
        self.assertEqual(sum(b["type"] == "image" for b in cd.told(d, self.dr.user_files(), str(self.dir), "x")), 0)
        shown = json.loads(cd.shown(d, FILES))["shots"]
        self.assertEqual([s.get("own") for s in shown], [None, "file-2", "file-1", None])
        new = ds.changed(d, ds.named({"shots": [{**shown[0], "see": "own", "own": "file-1"}, {**shown[3], "own": "", "about": "新的"}]}, FILES, True))
        self.assertEqual((new["shots"][0]["own"], new["shots"][3]["own"], new["shots"][3]["about"]), ("assets/shop.jpg", "", "新的"))


class Advice(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dr = ds.Drama(tmp.name)
        self.d = ds.tidy(mixed(), "zh", "kling")
        self.dr.write("drama.json", self.d)

    def tips(self):
        return ds.view(self.dr)["advice"]["tips"]

    def test_what_is_told_without_asking_anybody(self):
        self.assertEqual(self.tips(), [])
        s = self.d["shots"]
        s[2].update(line="", speaker="", seconds=9)
        s.insert(1, {**s[5], "id": "shot-9", "seconds": 5})
        s[-1].update(line="", speaker="", see="draw")
        s[4].update(see="draw", picture="x", caption="")
        self.dr.write("drama.json", ds.tidy(self.d, "zh", "kling"))
        self.dr.write("files.json", FILES)
        tips = self.tips()
        self.assertEqual([x["id"] for x in tips], ["long-shot-3", "film-shot-9", "remember", "files-1-2"])
        self.assertIn("{shot-3} stays on one picture for 9 seconds", tips[0]["text"])
        self.assertEqual((tips[0]["usd"], tips[1]["usd"], tips[3]["usd"]), (0, -0.84, None))
        self.assertIn("file-1, file-2", tips[3]["words"])
        # A page's picture is not missed.
        self.dr.write("files.json", [FILES[0], {**FILES[1], "page": True}])
        self.assertEqual(self.tips()[3]["id"], "files-1")
        self.dr.write("files.json", FILES)
        ds.tip(self.dr, "long-shot-3", False)
        self.assertEqual(shot_of(self.dr.script(), "shot-3")["seconds"], 4)
        ds.tip(self.dr, "remember", True)
        self.assertEqual([x["id"] for x in self.tips()], ["film-shot-9", "files-1-2"])
        self.assertFalse(ds.view(self.dr)["advice"]["looked"])
        self.dr.undo()
        self.assertIn("long-shot-3", [x["id"] for x in self.tips()])

    def test_the_ais_tips_are_made_with_one_click_while_they_fit(self):
        text = {**{k: v for k, v in shot_of(self.d, "shot-4").items() if k not in ("own", "phone", "from", "key", "screens")}, "id": "new", "after": "shot-6", "big": "周三 八折"}
        reply = {"good": "好开头", "tips": [
            {"text": "{shot-2} is long.", "change": {"shots": [{"id": "shot-2", "line": "花钱让人答题。", "after": ""}]}},
            {"text": "Say it again.", "change": {"shots": [text]}},
            {"text": "No such person.", "change": {"shots": [{"id": "shot-1", "characters": ["ghost"], "after": ""}]}},
            {"text": "Nothing.", "change": {"shots": []}},
        ]}
        ds.keep_advice(self.dr, reply, self.d)
        v = ds.view(self.dr)["advice"]
        self.assertEqual((v["good"], v["looked"], [x["id"] for x in v["tips"]]), ("好开头", True, ["ai-1", "ai-2"]))
        # Another shot was changed meanwhile: both still fit. Its own shot was: that one is gone.
        d = self.dr.script()
        d["shots"][0]["sound"] = "wind"
        self.dr.save_script(d)
        self.assertEqual(len(self.tips()), 2)
        ds.tip(self.dr, "ai-2", False)
        self.assertEqual(self.dr.script()["shots"][-1]["big"], "周三 八折")
        self.dr.undo()
        d["shots"][1]["line"] = "朋友说了别的。"
        self.dr.save_script(d)
        self.assertEqual([x["id"] for x in self.tips()], ["ai-2"])
        with self.assertRaises(ds.Problem):
            ds.tip(self.dr, "ai-1", False)

    def test_the_reviewer_gets_lengths_prices_and_the_text(self):
        import advise_drama as ad

        sent = []
        os.environ["ANTHROPIC_API_KEY"] = "test"
        self.addCleanup(os.environ.pop, "ANTHROPIC_API_KEY", None)
        old = gs.call_api
        gs.call_api = lambda client, params: sent.append(params) or {"model": params["model"], "stop_reason": "end_turn", "content": [{"type": "text", "text": '{"good":"x","tips":[]}'}], "usage": {"input_tokens": 1, "output_tokens": 1}}
        self.addCleanup(setattr, gs, "call_api", old)
        here = HERE.parent.parent / "prompts"
        r = ad.run({"drama": self.d, "lengths": {"shot-1": 4.2}, "usd": {"shot-1": 0.84}, "material": "周三八折", "model": "claude-opus-5-5"}, str(here / "drama.md"), str(here / "drama_advice.md"), lambda t: None)
        self.assertEqual(json.loads(r["reply_json"])["good"], "x")
        told = sent[0]["messages"][0]["content"]
        for part in ('"lasts": 4.2, "usd": 0.84', "周三八折", '"number": 2'):
            self.assertIn(part, told)

if __name__ == "__main__":
    unittest.main()
