//! `tasks` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "tasks",
    label: "Tasks",
    description: "Completed and total tasks from the session's task list. Hidden when there are none.",
    sample: "Tasks 3/5",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
