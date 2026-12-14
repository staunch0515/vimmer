import { useEffect, useState } from "react";
import { missingTools, preferencesStatus } from "../prefs";
import { PreferencesButton } from "./PreferencesDialog";

/**
 * On the home screen: what this computer still lacks to make videos (a first launch after
 * installing), with the way to set it up in Preferences. Nothing when everything is there.
 */
export const SetupBanner = () => {
  const [missing, setMissing] = useState<ReturnType<typeof missingTools>>([]);
  const [hidden, setHidden] = useState(false);
  const check = () =>
    void preferencesStatus().then(
      (s) => setMissing(missingTools(s)),
      () => setMissing([]),
    );
  useEffect(check, []);
  if (hidden || missing.length === 0) return null;
  const required = missing.some((m) => m.required);
  return (
    <div className={`st-banner${required ? " bad" : ""}`} role="status" data-setup-banner>
      <span>
        {required ? "Before your first video, set up: " : "Optional, not set up yet: "}
        {missing.map((m, i) => (
          <span key={m.tool.id}>
            {i > 0 ? "; " : ""}
            <b>{m.tool.label}</b> ({m.what})
          </span>
        ))}
        . Preferences shows where each one is looked for and how to install it.
      </span>
      <PreferencesButton className="btn small" onClosed={check} />
      <button className="btn ghost small" onClick={() => setHidden(true)}>
        Dismiss
      </button>
    </div>
  );
};
