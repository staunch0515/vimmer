import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { takeDrops } from "../editor/src/studio/drops.ts";
import { STYLES } from "../editor/src/studio/styles.ts";
import { evenBeat, animatedAs, addresses, isScript, secondsIn, shapeIn, kindOf, nameOfFile, newPerson, doubled, merged, propOf, usesOf, madeByVimmer, presented, shotsWith, asAddress, asFilmed, boxTokens, canFilmAlone, cents, filmUsd, remakeUsd, rowsChosen, type RowsPlan, changeText, changeUsd, choosable, minutes, newPropId, leftUsd, nextStep, phrases, planLater, seenAs, spare, speakerName, stills, takePlan, tipText, unchecked, wishOf, withoutProp, type DramaItem, type DramaScript, type DramaView } from "../editor/src/studio/drama.ts";

type State = DramaItem["state"];
const item = (id: string, kind: DramaItem["kind"], state: State): DramaItem => ({ id, kind, of: id, state, usd: 0.08, file: null, why: null });
const view = (s: { character?: State; prop?: State; picture?: State; a?: State; b?: State }, price = { cast: 0.16, pictures: 0.08, voices: 0, shots: 1.02 }) =>
  ({
    dir: "/p", drama: { model: "kling" }, seconds: 10, price, sentUsd: 0, models: [], built: false,
    items: [
      item("character-a", "character", s.character ?? "done"), item("prop-a", "prop", s.prop ?? "done"), item("picture-shot-1", "picture", s.picture ?? "done"),
      item("shot-1", "shot", s.a ?? "none"), item("shot-2", "shot", s.b ?? "none"),
    ],
  }) as unknown as DramaView;

test("the main button makes one stage at a time: people and props, scenes, shots", () => {
  assert.deepEqual(nextStep(view({ character: "none", prop: "none", picture: "none" })), { stage: "cast", usd: 0.16, label: "Draw the people and props" });
  // A prop that changed comes before the scenes drawn from it.
  assert.equal(nextStep(view({ prop: "old", picture: "old" }))?.stage, "cast");
  assert.deepEqual(nextStep(view({ picture: "none" })), { stage: "pictures", usd: 0.08, label: "Draw the scenes" });
  assert.deepEqual(nextStep(view({ a: "done", b: "failed" })), { stage: "shots", usd: 1.02, label: "Film the shots" });
  // Sent before a stop: picked up again without a new price.
  assert.equal(nextStep(view({ a: "done", b: "sent" }, { cast: 0, pictures: 0, voices: 0, shots: 0 }))?.usd, 0);
  assert.equal(nextStep(view({ a: "done", b: "done" })), null);
});

test("an unclear one is never part of the main button", () => {
  assert.equal(nextStep(view({ character: "unclear" })), null);
  assert.equal(nextStep(view({ prop: "unclear" })), null);
  assert.equal(nextStep(view({ picture: "unclear" })), null);
  assert.equal(nextStep(view({ a: "done", b: "unclear" })), null);
  assert.equal(nextStep(view({ a: "none", b: "unclear" }))?.stage, "shots");
});

test("a shot is filmed by itself once everything it is made from is there", () => {
  const can = (v: DramaView, id: string) => canFilmAlone(v, v.items.find((i) => i.id === id)!);
  assert.equal(can(view({}), "shot-2"), true);
  assert.equal(can(view({ a: "done" }), "shot-1"), false);
  assert.equal(can(view({ picture: "none" }), "shot-1"), false);
  assert.equal(can(view({ picture: "none" }), "picture-shot-1"), false);
  assert.equal(can(view({ prop: "old" }), "shot-1"), false);
});

test("what is still a picture, and what is still to pay", () => {
  assert.deepEqual(stills(view({ character: "old", a: "done", b: "old" })), []);
  assert.deepEqual(stills(view({ a: "done", b: "failed" })).map((i) => i.id), ["shot-2"]);
  assert.equal(leftUsd(view({})), 1.26);
  assert.equal(minutes(view({}), "shots"), 4);
  assert.equal(minutes(view({ character: "none", prop: "none" }), "cast"), 1);
});

