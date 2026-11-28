// The editor's controls for components (components.ts): where a selected layer comes from (a
// shared layer, the scene's master, or the scene itself), the scope of an edit, and the actions:
// make shared, show in…, reset, detach, stop sharing; and on the Scene tab an instance's content
// (its master's slots), "Make a variant…" and "Make master…".
import type { Dispatch } from "react";
import { useState, useSyncExternalStore } from "react";
import type { Layer, MasterSlot, VideoTimeline } from "../../../src/types/timeline";
import {
  bindCount, detachInstance, detachShared, unbindCount, editScope, makeMaster, makeShared, makeVariant, masterLine, masterOf, provenance, resetInstance,
  resetInstanceLayer, resetShared, sameShape, setEditScope, setInstanceValues, setSharedScenes, sharedMasters, sharedScenes,
  slotCandidates, slotValueProblem, slotValues, stopSharing, subscribeScope, type SlotCandidate,
} from "../components";
import type { Action } from "../state";
import { MediaInput } from "./fields";

type D = Dispatch<Action>;
const op = (dispatch: D, timeline: VideoTimeline) => dispatch({ type: "componentOp", timeline });

/**
 * "Edits change: all scenes (the master) / every scene of this master / this scene". The choice
 * holds for the session; `master` (a shared layer in a master's scene) offers the middle one,
 * elsewhere it counts as the first.
 */
export const ScopeSwitch = ({ definition, master }: { definition: string; master?: string }) => {
  const picked = useSyncExternalStore(subscribeScope, editScope);
  const scope = picked === "master" && !master ? "definition" : picked;
  return (
    <div className="comp-scope" role="radiogroup" aria-label="What an edit changes">
      <span className="dim">Edits change</span>
      <button role="radio" aria-checked={scope === "definition"} className={scope === "definition" ? "seg active" : "seg"} onClick={() => setEditScope("definition")} data-comp-scope="definition">
        {definition}
      </button>
      {master && (
        <button role="radio" aria-checked={scope === "master"} className={scope === "master" ? "seg active" : "seg"} onClick={() => setEditScope("master")} title={`Every scene made from “${master}”, new ones too`} data-comp-scope="master">
          “{master}” scenes
        </button>
      )}
      <button role="radio" aria-checked={scope === "scene"} className={scope === "scene" ? "seg active" : "seg"} onClick={() => setEditScope("scene")} data-comp-scope="scene">
        This scene
      </button>
    </div>
  );
};

/** A small tag for a layer row: Shared or Master, nothing for the scene's own layers. */
export const originTag = (t: VideoTimeline, sceneIndex: number, index: number): { label: string; title: string; cls: string } | null => {
  const p = provenance(t, sceneIndex, index);
  if (p.kind === "shared") return { label: "Shared", title: `A shared layer: in ${sharedScenes(t, p.id).length} scenes${p.overridden.length ? ` (different here: ${p.overridden.join(", ")})` : ""}`, cls: "shared" };
  if (p.kind === "master") return { label: "Master", title: `From the scene master “${masterOf(t, p.master)?.name ?? p.master}”${p.overridden.length ? ` (different here: ${p.overridden.join(", ")})` : ""}`, cls: "master" };
  return null;
};

/** A master's name and what it is based on: “Dark card” (based on “Card”). */
const masterTitle = (t: VideoTimeline, id: string): string => {
  const line = masterLine(t, id).slice(0, -1).reverse();
  const name = (m: string) => `“${masterOf(t, m)?.name ?? m}”`;
  return `${name(id)}${line.length ? ` (based on ${line.map(name).join(", on ")})` : ""}`;
};

/**
 * Picks scenes by checkbox; `fixed` is always ticked. With `masters`: also every scene of a master
 * (new ones too); the scenes of a ticked master are ticked with it.
 */
