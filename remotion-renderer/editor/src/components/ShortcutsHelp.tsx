import { SHORTCUTS } from "../shortcuts";

// The keyboard shortcuts (`?` or the timeline's ? button). Esc or ? closes it.
export const ShortcutsHelp = ({ onClose }: { onClose: () => void }) => (
  <div className="shortcuts-pop" role="dialog" aria-label="快捷键" data-shortcuts>
    <div className="head">
      <strong>快捷键</strong>
      <button className="btn ghost small" onClick={onClose} aria-label="关闭">✕</button>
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
    <div className="dim" style={{ marginTop: 8 }}>在输入框里打字时，除 ⌘S / ⌘O / ⌘N 外的快捷键都不起作用。</div>
  </div>
);