test("how much is filmed changes only pictures and filmed shots, and the key shots are remembered", () => {
  const d = { characters: [{ id: "wang", name: "王大妈" }], shots: [{ see: "film", key: true }, { see: "draw", key: false }, { see: "text", key: false }, { see: "own", key: true }] } as unknown as DramaScript;
  const seen = (x: DramaScript) => x.shots.map((s) => s.see);
  assert.deepEqual(seen(asFilmed(d, "none")), ["draw", "draw", "text", "own"]);
  assert.deepEqual(seen(asFilmed(d, "all")), ["film", "film", "text", "own"]);
  assert.deepEqual(asFilmed(asFilmed(d, "all"), "key"), d);
  // A shot the user has filmed by hand is a key shot from then on.
  assert.deepEqual([seenAs("film"), seenAs("draw"), seenAs("text")], [{ see: "film", key: true, presenter: false }, { see: "draw", key: false }, { see: "text" }]);
  const said = (speaker: string) => speakerName(d, { speaker } as DramaScript["shots"][number]);
  assert.deepEqual([said("wang"), said("narrator"), said("")], ["王大妈", "Narrator", "Nobody speaks"]);
});

test("what Home asks for is planned once, in its project", () => {
  const request = { material: "x", follow: false, language: "zh", seconds: 45, format: "portrait", wish: "", model: "kling" } as const;
  planLater("/a", request);
  assert.deepEqual([takePlan("/b"), takePlan("/a"), takePlan("/a")], [null, request, null]);
});

test("a prop is added with an id of its own and leaves the shots when it is removed", () => {
  assert.equal(newPropId([]), "prop-1");
  assert.equal(newPropId([{ id: "prop-2", name: "", look: "" }]), "prop-3");
  assert.equal(newPropId([{ id: "sign", name: "", look: "" }, { id: "prop-3", name: "", look: "" }]), "prop-4");
  const d = { props: [{ id: "sign", name: "", look: "" }, { id: "bag", name: "", look: "" }], shots: [{ id: "shot-1", props: ["sign", "bag"] }, { id: "shot-2" }] } as unknown as DramaScript;
  const got = withoutProp(d, "sign");
  assert.deepEqual([got.props?.map((p) => p.id), got.shots[0].props, got.shots[1].props], [["bag"], ["bag"], undefined]);
});

test("some shots are chosen only when everything before them is made", () => {
  assert.deepEqual(choosable(view({ a: "done" })).map((i) => i.id), ["shot-2"]);
  assert.deepEqual(choosable(view({ a: "unclear", b: "old" })).map((i) => i.id), ["shot-2"]);
  assert.deepEqual(choosable(view({ picture: "old" })), []);
});

test("money: rounded up, with room to draw wrong pictures again but never to film again", () => {
  assert.deepEqual([cents(0.504), cents(0.5), cents(0.1 + 0.2)], [0.51, 0.5, 0.3]);
  assert.deepEqual([spare("pictures", 0.08, true), spare("pictures", 2.48, false), spare("cast", 0.08, false), spare("shots", 5, false)], [0.16, 1.24, 0.16, 0]);
  assert.equal(changeUsd(view({}, { cast: 0, pictures: 0, voices: 0, shots: 1 }), view({}, { cast: 0, pictures: 0.08, voices: 0, shots: 1.5 })), 0.58);
  assert.equal(changeUsd(view({}, { cast: 0, pictures: 0, voices: 0, shots: 1 }), view({}, { cast: 0, pictures: 0, voices: 0, shots: 0.5 })), 0);
});

test("what was made and not looked at, or could not be, is offered for a check", () => {
  const v = view({ a: "done", b: "none" });
  v.items[0].check = { ok: true };
  v.items[1].check = { ok: null, why: "Not checked" };
  assert.deepEqual(unchecked(v).map((i) => i.id), ["prop-a", "picture-shot-1", "shot-1"]);
});

test("a change is told by the numbers the user sees", () => {
  assert.deepEqual(phrases("周三会员日全场八折，满三百送一百，羽绒服半价！"), ["周三会员日全场八折", "满三百送一百", "羽绒服半价"]);
  const d = (ids: string[]) => ({ characters: [{ id: "wang", name: "王大姐", look: "" }], places: [{ id: "door", look: "" }], shots: ids.map((id) => ({ id })) }) as unknown as DramaScript;
  assert.deepEqual(changeText(d(["s1", "s2", "s3"]), d(["s9", "s1", "s3"]), { changed: ["wang", "door", "s3"], added: ["s9"], removed: ["s2"], moved: true }), ["Changed: “王大姐”, a place, shot 3", "Added: shot 1", "Removed: shot 2", "The order of the shots changed"]);
  assert.deepEqual(changeText(d([]), d([]), { changed: [], added: [], removed: [], moved: false }), []);
});