const ScenePicker = ({
  timeline,
  picked,
  setPicked,
  fixed,
  masters,
}: {
  timeline: VideoTimeline;
  picked: string[];
  setPicked: (p: string[]) => void;
  fixed?: string;
  masters?: { picked: string[]; setPicked: (m: string[]) => void };
}) => {
  const ids = timeline.scenes.map((s) => s.id);
  const all = picked.length === ids.length;
  const coveredBy = (id: string) => (masters ? masterLine(timeline, timeline.scenes.find((s) => s.id === id)?.master).some((m) => masters.picked.includes(m)) : false);
  const list = timeline.components?.scenes ?? [];
  return (
    <div className="comp-pick">
      {masters && list.length > 0 && (
        <div className="layer-copy-list" data-comp-pick-masters>
          {list.map((m) => (
            <label key={m.id} className="check" title="Every scene made from this master, and those made later">
              <input
                type="checkbox"
                checked={masters.picked.includes(m.id)}
                onChange={(e) => masters.setPicked(e.target.checked ? [...masters.picked, m.id] : masters.picked.filter((x) => x !== m.id))}
                data-comp-master={m.id}
              />
              Every “{m.name}” scene
            </label>
          ))}
        </div>
      )}
      <button className="btn ghost small" onClick={() => setPicked(all ? (fixed ? [fixed] : []) : ids)}>
        {all ? "None" : "All"}
      </button>
      <div className="layer-copy-list">
        {ids.map((id) => (
          <label key={id} className="check">
            <input
              type="checkbox"
              disabled={id === fixed || coveredBy(id)}
              checked={picked.includes(id) || coveredBy(id)}
              onChange={(e) => setPicked(e.target.checked ? [...picked, id] : picked.filter((x) => x !== id))}
              data-comp-scene={id}
            />
            {id}
          </label>
        ))}
      </div>
    </div>
  );
};

