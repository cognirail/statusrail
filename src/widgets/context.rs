//! `context` widget: how full the context is, measured against the auto-compact window.
//!
//! Claude Code reports `used_percentage` as a share of the auto-compact window, which is usually much smaller than
//! the model's full window (`context_window_size`). The bar, the percentage and the alert levels follow that share,
//! so the alert fires before auto-compact does. Claude Code does not report the auto-compact window itself; the
//! denominator shown is the configured `context.window`, or else inferred by [`infer_window`].

use super::{Ctx, Spec};
use crate::config::{ContextConfig, Threshold};
use crate::format;
use crate::input::ContextWindow;
use crate::style;

pub const SPEC: Spec = Spec {
    id: "context",
    label: "Context",
    description: "Context in use against the auto-compact window, with a compact hint at the warn and danger thresholds.",
    sample: "███████░░░ 78%(312K/400K) ⚠ compact soon",
    render: |ctx| Some(render(ctx)),
};

/// Below this percentage one percentage point is too large a share of the value to infer a window from: the
/// candidate range is wide enough to hold two equally round sizes (400K and 500K at 6%, 600K and 700K at 9%).
const MIN_INFERENCE_PERCENT: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Safe,
    Warn,
    Danger,
}

impl Level {
    fn color(self) -> &'static str {
        match self {
            Self::Safe => style::SAFE,
            Self::Warn => style::WARN,
            Self::Danger => style::DANGER,
        }
    }

    /// What to do about it. The danger hint is the command to run, so a red status line is never a dead end.
    fn hint(self) -> Option<&'static str> {
        match self {
            Self::Safe => None,
            Self::Warn => Some("⚠ compact soon"),
            Self::Danger => Some("⛔ /compact"),
        }
    }
}

fn render(ctx: &Ctx<'_>) -> String {
    text(&ctx.input.context_window, &ctx.config.context)
}

fn text(window: &ContextWindow, config: &ContextConfig) -> String {
    let Some(percent) = window.used_percentage else {
        let empty = bar(0.0, config.bar_width, Level::Safe);
        return format!("{empty} {}", style::paint(style::DIM, "0%(-/-)"));
    };
    let used = used_tokens(window);
    let level = level(config, percent, used);
    let size = config.window.or_else(|| infer_window(used, percent));
    let used_text = format::tokens(used);
    let figures = match size {
        Some(size) => format!("{used_text}/{}", format::tokens(size)),
        None => used_text,
    };
    let figures = format!("{}%({figures})", format::to_u64(percent));
    let hint = level
        .hint()
        .map(|hint| format!(" {}", style::paint(level.color(), hint)))
        .unwrap_or_default();
    format!(
        "{} {}{hint}",
        bar(percent, config.bar_width, level),
        style::paint(level.color(), &figures)
    )
}

/// Input-side tokens of the latest request: what occupies the context. Output tokens are not part of
/// `used_percentage`, so they are left out here too.
fn used_tokens(window: &ContextWindow) -> u64 {
    let usage = &window.current_usage;
    let parts = [
        usage.input_tokens,
        usage.cache_creation_input_tokens,
        usage.cache_read_input_tokens,
    ];
    if parts.iter().any(Option::is_some) {
        parts
            .iter()
            .flatten()
            .fold(0, |sum, part| sum.saturating_add(*part))
    } else {
        window.total_input_tokens.unwrap_or(0)
    }
}

fn level(config: &ContextConfig, percent: f64, used: u64) -> Level {
    let reached = |threshold: Threshold| match threshold {
        Threshold::Percent(limit) => percent >= limit,
        Threshold::Tokens(limit) => used >= limit,
    };
    if reached(config.danger) {
        Level::Danger
    } else if reached(config.warn) {
        Level::Warn
    } else {
        Level::Safe
    }
}

