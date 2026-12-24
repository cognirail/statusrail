//! `limits` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "limits",
    label: "Limits",
    description: "Usage of the 5-hour and 7-day rate limits and when each resets. Hidden when Claude Code does not report them.",
    sample: "5h 54% →14:30 · 7d 15% →12-26 09:00",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
