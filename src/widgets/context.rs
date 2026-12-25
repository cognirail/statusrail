//! `context` widget: how much of the model's window is in use, and when to compact.
//!
//! The bar and the figures are measured against the model's full window (`context_window_size`). The alert levels
//! follow `used_percentage`, which Claude Code reports as a share of the auto-compact window (of the full window when
//! auto-compact is off), so the alert fires before auto-compact does. A tick on the bar marks where the auto-compact
//! window ends, which is why the bar can turn red while it is still mostly empty.

use super::{Ctx, Spec};
use crate::config::{ContextConfig, Threshold};
use crate::format;
use crate::input::ContextWindow;
use crate::style;

pub const SPEC: Spec = Spec {
    id: "context",
    label: "Context",
    description: "Context in use against the model's window, with a compact hint as auto-compact gets close.",
    sample: "███┃░░░░░░ 31%(312K/1M) ⚠ compact",
    render: |ctx| Some(render(ctx)),
};

/// Below this `used_percentage` the auto-compact window is not worked out: a whole-number percentage is too coarse.
const MIN_TICK_PERCENT: f64 = 10.0;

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
            Self::Warn => Some("⚠ compact"),
            Self::Danger => Some("⛔ /compact"),
        }
    }
}

fn render(ctx: &Ctx<'_>) -> String {
    text(&ctx.input.context_window, &ctx.config.context)
}

fn text(window: &ContextWindow, config: &ContextConfig) -> String {
    let Some(compact_percent) = window.used_percentage else {
        let empty = bar(0.0, config.bar_width, Level::Safe, None);
        return format!("{empty} {}", style::paint(style::DIM, "0%(-/-)"));
    };
    let used = used_tokens(window);
    let level = level(config, compact_percent, used);
    let used_text = format::tokens(used);
    let (percent, figures) = match window.context_window_size.filter(|size| *size > 0) {
        Some(size) => (
            format::to_f64(used) * 100.0 / format::to_f64(size),
            // Window sizes are round: `1M`, not `1.0M`.
            format!("{used_text}/{}", format::tokens(size).replace(".0", "")),
        ),
        None => (compact_percent, used_text),
    };
    let figures = format!("{}%({figures})", format::to_u64(percent));
    let hint = level
        .hint()
        .map(|hint| format!(" {}", style::paint(level.color(), hint)))
        .unwrap_or_default();
    let tick = tick_cell(percent, compact_percent, config.bar_width);
    format!(
        "{} {}{hint}",
        bar(percent, config.bar_width, level, tick),
        style::paint(level.color(), &figures)
    )
}

