import { SHORTCUTS } from "../shortcuts";
import { forPlatform } from "../platform";

// The keyboard shortcuts (`?` or the timeline's ? button). Esc or ? closes it.
export const ShortcutsHelp = ({ onClose }: { onClose: () => void }) => (
  <div className="shortcuts-pop" role="dialog" aria-label="Keyboard shortcuts" data-shortcuts>
    <div className="head">
      <strong>Keyboard shortcuts</strong>
      <button className="btn ghost small" onClick={onClose} aria-label="Close">✕</button>
    </div>
    {SHORTCUTS.map((g) => (
      <section key={g.group}>
        <h3>{g.group}</h3>
        <table>
          <tbody>
            {g.items.map(([keys, what]) => (
              <tr key={keys}>
                <td><kbd>{forPlatform(keys)}</kbd></td>
                <td>{what}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    ))}
    <div className="dim" style={{ marginTop: 8 }}>While typing in a text field, shortcuts other than {forPlatform("⌘S / ⌘O / ⌘N")} are disabled.</div>
  </div>
);
