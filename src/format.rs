//! Number formatting shared by widgets, plus the only two numeric casts in the crate.

/// `1493110445` → `1.5B`, `1234567` → `1.2M`, `305000` → `305K`, `1500` → `1.5K`, `999` → `999`.
pub fn tokens(count: u64) -> String {
    if count >= 1_000_000_000 {
        let tenths = (count + 50_000_000) / 100_000_000;
        format!("{}.{}B", tenths / 10, tenths % 10)
    } else if count >= 1_000_000 {
        let tenths = (count + 50_000) / 100_000;
        format!("{}.{}M", tenths / 10, tenths % 10)
    } else if count >= 10_000 {
        format!("{}K", count / 1_000)
    } else if count >= 1_000 {
        let tenths = (count + 50) / 100;
        format!("{}.{}K", tenths / 10, tenths % 10)
    } else {
        count.to_string()
    }
}

/// `10.004` → `$10.00`.
pub fn cost(usd: f64) -> String {
    format!("${usd:.2}")
}

/// Milliseconds → `1h2m`, or `7m` under an hour.
pub fn duration(millis: u64) -> String {
    let minutes = millis / 60_000;
    if minutes >= 60 {
        format!("{}h{}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

/// Rounds to the nearest whole number; negative and non-finite values become 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The value is clamped to 0..=u64::MAX first; `as` then saturates. Remove when: std gains a checked f64→u64."
)]
pub fn to_u64(value: f64) -> u64 {
    if value.is_finite() && value > 0.0 {
        value.round() as u64
    } else {
        0
    }
}

/// A token count or percentage as `f64`. Exact below 2^53, far above any token count.
#[expect(
    clippy::cast_precision_loss,
    reason = "Token counts are far below 2^53, where u64→f64 is exact. Remove when: never."
)]
pub fn to_f64(value: u64) -> f64 {
    value as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_pick_the_unit_by_size() {
        assert_eq!(tokens(999), "999");
        assert_eq!(tokens(1_500), "1.5K");
        assert_eq!(tokens(9_999), "10.0K");
        assert_eq!(tokens(305_000), "305K");
        assert_eq!(tokens(999_999), "999K");
        assert_eq!(tokens(1_000_000), "1.0M");
        assert_eq!(tokens(24_940_000), "24.9M");
        assert_eq!(tokens(999_940_000), "999.9M");
        assert_eq!(tokens(1_493_110_445), "1.5B");
    }

    #[test]
    fn cost_and_duration() {
        assert_eq!(cost(10.004), "$10.00");
        assert_eq!(cost(0.214), "$0.21");
        assert_eq!(duration(59_999), "0m");
        assert_eq!(duration(7 * 60_000), "7m");
        assert_eq!(duration(62 * 60_000), "1h2m");
    }

    #[test]
    fn casts_are_safe_at_the_edges() {
        assert_eq!(to_u64(-3.0), 0);
        assert_eq!(to_u64(f64::NAN), 0);
        assert_eq!(to_u64(2.5), 3);
        assert_eq!(to_u64(f64::INFINITY), 0);
        assert!((to_f64(400_000) - 400_000.0).abs() < f64::EPSILON);
    }
}