test("web addresses are found in a text and taken as people type them", () => {
  assert.deepEqual(addresses("看 https://quizbuks.com/biz/zh/。还有(http://a.cn/x?y=1), https://a.cn/x. https://a.cn/x"), ["https://quizbuks.com/biz/zh/", "http://a.cn/x?y=1", "https://a.cn/x"]);
  assert.deepEqual(["quizbuks.com/biz", " https://a.cn ", "红商场", "sale", "https://"].map(asAddress), ["https://quizbuks.com/biz", "https://a.cn", null, null, null]);
});

test("tips name the shots by their numbers, and the questions become a wish", () => {
  const d = { shots: [{ id: "shot-7" }, { id: "shot-2" }] } as unknown as DramaScript;
  assert.equal(tipText(d, "{shot-2} repeats {shot-7} and {shot-9}. Shots {shot-7} to {shot-2}"), "Shot 2 repeats shot 1 and ?. Shots 1 to 2");
  assert.equal(wishOf(" 附近的居民 ", ""), "It is for: 附近的居民");
  assert.equal(wishOf("", ""), "");
  const item = { source: "/a", name: "a", seconds: null, thumb: null, note: "", tokens: 2400, kind: "video" as const };
  assert.equal(boxTokens([{ ...item, learn: false }, { ...item, learn: true }]), 5900);
});

test("dropped files go to the box on top, and to the project when there is none", async () => {
  const drop: ((paths: string[]) => void)[] = [];
  const listen = async (on: (paths: string[]) => void) => (drop.push(on), () => void drop.splice(drop.indexOf(on), 1));
  const got: string[] = [];
  const send = () => [...drop].forEach((on) => on(["f"]));
  const project = takeDrops(listen, () => got.push("project"));
  const box = takeDrops(listen, () => got.push("box"), true);
  const home = takeDrops(listen, () => got.push("home"), true);
  await Promise.resolve();
  send();
  home();
  send();
  box();
  send();
  project();
  await Promise.resolve();
  send();
  assert.deepEqual(got, ["home", "box", "project"]);
});

test("the styles of the box are those the writer knows", () => {
  const python = readFileSync(new URL("../../rust-core/crates/vimmer-storyboard/scripts/write_drama.py", import.meta.url), "utf8");
  const known = [...python.split("STYLES = {")[1].split("\n}")[0].matchAll(/^ {4}"([\w-]+)":/gm)].map((m) => m[1]);
  assert.deepEqual(STYLES.map((s) => s.id).filter(Boolean).sort(), known.sort());
});

test("a shot is priced with the voices it still needs, each once", () => {
  const v = view({});
  const voice = (id: string, state: State): DramaItem => ({ ...item(id, "voice", state), usd: 0.007 });
  v.items.push(voice("voice-a", "none"), voice("voice-b", "done"));
  v.items.forEach((i) => i.kind === "shot" && ((i.usd = 0.9), (i.voices = ["voice-a", "voice-b"])));
  const shots = v.items.filter((i) => i.kind === "shot");
  assert.equal(filmUsd(v, [shots[0]]), 0.91);
  assert.equal(filmUsd(v, shots), 1.81);
  // Voices are part of filming: they hold up nothing, are not looked at and are not counted as shots.
  assert.equal(choosable(v).length, 2);
  assert.equal(canFilmAlone(v, shots[0]), true);
  assert.equal(nextStep(v)?.stage, "shots");
  assert.equal(unchecked(v).some((i) => i.kind === "voice"), false);
  assert.equal(minutes(v, "shots"), 4);
  v.items.find((i) => i.id === "voice-a")!.state = "unclear";
  assert.deepEqual([choosable(v).length, canFilmAlone(v, shots[0])], [0, false]);
});

test("another shape makes pictures and shots anew, not the people", () => {
  assert.equal(remakeUsd(view({ a: "done", b: "done" })), 0.32);
});