/// The bar cell where the auto-compact window ends. `None` when it ends with the bar itself, as it does with
/// auto-compact off.
///
/// Claude Code does not report the window's size, so it comes from the two percentages of the same tokens. The nearest
/// cell is used because a window like 400K of 1M ends exactly between two cells, where rounding would move the tick.
fn tick_cell(percent: f64, compact_percent: f64, width: u8) -> Option<u8> {
    if compact_percent < MIN_TICK_PERCENT {
        return None;
    }
    let end = percent / compact_percent * f64::from(width);
    (1..width).find(|cell| (end - f64::from(*cell)).abs() <= 0.5)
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

fn level(config: &ContextConfig, compact_percent: f64, used: u64) -> Level {
    let reached = |threshold: Threshold| match threshold {
        Threshold::Percent(limit) => compact_percent >= limit,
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

fn bar(percent: f64, width: u8, level: Level, tick: Option<u8>) -> String {
    let covered = percent * f64::from(width) / 100.0;
    // Yellow blooms on dark backgrounds; a block one eighth lower keeps the warn bar the same visual height as the
    // green and red ones.
    let fill = if level == Level::Warn { "▇" } else { "█" };
    let mut bar = String::new();
    let mut color = "";
    for cell in 1..=width {
        let (cell_color, glyph) = if tick == Some(cell) {
            (style::BAR_TICK, "┃")
        } else if covered >= f64::from(cell) {
            (level.color(), fill)
        } else {
            (style::BAR_EMPTY, "░")
        };
        if cell_color != color {
            bar.push_str(cell_color);
            color = cell_color;
        }
        bar.push_str(glyph);
    }
    bar.push_str(style::RESET);
    bar
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::testing::{Sandbox, input};

    fn window(json: &str) -> ContextWindow {
        input(&format!(r#"{{"context_window":{json}}}"#)).context_window
    }

    /// A 1M model with `compact_percent` of the auto-compact window and `used` input tokens in use.
    fn at(compact_percent: f64, used: u64) -> ContextWindow {
        window(&format!(
            r#"{{"context_window_size":1000000,"used_percentage":{compact_percent},"current_usage":{{"input_tokens":{used}}}}}"#
        ))
    }

    fn plain(window: &ContextWindow, config: &ContextConfig) -> String {
        style::strip(&text(window, config))
    }

    #[test]
    fn local_sample_shows_the_models_full_window() {
        let sandbox = Sandbox::new("context", &[]);
        let input = input(
            r#"{"context_window":{"total_input_tokens":88677,"context_window_size":1000000,"used_percentage":22}}"#,
        );
        let config = Config::default();
        let rendered = render(&Ctx::new(&input, &config, &sandbox.env));
        assert_eq!(
            rendered,
            format!(
                "{}░░░{}┃{}░░░░░░{} {}",
                style::BAR_EMPTY,
                style::BAR_TICK,
                style::BAR_EMPTY,
                style::RESET,
                style::paint(style::SAFE, "9%(88K/1M)")
            )
        );
    }

    #[test]
    fn default_thresholds_follow_the_auto_compact_window() {
        let config = ContextConfig::default();
        let cases = [
            // Auto-compact at 400K.
            (74.0, 296_000, "██░┃░░░░░░ 30%(296K/1M)"),
            (75.0, 300_000, "▇▇▇┃░░░░░░ 30%(300K/1M) ⚠ compact"),
            (89.0, 356_000, "▇▇▇┃░░░░░░ 36%(356K/1M) ⚠ compact"),
            (90.0, 360_000, "███┃░░░░░░ 36%(360K/1M) ⛔ /compact"),
            // Auto-compact off: the same tokens are a share of the full window.
            (36.0, 360_000, "███░░░░░░░ 36%(360K/1M)"),
            (75.0, 750_000, "▇▇▇▇▇▇▇░░░ 75%(750K/1M) ⚠ compact"),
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
                "{}▇▇▇{}┃{}░░░░░░{} {} {}",
                style::WARN,
                style::BAR_TICK,
                style::BAR_EMPTY,
                style::RESET,
                style::paint(style::WARN, "32%(320K/1M)"),
                style::paint(style::WARN, "⚠ compact")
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
    fn missing_percentage_shows_an_empty_bar() {
        let config = ContextConfig::default();
        let rendered = text(&window(r#"{"total_input_tokens":5000}"#), &config);
        assert_eq!(style::strip(&rendered), "░░░░░░░░░░ 0%(-/-)");
        assert!(rendered.ends_with(&style::paint(style::DIM, "0%(-/-)")));
    }

    #[test]
    fn without_a_window_size_the_reported_percentage_stands_alone() {
        let config = ContextConfig::default();
        for size in ["", r#""context_window_size":0,"#] {
            let window = window(&format!(
                r#"{{{size}"used_percentage":22,"current_usage":{{"input_tokens":12000}}}}"#
            ));
            assert_eq!(plain(&window, &config), "██░░░░░░░░ 22%(12K)");
        }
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
    fn tick_stays_put_when_the_reported_percentage_is_a_whole_number() {
        // 400K of 1M, from the first percentage that shows a tick up to a full window, rounded either way.
        for used in (44_000..=400_000).step_by(1_000) {
            let exact = f64::from(used) / 4_000.0;
            for reported in [exact, exact.floor(), exact.round(), exact.ceil()] {
                let percent = f64::from(used) / 10_000.0;
                assert_eq!(
                    tick_cell(percent, reported, 10),
                    Some(4),
                    "{used} {reported}"
                );
            }
        }
    }

    #[test]
    fn no_tick_when_the_window_ends_with_the_bar_or_cannot_be_worked_out() {
        assert_eq!(tick_cell(36.0, 36.0, 10), None, "auto-compact off");
        assert_eq!(
            tick_cell(35.6, 36.0, 10),
            None,
            "off, percentage rounded up"
        );
        assert_eq!(tick_cell(3.6, 9.0, 10), None, "too early to tell");
        assert_eq!(tick_cell(0.0, 0.0, 10), None);
        assert_eq!(tick_cell(0.0, 50.0, 10), None, "no token counts yet");
        assert_eq!(tick_cell(36.0, 90.0, 0), None);
        assert_eq!(tick_cell(36.0, 90.0, 1), None);
    }

    #[test]
    fn tick_replaces_one_cell_even_when_the_window_is_overrun() {
        let config = ContextConfig::default();
        assert_eq!(
            plain(&at(125.0, 500_000), &config),
            "███┃█░░░░░ 50%(500K/1M) ⛔ /compact"
        );
    }

    #[test]
    fn bar_fills_whole_cells_only_and_stays_within_its_width() {
        let cells = |percent: f64, width: u8| style::strip(&bar(percent, width, Level::Safe, None));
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
}
