//! `duration` widget: wall-clock time since the session started.

use super::{Ctx, Spec};
use crate::{format, style};

pub const SPEC: Spec = Spec {
    id: "duration",
    label: "Duration",
    description: "Wall-clock time since the session started.",
    sample: "⏱ 1h24m",
    options: &[],
    render: |ctx| Some(render(ctx)),
};

fn render(ctx: &Ctx<'_>) -> String {
    text(ctx.input.cost.total_duration_ms)
}

fn text(millis: Option<u64>) -> String {
    let elapsed = format::duration(millis.unwrap_or(0));
    style::paint(style::SECONDARY, &format!("⏱ {elapsed}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::testing::{Sandbox, input};

    #[test]
    fn shows_hours_and_minutes() {
        assert_eq!(style::strip(&text(Some(84 * 60_000))), "⏱ 1h24m");
        assert_eq!(style::strip(&text(Some(7 * 60_000 + 59_999))), "⏱ 7m");
    }

    #[test]
    fn missing_duration_reads_as_zero() {
        assert_eq!(style::strip(&text(None)), "⏱ 0m");
    }

    #[test]
    fn reads_the_duration_from_stdin() {
        let sandbox = Sandbox::new("duration", &[]);
        let input = input(r#"{"cost":{"total_duration_ms":3720000}}"#);
        let config = Config::default();
        let rendered = render(&Ctx::new(&input, &config, &sandbox.env));
        assert_eq!(
            rendered,
            style::paint(style::SECONDARY, "⏱ 1h2m"),
            "secondary color, reset at the end"
        );
    }
}
