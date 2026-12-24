//! `project` widget. Stub: the owner of this file replaces it.

use super::{Ctx, Spec};

pub const SPEC: Spec = Spec {
    id: "project",
    label: "Project",
    description: "Folder name and git branch, with * when the work tree has uncommitted changes.",
    sample: "statusrail(main*)",
    render,
};

fn render(_ctx: &Ctx<'_>) -> Option<String> {
    None
}
