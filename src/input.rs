//! The JSON Claude Code writes to the status line command's stdin.
//!
//! Every field is optional: Claude Code adds and drops fields between versions, and a status line must keep rendering.
//! A `null` where an object is expected is read as that object's default.

use serde::{Deserialize, Deserializer};

fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Input {
    pub session_id: Option<String>,
    pub transcript_path: Option<String>,
    pub cwd: Option<String>,
    /// Changes once per user prompt; the spend widget uses it to show the cost of the current turn.
    pub prompt_id: Option<String>,
    pub session_name: Option<String>,
    pub version: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub model: Model,
    #[serde(deserialize_with = "lenient")]
    pub workspace: Workspace,
    #[serde(deserialize_with = "lenient")]
    pub effort: Effort,
    #[serde(deserialize_with = "lenient")]
    pub cost: Cost,
    #[serde(deserialize_with = "lenient")]
    pub context_window: ContextWindow,
    #[serde(deserialize_with = "lenient")]
    pub rate_limits: RateLimits,
    /// The stdin text exactly as received, passed on to custom widget commands.
    #[serde(skip)]
    pub raw: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Model {
    pub id: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub current_dir: Option<String>,
    pub project_dir: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Effort {
    pub level: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Cost {
    /// Session cost in USD. Includes subagents.
    pub total_cost_usd: Option<f64>,
    pub total_duration_ms: Option<u64>,
    pub total_api_duration_ms: Option<u64>,
    pub total_lines_added: Option<u64>,
    pub total_lines_removed: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ContextWindow {
    pub total_input_tokens: Option<u64>,
    pub total_output_tokens: Option<u64>,
    /// The model's full window. Auto-compact usually triggers well before it.
    pub context_window_size: Option<u64>,
    /// Share of the auto-compact window in use (of the full window when auto-compact is off). Absent before the
    /// first API response.
    pub used_percentage: Option<f64>,
    pub remaining_percentage: Option<f64>,
    #[serde(deserialize_with = "lenient")]
    pub current_usage: CurrentUsage,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CurrentUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_creation_input_tokens: Option<u64>,
    pub cache_read_input_tokens: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RateLimits {
    #[serde(deserialize_with = "lenient")]
    pub five_hour: RateLimit,
    #[serde(deserialize_with = "lenient")]
    pub seven_day: RateLimit,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RateLimit {
    pub used_percentage: Option<f64>,
    /// Unix epoch seconds.
    pub resets_at: Option<i64>,
}

impl Input {
    /// Parses stdin. An empty or malformed payload is an error: the caller prints a one-line fallback.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let mut input: Self = serde_json::from_str(text)?;
        text.clone_into(&mut input.raw);
        Ok(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_null_objects_become_defaults() {
        let input = Input::parse(
            r#"{"session_id":"s","rate_limits":null,"context_window":{"current_usage":null}}"#,
        )
        .unwrap();
        assert_eq!(input.session_id.as_deref(), Some("s"));
        assert!(input.rate_limits.five_hour.used_percentage.is_none());
        assert!(input.context_window.current_usage.input_tokens.is_none());
    }

    #[test]
    fn empty_stdin_is_an_error() {
        assert!(Input::parse("").is_err());
    }
}
