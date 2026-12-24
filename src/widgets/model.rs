//! `model` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "model",
    label: "Model",
    description: "Model name and reasoning effort.",
    sample: "◆ Opus 4.6 (H)",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