/** Where the selected layer comes from, and what can be done with that. */
export const LayerOrigin = ({ timeline, sceneIndex, index, layer, dispatch }: { timeline: VideoTimeline; sceneIndex: number; index: number; layer: Layer; dispatch: D }) => {
  const p = provenance(timeline, sceneIndex, index);
  const scene = timeline.scenes[sceneIndex];
  const [picking, setPicking] = useState<string[] | null>(null);
  const [pickingMasters, setPickingMasters] = useState<string[]>([]);
  if (p.kind === "shared") {
    const shownIn = sharedScenes(timeline, p.id).map((i) => timeline.scenes[i].id);
    const named = sharedMasters(timeline, p.id);
    const forMaster = p.forMaster ? (masterOf(timeline, p.forMaster.master)?.name ?? p.forMaster.master) : undefined;
    const byMaster = (id: string) => masterLine(timeline, timeline.scenes.find((s) => s.id === id)?.master).some((m) => pickingMasters.includes(m));
    const total = picking ? new Set([...picking, ...timeline.scenes.map((s) => s.id).filter(byMaster)]).size : 0;
    return (
      <div className="comp-box shared" data-comp-origin="shared">
        <div className="comp-head">
          <span className="comp-tag shared">Shared</span>
          <span>
            In {shownIn.length} of {timeline.scenes.length} scenes
            {named.length > 0 && <span className="dim"> · every {named.map((m) => `“${masterOf(timeline, m)?.name ?? m}”`).join(", ")} scene</span>}
          </span>
          <button
            className="btn ghost small"
            onClick={() => {
              setPickingMasters(named);
              setPicking(picking ? null : shownIn.filter((id) => !masterLine(timeline, timeline.scenes.find((s) => s.id === id)?.master).some((m) => named.includes(m))));
            }}
            data-comp-show-in
          >
            Scenes…
          </button>
        </div>
        {picking && (
          <div className="comp-dialog">
            <ScenePicker timeline={timeline} picked={picking} setPicked={setPicking} fixed={scene.id} masters={{ picked: pickingMasters, setPicked: setPickingMasters }} />
            <div className="layer-copy-foot">
              <button className="btn ghost small" onClick={() => setPicking(null)}>Cancel</button>
              <button className="btn primary small" onClick={() => (op(dispatch, setSharedScenes(timeline, p.id, picking, pickingMasters)), setPicking(null))} data-comp-show-go>
                Show in {total} scene{total === 1 ? "" : "s"}
              </button>
            </div>
          </div>
        )}
        {p.along.length > 0 && (
          <span className="dim comp-note" data-comp-along>
            {p.along.join(", ")} follows this scene's place in the whole video.
          </span>
        )}
        <ScopeSwitch definition="All scenes" master={forMaster} />
        {p.forMaster && p.forMaster.fields.length > 0 && (
          <div className="comp-diff">
            <span className="dim">
              Different in every “{forMaster}” scene: {p.forMaster.fields.join(", ")}
            </span>
            <button className="btn ghost small" onClick={() => op(dispatch, resetShared(timeline, p.id, `@${p.forMaster!.master}`))} data-comp-reset-master>
              Reset
            </button>
          </div>
        )}
        {p.overridden.length > 0 && (
          <div className="comp-diff">
            <span className="dim">Different in this scene: {p.overridden.join(", ")}</span>
            <button className="btn ghost small" onClick={() => op(dispatch, resetShared(timeline, p.id, scene.id))} data-comp-reset>
              Reset
            </button>
          </div>
        )}
        <div className="comp-actions">
          <button className="btn ghost small" title="This scene gets its own copy; the shared layer no longer shows here" onClick={() => op(dispatch, detachShared(timeline, sceneIndex, p.id))} data-comp-detach>
            Make it this scene's own
          </button>
          <button className="btn ghost small" title="Every scene keeps its copy as its own layer" onClick={() => op(dispatch, stopSharing(timeline, p.id))} data-comp-stop>
            Stop sharing
          </button>
        </div>
      </div>
    );
  }
  if (p.kind === "master") {
    const master = masterOf(timeline, p.master);
    const bound = Object.entries(p.bound);
    return (
      <div className="comp-box master" data-comp-origin="master">
        <div className="comp-head">
          <span className="comp-tag master">Master</span>
          <span>From {masterTitle(timeline, p.master)}</span>
        </div>
        {bound.length > 0 && (
          <span className="dim comp-note">
            {bound.map(([field, slot]) => `${field} is this scene's “${master?.slots.find((s) => s.id === slot)?.label ?? slot}”`).join(" · ")}
          </span>
        )}
        {p.repeated && <span className="dim comp-note" data-comp-repeated>One of a row: one per scene of this master, the current one marked.</span>}
        {p.numbered.length > 0 && <span className="dim comp-note" data-comp-numbered>{p.numbered.join(", ")} numbered by this scene's place.</span>}
        <ScopeSwitch definition="The master" />
        {p.overridden.length > 0 && (
          <div className="comp-diff">
            <span className="dim">Different in this scene: {p.overridden.join(", ")}</span>
            <button className="btn ghost small" onClick={() => op(dispatch, resetInstanceLayer(timeline, sceneIndex, p.layer))} data-comp-reset>
              Reset
            </button>
          </div>
        )}
      </div>
    );
  }
  // The scene's own layer.
  if (timeline.scenes.length < 2) return null;
  const masters = timeline.components?.scenes ?? [];
  const countable = !scene.master && (layer.kind === "text" || layer.kind === "counter") && masters.length > 0;
  const counted = p.counted ?? [];
  if (!picking) {
    return (
      <div className="layer-copy-row">
        {counted.length > 0 ? (
          <span className="dim comp-note" data-comp-counted>
            {counted.join(", ")} shows how many scenes a master has.{" "}
            <button className="btn ghost small" onClick={() => op(dispatch, unbindCount(timeline, scene.id, layer.id))} data-comp-unbind>
              Unbind
            </button>
          </span>
        ) : (
          countable && (
            <select
              className="btn small"
              value=""
              title="Keep a number here equal to how many scenes a master has"
              onChange={(e) => {
                const next = e.target.value ? bindCount(timeline, sceneIndex, index, e.target.value) : null;
                if (next) op(dispatch, next);
              }}
              data-comp-bind
            >
              <option value="">Count of…</option>
              {masters.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}
                </option>
              ))}
            </select>
          )
        )}
        <button className="btn small" title={`One “${layer.id}” for several scenes: an edit changes it everywhere`} onClick={() => setPicking(timeline.scenes.map((s) => s.id))} data-comp-make-shared>
          Make shared…
        </button>
      </div>
    );
  }
  return (
    <div className="comp-dialog" data-comp-share>
      <span>Share “{layer.id}” with:</span>
      <ScenePicker timeline={timeline} picked={picking} setPicked={setPicking} fixed={scene.id} />
      <span className="dim comp-note">A layer of the same name in those scenes joins it; its differences stay that scene's.</span>
      <div className="layer-copy-foot">
        <button className="btn ghost small" onClick={() => setPicking(null)}>Cancel</button>
        <button
          className="btn primary small"
          onClick={() => {
            const next = makeShared(timeline, sceneIndex, index, picking);
            if (next) op(dispatch, next);
            setPicking(null);
          }}
          data-comp-share-go
        >
          Share in {picking.length} scenes
        </button>
      </div>
    </div>
  );
};

