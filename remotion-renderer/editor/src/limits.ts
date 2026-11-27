// The total-length cap, mirrored from rust-core/crates/vimmer-dsl/src/model.rs
// (`MAX_DURATION_MS`, `MAX_FRAMES`, `MAX_DURATION_SECS`), the one source of truth. Every editor
// limit that is "the longest video" derives from here; test/editor-limits.test.ts reads the Rust
// source and fails when the two differ.

/** Longest timeline: 10 minutes. */
export const MAX_DURATION_MS = 600_000;
/** `MAX_DURATION_MS` in whole seconds (600). */
export const MAX_DURATION_S = MAX_DURATION_MS / 1000;
/** `MAX_DURATION_MS` in frames at 30 fps (18,000). */
export const MAX_FRAMES = (MAX_DURATION_MS * 30) / 1000;
/** The cap as people read it: "10 min". */
export const MAX_DURATION_LABEL = `${MAX_DURATION_S / 60} min`;
