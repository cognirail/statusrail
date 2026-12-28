//! `limits` widget: how much of the 5-hour and 7-day rate limits is used and when each resets.
//!
//! Reads only what Claude Code puts on stdin; it never touches credentials or the network.

use std::fmt::Display;

use chrono::{DateTime, TimeZone};

use super::{Ctx, Spec, placeholder};
use crate::format;
use crate::input::{RateLimit, RateLimits};
use crate::settings::settings;
use crate::style;

pub const SPEC: Spec = Spec {
    id: "limits",
    label: "Limits",
    description: "Usage of the 5-hour and 7-day rate limits and when each resets.",
    sample: "5h 54% →14:30 · 7d 15% →12-26 09:00",
    options: LimitsConfig::OPTIONS,
    render,
};

settings! {
    /// The `[limits]` table of the config file.
    pub struct LimitsConfig {
        placeholder: String = "5h - · 7d -".to_owned(), "Placeholder", "Shown while Claude Code reports no limits: before the first reply, and always with an API key. Empty: hidden until then.";
    }
}

fn render(ctx: &Ctx<'_>) -> Option<String> {
    text(&ctx.input.rate_limits, &ctx.env.now)
        .or_else(|| placeholder(&ctx.config.limits.placeholder))
}

fn text<Tz>(limits: &RateLimits, now: &DateTime<Tz>) -> Option<String>
where
    Tz: TimeZone,
    Tz::Offset: Display,
{
    let windows: Vec<String> = [("5h", &limits.five_hour), ("7d", &limits.seven_day)]
        .into_iter()
        .filter_map(|(label, limit)| window(label, limit, now))
        .collect();
    let separator = style::paint(style::DIM, " · ");
    (!windows.is_empty()).then(|| windows.join(&separator))
}

/// One window, e.g. `5h 54% →14:30`. `None` when its usage is not reported.
fn window<Tz>(label: &str, limit: &RateLimit, now: &DateTime<Tz>) -> Option<String>
where
    Tz: TimeZone,
    Tz::Offset: Display,
{
    let percent = format::to_u64(limit.used_percentage?);
    let color = match percent {
        0..=50 => style::SAFE,
        51..=80 => style::WARN,
        _ => style::DANGER,
    };
    let mut text = format!(
        "{} {}",
        style::paint(style::SECONDARY, label),
        style::paint(color, &format!("{percent}%"))
    );
    let reset = limit
        .resets_at
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .map(|utc| utc.with_timezone(&now.timezone()));
    if let Some(reset) = reset {
        let pattern = if reset.date_naive() == now.date_naive() {
            "%H:%M"
        } else {
            "%m-%d %H:%M"
        };
        let time = format!("→{}", reset.format(pattern));
        text.push(' ');
        text.push_str(&style::paint(style::SECONDARY, &time));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, Local};

    use super::*;
    use crate::config::Config;
    use crate::testing::{Sandbox, input};

    fn limit(used_percentage: Option<f64>, resets_at: Option<i64>) -> RateLimit {
        RateLimit {
            used_percentage,
            resets_at,
        }
    }

    /// 2026-12-24 10:00 at UTC+8.
    fn now() -> DateTime<FixedOffset> {
        FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 24, 10, 0, 0)
            .unwrap()
    }

    fn at(day: u32, hour: u32, minute: u32) -> i64 {
        let moment = now()
            .timezone()
            .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .unwrap();
        moment.timestamp()
    }

    fn plain(five_hour: RateLimit, seven_day: RateLimit) -> Option<String> {
        let limits = RateLimits {
            five_hour,
            seven_day,
        };
        text(&limits, &now()).map(|text| style::strip(&text))
    }

    #[test]
    fn same_day_reset_shows_the_time_and_other_days_add_the_date() {
        assert_eq!(
            plain(
                limit(Some(54.0), Some(at(24, 14, 30))),
                limit(Some(15.0), Some(at(26, 9, 0)))
            )
            .as_deref(),
            Some("5h 54% →14:30 · 7d 15% →12-26 09:00")
        );
    }

    #[test]
    fn the_day_is_judged_in_local_time_not_utc() {
        // 2026-12-25 00:30 at UTC+8 is still the 24th in UTC.
        assert_eq!(
            plain(limit(Some(1.0), Some(at(25, 0, 30))), limit(None, None)).as_deref(),
            Some("5h 1% →12-25 00:30")
        );
        assert_eq!(
            plain(limit(Some(1.0), Some(at(24, 23, 59))), limit(None, None)).as_deref(),
            Some("5h 1% →23:59")
        );
    }

    #[test]
    fn only_reported_windows_are_shown() {
        assert_eq!(
            plain(limit(None, Some(at(24, 14, 30))), limit(Some(15.4), None)).as_deref(),
            Some("7d 15%")
        );
        assert_eq!(
            plain(limit(Some(99.5), None), limit(None, None)).as_deref(),
            Some("5h 100%")
        );
        assert_eq!(
            plain(limit(None, None), limit(None, Some(at(26, 9, 0)))),
            None
        );
    }

    #[test]
    fn percentage_color_follows_the_bands() {
        let cases = [
            (0.0, style::SAFE),
            (50.0, style::SAFE),
            (50.6, style::WARN),
            (80.0, style::WARN),
            (81.0, style::DANGER),
            (100.0, style::DANGER),
        ];
        for (used, color) in cases {
            let rendered = window("5h", &limit(Some(used), None), &now()).unwrap();
            let percent = format!("{}%", format::to_u64(used));
            assert_eq!(
                rendered,
                format!(
                    "{} {}",
                    style::paint(style::SECONDARY, "5h"),
                    style::paint(color, &percent)
                ),
                "{used}"
            );
        }
    }

    #[test]
    fn reads_limits_from_stdin_and_the_clock_from_env() {
        let mut sandbox = Sandbox::new("limits", &[]);
        let noon = Local.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap();
        sandbox.env.now = noon;
        let later_today = Local.with_ymd_and_hms(2026, 12, 24, 14, 30, 0).unwrap();
        let in_two_days = Local.with_ymd_and_hms(2026, 12, 26, 9, 0, 0).unwrap();
        let input = input(&format!(
            r#"{{"rate_limits":{{"five_hour":{{"used_percentage":54,"resets_at":{}}},"seven_day":{{"used_percentage":15,"resets_at":{}}}}}}}"#,
            later_today.timestamp(),
            in_two_days.timestamp()
        ));
        let config = Config::default();
        let rendered = render(&Ctx::new(&input, &config, &sandbox.env)).unwrap();
        assert_eq!(
            style::strip(&rendered),
            "5h 54% →14:30 · 7d 15% →12-26 09:00"
        );
    }
}
