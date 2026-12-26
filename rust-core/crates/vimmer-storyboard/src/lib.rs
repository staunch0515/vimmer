//! Storyboard JSON -> [`vimmer_dsl::VideoTimeline`].
//!
//! The storyboard is the format a language model is asked to produce (see
//! `prompts/storyboard.md`). Conversion is offline. [`generate`] asks Claude for a storyboard
//! through a Python helper (`scripts/generate_storyboard.py`) and validates the reply.

mod convert;
pub mod cut;
pub mod drawings;
pub mod edit;
pub mod edit_claude;
mod estimate;
pub mod generate;
pub mod illustrate;
pub mod media_catalog;
pub mod remake;
pub mod remake_ai;
mod model;
pub mod scene_save;
pub mod scene_template;
pub mod template;
pub mod template_groups;
pub mod template_previews;
pub mod template_save;
pub mod template_ai;
pub mod template_batch;
pub mod template_translate;
pub mod product_import;
pub mod product_fetch;
pub mod product_pipeline;
pub mod product_video;
pub mod recipe;
pub mod recipe_fill;
pub mod recipe_read;
pub mod recipe_run;
pub mod understand;

pub use convert::{
    convert, convert_for, missing_assets, storyboard_to_timeline, Conversion, EmphasisMap,
    StoryboardError, Warning, DEFAULT_TRANSITION_MS,
};
pub use estimate::{estimate_duration_ms, MIN_ESTIMATED_MS};
pub use model::{Language, MoodMusic, Orientation, SceneSpec, Storyboard, StoryboardMusic};

#[cfg(test)]
mod edit_claude_tests;
#[cfg(test)]
mod edit_media_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod generate_tests;
#[cfg(test)]
mod illustrate_tests;
#[cfg(test)]
mod remake_tests;
#[cfg(test)]
mod tests;
