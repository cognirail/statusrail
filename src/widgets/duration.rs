//! `duration` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "duration",
    label: "Duration",
    description: "Wall-clock time since the session started.",
    sample: "⏱ 1h24m",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