fn bar(percent: f64, width: u8, level: Level) -> String {
    let covered = percent * f64::from(width) / 100.0;
    let filled = (1..=width)
        .filter(|cell| covered >= f64::from(*cell))
        .count();
    let empty = usize::from(width).saturating_sub(filled);
    // Yellow blooms on dark backgrounds; a block one eighth lower keeps the warn bar the same visual height as the
    // green and red ones.
    let fill = if level == Level::Warn { "▇" } else { "█" };
    format!(
        "{}{}{}{}{}",
        level.color(),
        fill.repeat(filled),
        style::BAR_EMPTY,
        "░".repeat(empty),
        style::RESET
    )
}

/// Guesses the window `percent` was computed against, given the tokens in use.
///
/// A whole-number percentage may have been rounded or truncated, so the real window lies between
/// `used × 100 / (percent + 1)` and `used × 100 / (percent − 0.5)`; a percentage with a fraction was not rounded and
/// narrows that to `percent ± 0.05`. Window sizes are round numbers (200K, 400K, 1M), so the guess is the number in
/// that range with the most trailing zeros, at most three significant digits, nearest to `used × 100 / percent` when
/// several qualify. A range without such a number yields that estimate rounded to three significant digits.
fn infer_window(used: u64, percent: f64) -> Option<u64> {
    if used == 0 || percent.is_nan() || percent < MIN_INFERENCE_PERCENT {
        return None;
    }
    let (above, below) = if percent.fract() > 0.0 {
        (0.05, 0.05)
    } else {
        (1.0, 0.5)
    };
    let scaled = format::to_f64(used) * 100.0;
    let low = format::to_u64((scaled / (percent + above)).ceil());
    let high = format::to_u64((scaled / (percent - below)).floor());
    let estimate = format::to_u64(scaled / percent);
    let magnitude = high.checked_ilog10()?;
    // Steps of 10^magnitude, then two finer ones: multiples of them in range have one, two, three significant digits.
    let roundest = (magnitude.saturating_sub(2)..=magnitude)
        .rev()
        .find_map(|exponent| {
            let step = 10_u64.checked_pow(exponent)?;
            (low.div_ceil(step)..=high / step)
                .map(|multiple| multiple * step)
                .min_by_key(|candidate| candidate.abs_diff(estimate))
        });
    Some(roundest.unwrap_or_else(|| three_significant_digits(estimate)))
}

