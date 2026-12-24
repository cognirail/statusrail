//! `context` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "context",
    label: "Context",
    description: "Context in use against the auto-compact window, with a compact hint at the warn and danger thresholds.",
    sample: "███████░░░ 78%(312K/400K) ⚠ compact soon",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
