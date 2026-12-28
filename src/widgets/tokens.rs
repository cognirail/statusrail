//! `tokens` widget: tokens of the main agent and of its subagents, summed from the transcripts.

use super::{Ctx, Spec, placeholder};
use crate::format;
use crate::settings::settings;
use crate::style::{self, INFO, SECONDARY};
use crate::transcript::Scan;

pub const SPEC: Spec = Spec {
    id: "tokens",
    label: "Tokens",
    description: "Tokens used by the main agent and by subagents, each message counted once. Ends with … while a \
                  large transcript is still being read.",
    sample: "tok 24.9M +sub 7.6M",
    options: TokensConfig::OPTIONS,
    render,
};

settings! {
    /// The `[tokens]` table of the config file.
    pub struct TokensConfig {
        sub_label: String = "sub".to_owned(), "Subagent label", "Goes in front of the subagent total, as in `tok 24.9M +sub 7.6M`.";
        placeholder: String = "tok 0".to_owned(), "Placeholder", "Shown before there is data. Empty: hidden until then.";
    }
}

fn render(ctx: &Ctx<'_>) -> Option<String> {
    let config = &ctx.config.tokens;
    text(ctx.scan(), &config.sub_label).or_else(|| placeholder(&config.placeholder))
}

fn text(scan: &Scan, sub_label: &str) -> Option<String> {
    let (main, sub) = (scan.main.total(), scan.sub.total());
    if main == 0 && sub == 0 {
        return None;
    }
    let mut parts = vec![
        style::paint(SECONDARY, "tok"),
        style::paint(INFO, &format!(" {}", format::tokens(main))),
    ];
    if sub > 0 {
        parts.push(style::paint(SECONDARY, &format!(" +{sub_label}")));
        parts.push(style::paint(INFO, &format!(" {}", format::tokens(sub))));
    }
    if !scan.caught_up {
        parts.push(style::paint(SECONDARY, "…"));
    }
    Some(parts.concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Usage;

    fn scan(main: u64, sub: u64, caught_up: bool) -> Scan {
        let usage = |input| Usage {
            input,
            ..Usage::default()
        };
        Scan {
            main: usage(main),
            sub: usage(sub),
            caught_up,
            ..Scan::default()
        }
    }

    fn plain(scan: &Scan) -> Option<String> {
        text(scan, "sub").map(|text| style::strip(&text))
    }

    #[test]
    fn subagent_part_shows_only_when_subagents_used_tokens() {
        assert_eq!(
            plain(&scan(24_940_000, 7_600_000, true)).as_deref(),
            Some("tok 24.9M +sub 7.6M")
        );
        assert_eq!(plain(&scan(1_500, 0, true)).as_deref(), Some("tok 1.5K"));
        assert_eq!(plain(&scan(0, 0, true)), None);
    }

    #[test]
    fn unfinished_scan_is_marked_and_label_is_configurable() {
        assert_eq!(plain(&scan(900, 0, false)).as_deref(), Some("tok 900…"));
        let text = text(&scan(0, 300, false), "agents").unwrap();
        assert_eq!(style::strip(&text), "tok 0 +agents 300…");
        assert!(text.starts_with(SECONDARY));
        assert!(text.contains(INFO));
    }
}