fn three_significant_digits(value: u64) -> u64 {
    let step = value
        .checked_ilog10()
        .and_then(|magnitude| 10_u64.checked_pow(magnitude.saturating_sub(2)))
        .unwrap_or(1);
    value.saturating_add(step / 2) / step * step
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::testing::{Sandbox, input};

    fn window(json: &str) -> ContextWindow {
        input(&format!(r#"{{"context_window":{json}}}"#)).context_window
    }

    /// A window with `percent` used and `used` input tokens in the latest request.
    fn at(percent: f64, used: u64) -> ContextWindow {
        window(&format!(
            r#"{{"used_percentage":{percent},"current_usage":{{"input_tokens":{used}}}}}"#
        ))
    }

    fn plain(window: &ContextWindow, config: &ContextConfig) -> String {
        style::strip(&text(window, config))
    }

    #[test]
    fn local_sample_shows_the_auto_compact_window_not_the_full_one() {
        let sandbox = Sandbox::new("context", &[]);
        let input = input(
            r#"{"context_window":{"total_input_tokens":88677,"context_window_size":1000000,"used_percentage":22}}"#,
        );
        let config = Config::default();
        let rendered = render(&Ctx::new(&input, &config, &sandbox.env));
        assert_eq!(style::strip(&rendered), "██░░░░░░░░ 22%(88K/400K)");
        assert_eq!(
            rendered,
            format!(
                "{}██{}░░░░░░░░{} {}",
                style::SAFE,
                style::BAR_EMPTY,
                style::RESET,
                style::paint(style::SAFE, "22%(88K/400K)")
            )
        );
    }

    #[test]
    fn default_thresholds_switch_at_75_and_90_percent() {
        let config = ContextConfig::default();
        let cases = [
            (74.0, 296_000, "███████░░░ 74%(296K/400K)"),
            (75.0, 300_000, "▇▇▇▇▇▇▇░░░ 75%(300K/400K) ⚠ compact soon"),
            (89.0, 356_000, "▇▇▇▇▇▇▇▇░░ 89%(356K/400K) ⚠ compact soon"),
            (90.0, 360_000, "█████████░ 90%(360K/400K) ⛔ /compact"),
        ];
        for (percent, used, expected) in cases {
            assert_eq!(plain(&at(percent, used), &config), expected);
        }
    }

    #[test]
    fn warn_and_danger_color_the_bar_the_figures_and_the_hint() {
        let config = ContextConfig::default();
        let warn = text(&at(80.0, 320_000), &config);
        assert_eq!(
            warn,
            format!(
                "{}▇▇▇▇▇▇▇▇{}░░{} {} {}",
                style::WARN,
                style::BAR_EMPTY,
                style::RESET,
                style::paint(style::WARN, "80%(320K/400K)"),
                style::paint(style::WARN, "⚠ compact soon")
            )
        );
        let danger = text(&at(95.0, 380_000), &config);
        assert!(danger.starts_with(style::DANGER), "{danger:?}");
        assert!(danger.ends_with(&style::paint(style::DANGER, "⛔ /compact")));
    }

    #[test]
    fn token_thresholds_are_judged_by_tokens_in_use() {
        let config = ContextConfig {
            warn: Threshold::Tokens(300_000),
            danger: Threshold::Tokens(500_000),
            ..ContextConfig::default()
        };
        let cases = [
            (99.0, 299_999, Level::Safe),
            (30.0, 300_000, Level::Warn),
            (50.0, 499_999, Level::Warn),
            (50.0, 500_000, Level::Danger),
        ];
        for (percent, used, expected) in cases {
            assert_eq!(level(&config, percent, used), expected, "{percent} {used}");
        }
        let mixed = ContextConfig {
            warn: Threshold::Tokens(100_000),
            ..ContextConfig::default()
        };
        assert_eq!(level(&mixed, 95.0, 50_000), Level::Danger);
        assert_eq!(level(&mixed, 30.0, 120_000), Level::Warn);
    }

    #[test]
    fn configured_window_is_shown_as_is() {
        let config = ContextConfig {
            window: Some(350_000),
            ..ContextConfig::default()
        };
        assert_eq!(
            plain(&at(22.0, 88_677), &config),
            "██░░░░░░░░ 22%(88K/350K)"
        );
        assert_eq!(plain(&at(3.0, 12_000), &config), "░░░░░░░░░░ 3%(12K/350K)");
    }

    #[test]
    fn missing_percentage_shows_an_empty_bar() {
        let config = ContextConfig::default();
        let rendered = text(&window(r#"{"total_input_tokens":5000}"#), &config);
        assert_eq!(style::strip(&rendered), "░░░░░░░░░░ 0%(-/-)");
        assert!(rendered.ends_with(&style::paint(style::DIM, "0%(-/-)")));
    }

    #[test]
    fn small_percentages_omit_the_window() {
        let config = ContextConfig::default();
        assert_eq!(plain(&at(3.0, 12_000), &config), "░░░░░░░░░░ 3%(12K)");
        assert_eq!(plain(&at(5.0, 1_500), &config), "░░░░░░░░░░ 5%(1.5K)");
        assert_eq!(plain(&at(22.0, 0), &config), "██░░░░░░░░ 22%(0)");
    }

    #[test]
    fn used_tokens_sum_the_input_side_of_the_latest_request() {
        let full = window(
            r#"{"total_input_tokens":999,"current_usage":{"input_tokens":10,"output_tokens":5000,
                "cache_creation_input_tokens":200,"cache_read_input_tokens":3000}}"#,
        );
        assert_eq!(used_tokens(&full), 3210, "output tokens are not counted");
        let partial =
            window(r#"{"total_input_tokens":999,"current_usage":{"cache_read_input_tokens":7}}"#);
        assert_eq!(used_tokens(&partial), 7);
        let output_only =
            window(r#"{"total_input_tokens":999,"current_usage":{"output_tokens":5}}"#);
        assert_eq!(used_tokens(&output_only), 999);
        assert_eq!(used_tokens(&window("{}")), 0);
    }

    #[test]
    fn bar_fills_whole_cells_only_and_stays_within_its_width() {
        let cells = |percent: f64, width: u8| style::strip(&bar(percent, width, Level::Safe));
        assert_eq!(cells(0.0, 10), "░░░░░░░░░░");
        assert_eq!(cells(9.9, 10), "░░░░░░░░░░");
        assert_eq!(cells(10.0, 10), "█░░░░░░░░░");
        assert_eq!(cells(99.9, 10), "█████████░");
        assert_eq!(cells(100.0, 10), "██████████");
        assert_eq!(cells(250.0, 10), "██████████");
        assert_eq!(cells(-5.0, 10), "░░░░░░░░░░");
        assert_eq!(cells(f64::NAN, 4), "░░░░");
        assert_eq!(cells(50.0, 5), "██░░░");
        assert_eq!(cells(50.0, 0), "");
    }

    #[test]
    fn inference_picks_the_roundest_number_in_range() {
        // [385.5K, 412.4K] holds one number with a single significant digit.
        assert_eq!(infer_window(88_677, 22.0), Some(400_000));
        // [909K, 1.05M]: 1M has more trailing zeros than any multiple of 100K.
        assert_eq!(infer_window(100_000, 10.0), Some(1_000_000));
        // [318K, 368K] holds no single-digit number; of 320K..360K the estimate 350K itself is nearest.
        assert_eq!(infer_window(35_000, 10.0), Some(350_000));
        // A percentage with a fraction was not rounded: [349.2K, 350.8K].
        assert_eq!(infer_window(77_700, 22.2), Some(350_000));
        // [124015, 124138] has no number of three significant digits; the estimate 124076 is rounded instead.
        assert_eq!(infer_window(123_456, 99.5), Some(124_000));
    }

    #[test]
    fn inference_declines_without_enough_signal() {
        assert_eq!(infer_window(12_000, 5.0), None);
        assert_eq!(infer_window(12_000, 9.9), None);
        // At 6% the range [394K, 502K] holds 400K and 500K alike, so nothing is guessed.
        assert_eq!(infer_window(27_600, 6.0), None);
        assert_eq!(infer_window(0, 50.0), None);
        assert_eq!(infer_window(1, 500.0), None);
        assert_eq!(infer_window(1000, f64::NAN), None);
        assert_eq!(infer_window(1000, f64::INFINITY), None);
        assert!(infer_window(u64::MAX, 10.0).is_some(), "no overflow");
    }

    #[derive(Debug, Clone, Copy)]
    enum Reporting {
        Rounded,
        Truncated,
    }

    fn reported_percent(used: u64, window: u64, reporting: Reporting) -> u64 {
        match reporting {
            Reporting::Truncated => used * 100 / window,
            Reporting::Rounded => (used * 200 + window) / (window * 2),
        }
    }

    /// The lowest percentage from which every token count is traced back to `window`, checked for each token count
    /// up to a full window.
    fn reliable_from(window: u64, reporting: Reporting) -> u64 {
        let lowest = format::to_u64(MIN_INFERENCE_PERCENT);
        let highest_miss = (1..=window)
            .filter_map(|used| {
                let percent = reported_percent(used, window, reporting);
                let inferred = infer_window(used, format::to_f64(percent));
                (percent >= lowest && inferred != Some(window)).then_some(percent)
            })
            .max();
        highest_miss.map_or(lowest, |percent| percent + 1)
    }

    #[test]
    fn real_windows_are_recovered_from_these_percentages_on() {
        // 10 is the lowest percentage inference runs at; the common round windows are right from there on. A window
        // with fewer trailing zeros needs a narrower range: below these percentages 350K is mistaken for 340K or
        // 360K, which `context.window` overrides.
        let expected = [
            (200_000, 10, 10),
            (400_000, 10, 10),
            (1_000_000, 10, 10),
            (350_000, 36, 53),
        ];
        let measured = expected.map(|(window, _, _)| {
            (
                window,
                reliable_from(window, Reporting::Rounded),
                reliable_from(window, Reporting::Truncated),
            )
        });
        assert_eq!(measured, expected, "(window, rounded, truncated)");
    }
}