/** One slot's field: commits on Enter or leaving the field; a value that does not fit says why. */
const SlotField = ({ slot, value, onCommit }: { slot: MasterSlot; value: unknown; onCommit: (v: unknown) => void }) => {
  const shown = value === undefined || value === null ? "" : String(value);
  const [draft, setDraft] = useState<string | null>(null);
  const text = draft ?? shown;
  const parsed = slot.kind === "number" && text.trim() !== "" ? Number(text.trim().replace(/,/g, "")) : text;
  const problem = draft === null ? null : slotValueProblem(slot, parsed);
  const commit = () => {
    if (draft === null || problem) return;
    if (draft !== shown) onCommit(parsed);
    setDraft(null);
  };
  const label = (
    <span className="field-label">
      {slot.label || slot.id}
      {slot.kind === "text" && slot.max && <span className="dim mono"> {[...text].length}/{slot.max}</span>}
      {slot.spoken && <span className="dim"> · spoken</span>}
    </span>
  );
  if (slot.kind === "image" || slot.kind === "video") {
    return (
      <div className="field">
        {label}
        <MediaInput kind={slot.kind} value={shown} placeholder={String(slot.example ?? "")} onChange={(v) => onCommit(v)} />
      </div>
    );
  }
  const common = {
    value: text,
    "data-comp-slot": slot.id,
    "aria-invalid": problem ? true : undefined,
    onChange: (e: { target: { value: string } }) => setDraft(e.target.value),
    onBlur: commit,
    onKeyDown: (e: React.KeyboardEvent) => {
      e.stopPropagation();
      if (e.key === "Enter" && !(e.nativeEvent as KeyboardEvent).isComposing && !(slot.kind === "text" && e.shiftKey)) {
        e.preventDefault();
        commit();
      }
      if (e.key === "Escape") setDraft(null);
    },
  };
  return (
    <label className="field">
      {label}
      {slot.kind === "text" && (slot.max ?? 0) > 60 ? <textarea rows={2} {...common} /> : <input type="text" {...common} />}
      {slot.hint && <span className="dim">{slot.hint}</span>}
      {problem && <span className="field-error">{problem}</span>}
    </label>
  );
};

/** The Scene tab of an instance: its master, its content (the slots), reset, a variant and detach. */
export const InstanceContent = ({ timeline, index, dispatch }: { timeline: VideoTimeline; index: number; dispatch: D }) => {
  const [variant, setVariant] = useState<string | null>(null);
  const scene = timeline.scenes[index];
  const master = masterOf(timeline, scene?.master);
  if (!scene || !master) return null;
  const values = slotValues(master, scene.values as Record<string, unknown> | undefined);
  const others = timeline.scenes.filter((s) => s.master === master.id).length - 1;
  const changed = Object.keys(scene.overrides ?? {}).filter((k) => k !== "layers").concat(Object.keys(scene.overrides?.layers ?? {}).map((l) => `layer ${l}`));
  return (
    <div className="comp-box master comp-content" data-comp-instance>
      <div className="comp-head">
        <span className="comp-tag master">Master</span>
        <span>
          {masterTitle(timeline, master.id)}
          {others > 0 ? ` · ${others} other scene${others === 1 ? "" : "s"} use it` : ""}
        </span>
      </div>
      <div className="comp-slots">
        {master.slots.map((slot) => (
          <SlotField key={`${index}:${slot.id}`} slot={slot} value={values[slot.id]} onCommit={(v) => op(dispatch, setInstanceValues(timeline, index, { [slot.id]: v }))} />
        ))}
      </div>
      <ScopeSwitch definition="The master" />
      {changed.length > 0 && (
        <div className="comp-diff">
          <span className="dim">Different from the master: {changed.join(", ")}</span>
          <button className="btn ghost small" onClick={() => op(dispatch, resetInstance(timeline, index))} data-comp-reset-scene>
            Reset
          </button>
        </div>
      )}
      {variant === null ? (
        <div className="comp-actions">
          <button
            className="btn ghost small"
            title="A new master based on this one: what this scene has different becomes its layout, and more scenes like this one come from it. Changing this master still changes it."
            onClick={() => setVariant(`${master.name} variant`)}
            data-comp-make-variant
          >
            Make a variant…
          </button>
          <button className="btn ghost small" title="The scene keeps what it shows as its own content, no longer tied to the master" onClick={() => op(dispatch, detachInstance(timeline, index))} data-comp-detach-scene>
            Detach from master
          </button>
        </div>
      ) : (
        <div className="comp-dialog" data-comp-variant-dialog>
          <label className="field">
            <span className="field-label">Variant name</span>
            <input value={variant} onChange={(e) => setVariant(e.target.value)} onKeyDown={(e) => e.stopPropagation()} data-comp-variant-name />
          </label>
          <span className="dim comp-note">
            Based on “{master.name}”: changes to “{master.name}” still show in it. {changed.length > 0 ? `What this scene has different (${changed.join(", ")}) becomes the variant's.` : ""}
          </span>
          <div className="layer-copy-foot">
            <button className="btn ghost small" onClick={() => setVariant(null)}>Cancel</button>
            <button
              className="btn primary small"
              disabled={!variant.trim()}
              onClick={() => {
                const next = makeVariant(timeline, index, variant);
                if (next) op(dispatch, next);
                setVariant(null);
              }}
              data-comp-variant-go
            >
              Make variant
            </button>
          </div>
        </div>
      )}
    </div>
  );
};

