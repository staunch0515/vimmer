import type { OtherAi } from "../otherAi";

/** In place of a Claude model picker while another AI service is in use. */
export const OtherModel = ({ ai }: { ai: OtherAi }) => (
  <span data-other-model title="Change it in Preferences, under AI service">
    <span className="mono">{ai.model}</span> <span className="dim">· {ai.service}</span>
  </span>
);
