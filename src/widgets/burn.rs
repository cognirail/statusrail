//! `burn` widget: tokens per minute of the main agent and of its subagents, averaged over the last minutes.

use super::Spec;
use super::tokens::main_and_sub;
use crate::style::{self, SECONDARY};
use crate::transcript::{PerMinute, Scan};

pub const SPEC: Spec = Spec {
    id: "burn",
    label: "Burn rate",
    description: "Tokens per minute used by the main agent and by subagents, averaged over the last 5 minutes. Counts \
                  the same tokens as the tokens widget and uses its subagent label. Ends with … while a \
                  large transcript is still being read.",
    sample: "🔥 420K +sub 96K/min",
    options: &[],
    render: |ctx| Some(text(ctx.scan(), &ctx.config.tokens.sub_label)),
};

fn text(scan: &Scan, sub_label: &str) -> String {
    let PerMinute { main, sub } = scan.per_minute;
    // The newest messages are read last, so until the scan has caught up the rate is too low. A new session has no
    // transcript to catch up with, and no tokens.
    let partial = !scan.caught_up && scan.main.total() > 0;
    let unit = if partial { "/min…" } else { "/min" };
    format!(
        "🔥 {}{}",
        main_and_sub(main, sub, sub_label),
        style::paint(SECONDARY, unit)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Usage;

    #[test]
    fn shows_both_rates_the_way_the_tokens_widget_does() {
        let scan = |main, sub| Scan {
            per_minute: PerMinute { main, sub },
            caught_up: true,
            ..Scan::default()
        };
        let plain = |main, sub, label| style::strip(&text(&scan(main, sub), label));
        assert_eq!(plain(420_000, 96_000, "sub"), "🔥 420K +sub 96K/min");
        assert_eq!(plain(420_000, 96_000, ""), "🔥 420K · 96K/min");
        assert_eq!(plain(0, 0, ""), "🔥 0 · 0/min");
        assert_eq!(
            style::strip(&text(&Scan::default(), "")),
            "🔥 0 · 0/min",
            "a new session"
        );
        let reading = Scan {
            main: Usage {
                input: 1,
                ..Usage::default()
            },
            ..Scan::default()
        };
        assert_eq!(style::strip(&text(&reading, "")), "🔥 0 · 0/min…");
    }
}
