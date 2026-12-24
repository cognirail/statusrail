//! `tokens` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "tokens",
    label: "Tokens",
    description: "Tokens used by the main agent and by subagents, each message counted once.",
    sample: "tok 24.9M +sub 7.6M",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
