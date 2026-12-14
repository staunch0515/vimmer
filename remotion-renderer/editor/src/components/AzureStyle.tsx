import { azureStyles, splitAzure, styleLabel, withAzureStyle } from "../voices";

/**
 * The speaking style of an Azure voice (`zh-CN-XiaoxiaoNeural:cheerful`): a select beside its
 * voice, shown only for a voice that has styles. Changing it gives the whole voice string back.
 */
export const AzureStyleSelect = ({ voice, onChange }: { voice: string; onChange: (voice: string) => void }) => {
  const { name, style } = splitAzure(voice);
  const styles = azureStyles(name);
  if (styles.length === 0) return null;
  return (
    <select
      value={style ?? ""}
      onChange={(e) => onChange(withAzureStyle(name, e.target.value || null))}
      title="How the voice speaks (Azure speaking style)"
      data-azure-style
    >
      <option value="">Style: the voice's own</option>
      {styles.map((s) => (
        <option key={s} value={s}>
          Style: {styleLabel(s)}
        </option>
      ))}
      {style && !styles.includes(style) && <option value={style}>Style: {style}</option>}
    </select>
  );
};

/** A new voice keeps the style it had when the new voice has it too. */
export const keepStyle = (previous: string, next: string): string => {
  const style = splitAzure(previous).style;
  const name = splitAzure(next).name;
  return style && azureStyles(name).includes(style) ? withAzureStyle(name, style) : next;
};
