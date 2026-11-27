import { SHORTCUTS } from "../shortcuts";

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
                <td><kbd>{keys}</kbd></td>
                <td>{what}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    ))}
    <div className="dim" style={{ marginTop: 8 }}>While typing in a text field, shortcuts other than ⌘S / ⌘O / ⌘N are disabled.</div>
  </div>
);
