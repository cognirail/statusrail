//! Built-in widgets and the context they render from.
//!
//! A widget is a [`Spec`]: an id for the layout, text for the configurator, and a function from [`Ctx`] to an
//! optional piece of colored text. `None` means "nothing to show" and the widget takes no space. Adding a widget is
//! one file plus one line in [`BUILTIN`].

pub mod context;
pub mod custom;
pub mod duration;
pub mod limits;
pub mod model;
pub mod project;
pub mod spend;
pub mod tasks;
pub mod tokens;

use std::path::Path;
use std::sync::OnceLock;

use serde::Serialize;

use crate::config::Config;
use crate::env::Env;
use crate::input::Input;
use crate::integrations;
use crate::transcript::{self, Scan};

pub type Render = fn(&Ctx<'_>) -> Option<String>;

#[derive(Debug, Clone, Copy)]
pub struct Spec {
    pub id: &'static str,
    /// Short name on the configurator chip.
    pub label: &'static str,
    /// One sentence for the configurator: what the widget shows and when it hides.
    pub description: &'static str,
    /// Plain-text example of the output, used when there is nothing live to preview.
    pub sample: &'static str,
    pub render: Render,
}

pub const BUILTIN: &[Spec] = &[
    project::SPEC,
    context::SPEC,
    duration::SPEC,
    tasks::SPEC,
    model::SPEC,
    tokens::SPEC,
    limits::SPEC,
    spend::SPEC,
];

/// What a widget may read. Shared by all widgets of one render, which run on separate threads.
#[derive(Debug)]
pub struct Ctx<'a> {
    pub input: &'a Input,
    pub config: &'a Config,
    pub env: &'a Env,
    scan: OnceLock<Scan>,
}

impl<'a> Ctx<'a> {
    pub fn new(input: &'a Input, config: &'a Config, env: &'a Env) -> Self {
        Self {
            input,
            config,
            env,
            scan: OnceLock::new(),
        }
    }

    /// Token usage and task counts from the session's transcripts. Scanned at most once per render, and only when a
    /// widget in the layout asks for it.
    pub fn scan(&self) -> &Scan {
        self.scan.get_or_init(|| {
            let (Some(transcript), Some(session)) =
                (&self.input.transcript_path, &self.input.session_id)
            else {
                return Scan::default();
            };
            transcript::scan(Path::new(transcript), &self.env.state_file("scan", session))
        })
    }
}

/// True for ids a custom widget may not take: built-ins, integrations and the integrations slot.
pub fn is_reserved(id: &str) -> bool {
    id == integrations::SLOT
        || BUILTIN.iter().any(|spec| spec.id == id)
        || integrations::ALL
            .iter()
            .any(|integration| integration.spec.id == id)
}

/// One entry of the widget catalog the configurator lists.
#[derive(Debug, Serialize)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub sample: &'static str,
    /// `builtin`, `integration` or `slot`.
    pub kind: &'static str,
}

pub fn catalog() -> Vec<CatalogEntry> {
    let entry = |spec: &Spec, kind| CatalogEntry {
        id: spec.id,
        label: spec.label,
        description: spec.description,
        sample: spec.sample,
        kind,
    };
    let builtin = BUILTIN.iter().map(|spec| entry(spec, "builtin"));
    let slot = std::iter::once(CatalogEntry {
        id: integrations::SLOT,
        label: "Detected tools",
        description: "Every integration that is detected on this machine and not placed elsewhere in the layout.",
        sample: "ᓏ 12.4K · 310K",
        kind: "slot",
    });
    let detected = integrations::ALL
        .iter()
        .map(|integration| entry(&integration.spec, "integration"));
    builtin.chain(slot).chain(detected).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_unique_and_documented() {
        let catalog = catalog();
        for (index, entry) in catalog.iter().enumerate() {
            assert!(
                !entry.description.is_empty(),
                "{} has no description",
                entry.id
            );
            assert!(!entry.sample.is_empty(), "{} has no sample", entry.id);
            assert!(
                catalog
                    .iter()
                    .skip(index + 1)
                    .all(|other| other.id != entry.id),
                "{} is listed twice",
                entry.id
            );
        }
    }
}
