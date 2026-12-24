//! User-defined widgets from the `[[custom]]` config tables. Stub: the owner of this file replaces it.

use super::Ctx;
use crate::config::CustomWidget;

/// The widget's text: `text` as is, or the first line of `command`'s stdout (cached for `ttl` seconds).
/// `None` when `when_path` does not exist or there is nothing to show.
pub fn render(_ctx: &Ctx<'_>, _widget: &CustomWidget) -> Option<String> {
    None
}
