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

    jobs, posts, refuse, vague, fail, polls = {}, [], None, False, False, 1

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
            return self.reply(200, None, b"file " + self.path.encode())
        i = self.path.split("/")[2]
        if self.path.endswith("/status"):
            Fake.jobs[i][0] += 1
            return self.reply(200, {"status": "COMPLETED" if Fake.jobs[i][0] > Fake.polls else "IN_PROGRESS"})
        if Fake.fail:
            return self.reply(422, {"detail": [{"msg": "content policy violation"}]})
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
        self.assertEqual(v["price"], {"cast": 0.16, "pictures": 0.24, "shots": 2.36})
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
        shot = Fake.posts[5]
        self.assertEqual(shot[0], "fal-ai/kling-video/v3/pro/image-to-video")
        self.assertIn("广告费花了三万", shot[1]["prompt"])
        self.assertTrue(shot[1]["start_image_url"].startswith(ds.BASE))
        self.assertEqual(ds.view(ds.Drama(self.dir))["price"], {"cast": 0, "pictures": 0, "shots": 0})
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
