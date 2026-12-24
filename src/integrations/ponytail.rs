//! ponytail (code-minimalism plugin): tokens it saved this session and today. Stub: the owner of this file
//! replaces it.

use super::Integration;
use crate::widgets::{Ctx, Spec};

pub const INTEGRATION: Integration = Integration {
    spec: Spec {
        id: "ponytail",
        label: "ponytail",
        description: "Tokens ponytail saved in this session and today. Shown when its savings log exists.",
        sample: "ᓏ 12.4K · 310K",
        render,
    },
    detect,
};

fn detect(_ctx: &Ctx<'_>) -> bool {
    false
}

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
