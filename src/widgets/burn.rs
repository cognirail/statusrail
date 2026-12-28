//! `burn` widget: tokens per minute of the main agent and of its subagents, averaged over the last minutes.

use super::Spec;
use super::tokens::main_and_sub;
use crate::style::{self, SECONDARY};
use crate::transcript::PerMinute;

pub const SPEC: Spec = Spec {
    id: "burn",
    label: "Burn rate",
    description: "Tokens per minute used by the main agent and by subagents, averaged over the last 5 minutes. Counts \
                  the same tokens as the tokens widget and uses its subagent label.",
    sample: "🔥 420K +sub 96K/min",
    options: &[],
    render: |ctx| Some(text(ctx.scan().per_minute, &ctx.config.tokens.sub_label)),
};

fn text(rate: PerMinute, sub_label: &str) -> String {
    format!(
        "🔥 {}{}",
        main_and_sub(rate.main, rate.sub, sub_label),
        style::paint(SECONDARY, "/min")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_both_rates_the_way_the_tokens_widget_does() {
        let plain = |main, sub, label| style::strip(&text(PerMinute { main, sub }, label));
        assert_eq!(plain(420_000, 96_000, "sub"), "🔥 420K +sub 96K/min");
        assert_eq!(plain(420_000, 96_000, ""), "🔥 420K · 96K/min");
        assert_eq!(plain(0, 0, ""), "🔥 0 · 0/min");
    }
}
