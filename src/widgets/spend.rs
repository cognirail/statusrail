//! `spend` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "spend",
    label: "Spend",
    description: "Session cost (subagents included), cost of the current turn, and today's total across sessions.",
    sample: "Σ$10.00 Δ$0.21 · 💰 $37.40",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
