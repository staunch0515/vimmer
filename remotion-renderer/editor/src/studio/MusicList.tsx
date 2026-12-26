// Vimmer's own music, in the storyboard's side panel: by feeling, each song to listen to and to
// use. The songs are free for any video, without a credit (public/assets/music/library).
import { useEffect, useMemo, useRef, useState } from "react";
import { AudioClip } from "../audioClip";
import { loadMusicLibrary, type LibraryTrack } from "../music";

/** What a song can feel like, and the library's tags that mean it. */
const FEELINGS: { id: string; name: string; tags: string[] }[] = [
  { id: "happy", name: "Happy", tags: ["happy"] },
  { id: "upbeat", name: "Upbeat", tags: ["upbeat", "energetic"] },
  { id: "hopeful", name: "Hopeful", tags: ["hopeful", "inspiring"] },
  { id: "playful", name: "Playful", tags: ["playful", "funny"] },
  { id: "warm", name: "Warm", tags: ["warm", "romantic"] },
  { id: "cool", name: "Cool", tags: ["cool", "funky", "jazzy"] },
  { id: "calm", name: "Calm", tags: ["calm", "reflective"] },
  { id: "epic", name: "Epic", tags: ["epic", "dramatic"] },
  { id: "tense", name: "Tense", tags: ["tense", "suspense", "dark"] },
];
const length = (ms: number | null) => (ms ? `${Math.floor(Math.round(ms / 1000) / 60)}:${String(Math.round(ms / 1000) % 60).padStart(2, "0")}` : "");

/** A file is named after its song, without what a file name may not have. */
const bare = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

type Props = {
  mood: string;
  /** The file the video plays now. */
  now: string | null;
  locked: boolean;
  audioUrl: (path: string) => string;
  onUse: (track: LibraryTrack) => void;
};

export const MusicList = ({ mood, now, locked, audioUrl, onUse }: Props) => {
  const [songs, setSongs] = useState<LibraryTrack[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [feeling, setFeeling] = useState<string | null>(() => FEELINGS.find((f) => f.tags.includes(mood))?.id ?? null);
  const [playing, setPlaying] = useState<string | null>(null);
  const audio = useRef<AudioClip | null>(null);

  useEffect(() => {
    let gone = false;
    void loadMusicLibrary().then((l) => {
      if (gone) return;
      if ("error" in l) setError(l.error);
      else setSongs(l.tracks.filter((t) => !t.placeholder && !l.missing.includes(t.id)));
    });
    const a = new AudioClip();
    a.onended = () => setPlaying(null);
    audio.current = a;
    return () => {
      gone = true;
      a.pause();
      audio.current = null;
    };
  }, []);

  const of = (id: string | null) => {
    const f = FEELINGS.find((x) => x.id === id);
    return (songs ?? []).filter((t) => !f || t.moods.some((m) => f.tags.includes(m)));
  };
  // The songs that are first of all like that come first.
  const shown = useMemo(() => {
    const f = FEELINGS.find((x) => x.id === feeling);
    const main = (t: LibraryTrack) => (f && f.tags.includes(t.moods[0]) ? 0 : 1);
    return [...of(feeling)].sort((a, b) => main(a) - main(b) || a.title.localeCompare(b.title));
  }, [songs, feeling]);

  const stop = () => {
    audio.current?.pause();
    setPlaying(null);
  };
  const listen = (t: LibraryTrack) => {
    const a = audio.current;
    if (!a) return;
    if (playing === t.id) return stop();
    a.pause();
    a.src = audioUrl(t.source);
    a.currentTime = 0;
    setPlaying(t.id);
    void a.play().catch(() => setPlaying((p) => (p === t.id ? null : p)));
  };

  if (error) return <div className="st-inline bad" role="alert">{error}</div>;
  if (!songs) return <span className="dim small-text">Loading…</span>;
  return (
    <div className="st-music" data-music-list>
      <div className="st-photo-cats" role="group" aria-label="Feeling">
        {[{ id: null, name: "All" }, ...FEELINGS].map((f) => (
          <button key={f.id ?? "all"} type="button" className={feeling === f.id ? "st-photo-cat active" : "st-photo-cat"} aria-pressed={feeling === f.id} data-music-feeling={f.id ?? "all"} onClick={() => setFeeling(f.id)}>
            {f.name} <span className="dim">{of(f.id).length}</span>
          </button>
        ))}
      </div>
      <ul className="st-music-songs">
        {shown.map((t) => {
          const used = !!now && [bare(t.title), bare(t.id)].includes(bare(now.split("/").pop()!.replace(/\.[^.]+$/, "")));
          return (
            <li key={t.id} data-music-song={t.id} className={used ? "used" : undefined}>
              <button type="button" className="btn small" aria-label={playing === t.id ? `Stop ${t.title}` : `Listen to ${t.title}`} data-music-listen onClick={() => listen(t)}>{playing === t.id ? "■" : "▶"}</button>
              <span className="st-music-name" title={t.moods.join(", ")}>{t.title} <span className="dim">{length(t.duration_ms)}</span></span>
              {used ? <span className="small-text">In use</span> : <button type="button" className="btn small" disabled={locked} data-music-use onClick={() => (stop(), onUse(t))}>Use</button>}
            </li>
          );
        })}
      </ul>
      <span className="dim small-text">Free to use in any video, without a credit.</span>
    </div>
  );
};