test("of a table all rows are made but the one that is there and those that cannot be", () => {
  const row = (part: object) => ({ title: "x", usd: 0, why: null, same: false, ...part });
  const plan = (uses: string[]): RowsPlan => ({ base: 0, columns: [{ name: "Day", find: "x", uses }], rows: [row({ same: true }), row({}), row({ why: "Nothing" }), row({})] });
  assert.deepEqual(rowsChosen(plan(["shot-1"])), [1, 3]);
  assert.deepEqual(rowsChosen(plan([])), []);
});

test("a shot becomes a presenter's, with somebody to speak it", () => {
  const shot = (id: string, more: object) => ({ id, see: "draw", key: false, own: "", phone: false, big: "", points: [], seconds: 4, place: "", characters: [], picture: "a street", action: "", speaker: "narrator", line: "你好。", sound: "", caption: "", cut: "cut", ...more });
  const d = { language: "zh", characters: [], props: [], places: [], shots: [shot("shot-1", {}), shot("shot-2", { see: "text", picture: "" })] } as unknown as DramaScript;
  const one = presented(d, "shot-1");
  assert.deepEqual([one.characters.map((c) => [c.id, c.voice]), kindOf(one.shots[0]), one.shots[0].speaker, one.shots[0].picture], [[["person-1", "zf_001"]], "present", "person-1", "person-1 stands in front and looks at the viewer, friendly, waist-up. Behind, a little blurred: a street"]);
  // The same person presents the next one; a text shot had no picture.
  const two = presented(one, "shot-2");
  assert.deepEqual([two.characters.length, two.shots[1].speaker, two.shots[1].picture.includes("person-1")], [1, "person-1", true]);
  // Only drawn for now it stays theirs; as an ordinary filmed shot it does not.
  assert.equal(kindOf({ ...two.shots[0], ...seenAs("draw") }), "draw");
  assert.equal(kindOf(asFilmed(asFilmed(two, "none"), "all").shots[0]), "present");
  assert.equal(kindOf({ ...two.shots[0], ...seenAs("film") }), "film");
  assert.equal(newPerson(two.characters, "en").id, "person-2");
});

test("where the storyboard uses a file, and one prop for each picture", () => {
  const d = { characters: [{ id: "a", image: "assets/me.jpg" }], props: [{ id: "p", image: "assets/app.png" }], shots: [{ see: "own", own: "assets/a.mp4" }, { see: "film", own: "", props: ["p"], screens: [{ file: "assets/app.png" }, { file: "assets/b.png" }] }, { see: "text", own: "", props: ["p"] }] } as unknown as DramaScript;
  const big = { characters: [{ id: "a", name: "Maya", image: "assets/me.jpg" }], music: { file: "assets/song.mp3" },
    props: [{ id: "p", name: "Phone", image: "assets/app.png" }, { id: "q", name: "Again", image: "assets/app.png" }, { id: "r", name: "", look: "a cup" }],
    shots: [{ id: "s1", see: "own", own: "assets/a.mp4" }, { id: "s2", see: "film", own: "", props: ["q", "r"], screens: [{ file: "assets/app.png" }] }, { id: "s3", see: "animate", own: "", pics: ["", "assets/a.jpg"] }, { id: "s4", see: "draw", own: "assets/a.jpg", props: ["p", "q"] }] } as unknown as DramaScript;
  const items = [{ id: "picture-s2", kind: "picture", of: "s2", file: "assets/drama/picture-s2-1.png" }, { id: "prop-r", kind: "prop", of: "r", file: "assets/drama/prop-r-1.png" }, { id: "prop-p", kind: "prop", of: "p", file: "assets/app.png", own: true }] as unknown as DramaItem[];
  const uses = (f: string) => usesOf(big, items, f);
  assert.deepEqual(uses("assets/me.jpg"), ["Maya"]);
  assert.deepEqual(uses("assets/app.png"), ["Prop “Phone”", "Prop “Again”", "Over shot 2"]);
  // Only what a shot shows now counts: shot 4 is drawn again and kept its old photo.
  assert.deepEqual([uses("assets/a.mp4"), uses("assets/a.jpg"), uses("assets/song.mp3"), uses("assets/new.jpg")], [["Shot 1"], ["Shot 3"], ["Music"], []]);
  assert.deepEqual([uses("assets/drama/picture-s2-1.png"), uses("assets/drama/prop-r-1.png")], [["Shot 2"], ["Prop “no name”"]]);
  assert.deepEqual([madeByVimmer("assets/drama/x.png"), madeByVimmer("assets/dramatic.png")], [true, false]);
  assert.equal(propOf(big, "assets/app.png")?.id, "p");
  // The one in more shots stays; a shot that had both has it once. Drawn props are left alone.
  assert.equal(doubled(big), 1);
  const one = merged(big);
  assert.deepEqual([one.props!.map((x) => x.id), one.shots.map((s) => s.props), doubled(one)], [["q", "r"], [undefined, ["q", "r"], undefined, ["q"]], 0]);
  assert.deepEqual(shotsWith(d, "p"), [2]);
  assert.equal(nameOfFile("/Users/x/red-mall_app 2.png"), "red mall app 2");
});

