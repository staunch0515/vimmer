import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { takeDrops } from "../editor/src/studio/drops.ts";
import { STYLES } from "../editor/src/studio/styles.ts";
import { addresses, asAddress, asFilmed, boxTokens, canFilmAlone, cents, changeText, changeUsd, choosable, minutes, newPropId, leftUsd, nextStep, phrases, planLater, seenAs, spare, speakerName, stills, takePlan, tipText, unchecked, wishOf, withoutProp, type DramaItem, type DramaScript, type DramaView } from "../editor/src/studio/drama.ts";

type State = DramaItem["state"];
const item = (id: string, kind: DramaItem["kind"], state: State): DramaItem => ({ id, kind, of: id, state, usd: 0.08, file: null, why: null });
const view = (s: { character?: State; prop?: State; picture?: State; a?: State; b?: State }, price = { cast: 0.16, pictures: 0.08, shots: 1.02 }) =>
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
  assert.equal(nextStep(view({ a: "done", b: "sent" }, { cast: 0, pictures: 0, shots: 0 }))?.usd, 0);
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
  assert.equal(minutes(view({}), "shots"), 8);
  assert.equal(minutes(view({ character: "none", prop: "none" }), "cast"), 1);
});

test("how much is filmed changes only pictures and filmed shots, and the key shots are remembered", () => {
  const d = { characters: [{ id: "wang", name: "王大妈" }], shots: [{ see: "film", key: true }, { see: "draw", key: false }, { see: "text", key: false }, { see: "own", key: true }] } as unknown as DramaScript;
  const seen = (x: DramaScript) => x.shots.map((s) => s.see);
  assert.deepEqual(seen(asFilmed(d, "none")), ["draw", "draw", "text", "own"]);
  assert.deepEqual(seen(asFilmed(d, "all")), ["film", "film", "text", "own"]);
  assert.deepEqual(asFilmed(asFilmed(d, "all"), "key"), d);
  // A shot the user has filmed by hand is a key shot from then on.
  assert.deepEqual([seenAs("film"), seenAs("draw"), seenAs("text")], [{ see: "film", key: true }, { see: "draw", key: false }, { see: "text" }]);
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
  assert.equal(changeUsd(view({}, { cast: 0, pictures: 0, shots: 1 }), view({}, { cast: 0, pictures: 0.08, shots: 1.5 })), 0.58);
  assert.equal(changeUsd(view({}, { cast: 0, pictures: 0, shots: 1 }), view({}, { cast: 0, pictures: 0, shots: 0.5 })), 0);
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
