// The styles a video can start with: how the AI mixes the first storyboard (`STYLES` in
// write_drama.py says it to the AI). Everything can be changed afterwards.
import type { Seen } from "./drama";

export type StyleTile = { id: string; name: string; hint: string; shots: [Seen, number][] };

export const STYLES: StyleTile[] = [
  { id: "", name: "Let Vimmer decide", hint: "Fits your material", shots: [["film", 4], ["draw", 3], ["text", 3], ["film", 3], ["own", 4], ["text", 2]] },
  { id: "animated", name: "Animated ad", hint: "Bold moving pictures and a witty voice", shots: [["animate", 4], ["animate", 2], ["animate", 2], ["animate", 2], ["animate", 4], ["animate", 3], ["animate", 4]] },
  { id: "story", name: "Story", hint: "People, a turn, an ending", shots: [["film", 4], ["film", 3], ["draw", 2], ["film", 4], ["film", 3], ["text", 2]] },
  { id: "explain", name: "Explain", hint: "A narrator, with scenes that show it", shots: [["draw", 4], ["text", 2], ["draw", 4], ["draw", 3], ["text", 3], ["draw", 3]] },
  { id: "numbers", name: "By the numbers", hint: "Big figures and what they mean", shots: [["text", 3], ["draw", 3], ["text", 3], ["draw", 3], ["text", 3]] },
  { id: "before-after", name: "Before and after", hint: "Two pictures, one change", shots: [["own", 5], ["text", 1], ["own", 5], ["text", 2]] },
  { id: "talking", name: "Talking to camera", hint: "Your own takes, or a presenter", shots: [["own", 6], ["text", 1], ["own", 5], ["text", 1], ["own", 4]] },
  { id: "fast-cuts", name: "Fast cuts", hint: "Your clips, one after another", shots: [["own", 1], ["own", 1], ["own", 1], ["text", 1], ["own", 1], ["own", 1], ["film", 1], ["own", 1], ["text", 1]] },
  { id: "photo-story", name: "Photo story", hint: "Your pictures, slow and calm", shots: [["own", 4], ["own", 4], ["own", 4], ["own", 4], ["text", 2]] },
  { id: "product", name: "A product", hint: "What it is and what it is good for", shots: [["film", 3], ["own", 4], ["text", 2], ["own", 3], ["text", 2]] },
  { id: "tips", name: "Tips", hint: "Three to five, each with an example", shots: [["text", 1], ["draw", 3], ["text", 1], ["draw", 3], ["text", 1], ["draw", 3]] },
  { id: "invite", name: "Invitation", hint: "What, when and where", shots: [["film", 3], ["text", 4], ["draw", 2], ["text", 4]] },
  { id: "voices", name: "Voices", hint: "What real people say", shots: [["own", 5], ["text", 2], ["own", 5], ["text", 2]] },
];
/** Shown before "More styles". Six fill the rows whether two, three or six stand side by side. */
export const FIRST_STYLES = 6;