test("a script is told from material", () => {
  const yes = [
    "第一场\n王大妈：给我一袋。\n店员：好的。\n王大妈：谢谢。",
    "旁白：从前有一家店。\n旁白：没有客人。\n旁白：后来来了很多人。",
    'SCENE 1 — HOOK (0–8s)\nVisual: a desk.\nPRESENTER: "Quick question."\n\nSCENE 2\nPRESENTER (slowly):\n"Banner ads?"\n"Video ads?"',
  ];
  const no = [
    "", "面馆开业，全场八折。",
    "时间：1月1日\n地点：红商场四楼\n优惠：满300送100\n电话：123",
    "问：怎么领？\n答：扫码。\n问：几点？\n答：九点。",
    "Scene from our shop: nice.\nWe sell noodles.",
  ];
  assert.deepEqual([yes.map(isScript), no.map(isScript)], [yes.map(() => true), no.map(() => false)]);
  assert.deepEqual(["- 16:9, about 90 seconds", "9:16 竖屏", "16:9 or 9:16", "open 9:00"].map(shapeIn), ["landscape", "portrait", null, null]);
  assert.deepEqual([secondsIn("16:9, about 90 seconds, 7 scenes"), secondsIn("两人对话")], [90, null]);
});

test("studio voices are recorded before filming, and alone when nothing is filmed", () => {
  const v = view({}, { cast: 0, pictures: 0, voices: 0.02, shots: 1 });
  v.items.push({ ...item("say-shot-1", "say", "none"), usd: 0.012, shots: ["shot-1", "shot-2"] });
  assert.deepEqual(nextStep(v), { stage: "voices", usd: 0.02, label: "Record the voices" });
  assert.deepEqual([canFilmAlone(v, v.items[3]), choosable(v).length, unchecked(v).some((i) => i.kind === "say"), spare("voices", 0.02, false), leftUsd(v)], [false, 0, false, 0, 1.02]);
  v.items.at(-1)!.state = "done";
  assert.equal(nextStep(v)?.stage, "shots");
});

test("a shot that becomes an animation takes its words along; another animation keeps them", () => {
  const s = { see: "text", big: "周三八折", caption: "", points: ["满300送100"] } as unknown as Parameters<typeof animatedAs>[0];
  const a = animatedAs(s, "awake", 3, 0);
  assert.deepEqual(a, { see: "animate", animation: "awake", texts: ["周三八折", "满300送100", ""], pics: [] });
  assert.deepEqual(animatedAs({ ...s, ...a, pics: ["assets/a.png"] }, "look-away", 2, 1), { see: "animate", animation: "look-away", texts: ["周三八折", "满300送100"], pics: ["assets/a.png"] });
});

test("the beat of a song is exact to its end", () => {
  // Found to within 20 ms, at a tempo a little off, and wandering in its last bars.
  const beats_ms = Array.from({ length: 240 }, (_, k) => 1800 + (k * 60000) / 135 + ((k * 7) % 5) * 10 - 20 + (k > 200 ? (k - 200) * 15 : 0));
  const b = evenBeat({ bpm: 135.15, beats_ms: [900, ...beats_ms], downbeat: 1 });
  assert.ok(Math.abs(b.bpm - 135) < 0.06 && Math.abs(b.offset_ms - 1800) < 15, JSON.stringify(b));
});
