//! Widgets for other tools, shown only when the tool is detected on this machine.
//!
//! An [`Integration`] is a widget [`Spec`] plus a cheap `detect` check (a file or directory exists). The layout can
//! name an integration by id to pin its position, or use the [`SLOT`] placeholder, which expands to every detected
//! integration that is not pinned. A new tool is one file in this directory plus one line in [`ALL`]; it then
//! appears for every user who has the tool, without them editing their config.
//!
//! Users can add their own without recompiling: a `[[custom]]` widget with `when_path` is detected the same way.

pub mod ponytail;

use crate::widgets::{Ctx, Spec};

#[derive(Debug, Clone, Copy)]
pub struct Integration {
    pub spec: Spec,
    /// True when the tool is present. Runs on every render, so it must not spawn processes or read large files.
    pub detect: fn(&Ctx<'_>) -> bool,
}

pub const ALL: &[Integration] = &[ponytail::INTEGRATION];

/// Layout placeholder for "all detected integrations that are not placed explicitly".
pub const SLOT: &str = "integrations";