/** "Make master…": this scene (and scenes laid out like it) becomes a scene master and its instances. */
export const MakeMaster = ({ timeline, index, dispatch }: { timeline: VideoTimeline; index: number; dispatch: D }) => {
  const scene = timeline.scenes[index];
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [chosen, setChosen] = useState<string[]>([]);
  const [also, setAlso] = useState<number[]>([]);
  if (!scene || scene.master) return null;
  const candidates: SlotCandidate[] = slotCandidates(scene);
  const alike = sameShape(timeline, index);
  if (!open) {
    return (
      <div className="layer-copy-row">
        <button
          className="btn small"
          title="Keep this layout once and make more scenes like it with their own content"
          onClick={() => {
            setName(scene.id.replace(/-\d+$/, "").replace(/[-_]/g, " "));
            setChosen(candidates.map((c) => c.id));
            setAlso(alike);
            setOpen(true);
          }}
          data-comp-make-master
        >
          Make master…
        </button>
      </div>
    );
  }
  return (
    <div className="comp-dialog" data-comp-master-dialog>
      <label className="field">
        <span className="field-label">Master name</span>
        <input value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.stopPropagation()} data-comp-master-name />
      </label>
      <span>Content that differs in each scene:</span>
      <div className="layer-copy-list">
        {candidates.length === 0 && <span className="dim">No text, picture or clip to fill in: every scene will look the same.</span>}
        {candidates.map((c) => (
          <label key={c.id} className="check">
            <input type="checkbox" checked={chosen.includes(c.id)} onChange={(e) => setChosen(e.target.checked ? [...chosen, c.id] : chosen.filter((x) => x !== c.id))} data-comp-candidate={c.id} />
            {c.label}
          </label>
        ))}
      </div>
      <span className="dim comp-note">The rest is the layout, the same in every scene of this master.</span>
      {alike.length > 0 && (
        <>
          <span>Scenes laid out the same way, made from it too:</span>
          <div className="layer-copy-list">
            {alike.map((i) => (
              <label key={i} className="check">
                <input type="checkbox" checked={also.includes(i)} onChange={(e) => setAlso(e.target.checked ? [...also, i] : also.filter((x) => x !== i))} data-comp-also={timeline.scenes[i].id} />
                {timeline.scenes[i].id}
              </label>
            ))}
          </div>
        </>
      )}
      <div className="layer-copy-foot">
        <button className="btn ghost small" onClick={() => setOpen(false)}>Cancel</button>
        <button
          className="btn primary small"
          disabled={!name.trim()}
          onClick={() => {
            const next = makeMaster(timeline, index, name, candidates.filter((c) => chosen.includes(c.id)), also);
            if (next) op(dispatch, next);
            setOpen(false);
          }}
          data-comp-master-go
        >
          Make master
        </button>
      </div>
    </div>
  );
};
