//! The user's configuration: which widgets go on which line, thresholds, refresh interval, custom widgets.
//!
//! Stored as TOML at [`crate::env::Env::config_path`]. The configurator page reads and writes the same struct as JSON,
//! so field names here are the contract for both.

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::integrations;
use crate::widgets;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Seconds between timer-driven re-renders. `statusrail setup` writes it to Claude Code's
    /// `statusLine.refreshInterval`; it is what keeps cost and tokens moving while only subagents are working.
    pub refresh_interval: u32,
    pub separator: String,
    /// One inner list per output line; each entry is a widget id, an integration id, a custom widget id, or the
    /// [`integrations::SLOT`] placeholder.
    pub lines: Vec<Vec<String>>,
    pub context: ContextConfig,
    pub tokens: TokensConfig,
    pub spend: SpendConfig,
    pub custom: Vec<CustomWidget>,
}

impl Default for Config {
    fn default() -> Self {
        let line = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        Self {
            refresh_interval: 5,
            separator: " │ ".to_owned(),
            lines: vec![
                line(&["project", "context", "duration", "tasks"]),
                line(&["model", "tokens", "limits", "spend", integrations::SLOT]),
            ],
            context: ContextConfig::default(),
            tokens: TokensConfig::default(),
            spend: SpendConfig::default(),
            custom: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContextConfig {
    /// Yellow from here on, with a compact hint.
    pub warn: Threshold,
    /// Red from here on, with the `/compact` command.
    pub danger: Threshold,
    pub bar_width: u8,
    /// The auto-compact window in tokens, for the `used/window` figure. Unset: inferred from stdin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            warn: Threshold::Percent(75.0),
            danger: Threshold::Percent(90.0),
            bar_width: 10,
            window: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TokensConfig {
    /// Label in front of the subagent total, e.g. `tok 24.9M +sub 7.6M`.
    pub sub_label: String,
}

impl Default for TokensConfig {
    fn default() -> Self {
        Self {
            sub_label: "sub".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpendConfig {
    /// Per-session cost baselines older than this many days are dropped.
    pub keep_days: u32,
}

impl Default for SpendConfig {
    fn default() -> Self {
        Self { keep_days: 7 }
    }
}

/// A user-defined widget: fixed text, or the first line of a shell command's stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomWidget {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Run with `sh -c`; receives the same stdin JSON as statusrail. Empty output hides the widget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Seconds to reuse the command's last output. 0 runs it on every render.
    #[serde(default = "default_ttl")]
    pub ttl: u64,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Show the widget only when this path exists (`~/` allowed). This is the detection rule for user-defined
    /// integrations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_path: Option<String>,
}

fn default_ttl() -> u64 {
    60
}

fn default_timeout_ms() -> u64 {
    1000
}

/// A context alert threshold: a share of the auto-compact window (`"75%"`) or a token count (`300000`, `"300K"`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawThreshold", into = "RawThreshold")]
pub enum Threshold {
    Percent(f64),
    Tokens(u64),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum RawThreshold {
    Count(u64),
    Text(String),
}

impl From<Threshold> for RawThreshold {
    fn from(threshold: Threshold) -> Self {
        match threshold {
            Threshold::Percent(percent) => Self::Text(format!("{percent}%")),
            Threshold::Tokens(tokens) => Self::Count(tokens),
        }
    }
}

impl TryFrom<RawThreshold> for Threshold {
    type Error = String;

    fn try_from(raw: RawThreshold) -> Result<Self, Self::Error> {
        let text = match raw {
            // Through the same checks as text, so `0` is rejected like `"0"`.
            RawThreshold::Count(tokens) => tokens.to_string(),
            RawThreshold::Text(text) => text,
        };
        let text = text.trim();
        let invalid =
            || format!("invalid threshold {text:?}: use \"75%\", 300000, \"300K\" or \"1.5M\"");
        if let Some(percent) = text.strip_suffix('%') {
            let percent: f64 = percent.trim().parse().map_err(|_| invalid())?;
            return if percent > 0.0 && percent <= 100.0 {
                Ok(Self::Percent(percent))
            } else {
                Err(invalid())
            };
        }
        let (digits, unit) = match text.chars().last() {
            Some('k' | 'K') => (text.get(..text.len() - 1), 1_000.0),
            Some('m' | 'M') => (text.get(..text.len() - 1), 1_000_000.0),
            _ => (Some(text), 1.0),
        };
        let number: f64 = digits
            .ok_or_else(invalid)?
            .trim()
            .parse()
            .map_err(|_| invalid())?;
        if number.is_finite() && number > 0.0 {
            Ok(Self::Tokens(crate::format::to_u64(number * unit)))
        } else {
            Err(invalid())
        }
    }
}

/// The outcome of reading the config file. A broken file never stops the status line: defaults are used and `error`
/// is shown as an extra line.
#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum ConfigError {
    Read(std::io::Error),
    Parse(toml::de::Error),
    Encode(toml::ser::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => write!(formatter, "cannot read config: {error}"),
            Self::Parse(error) => write!(formatter, "invalid config: {}", error.message()),
            Self::Encode(error) => write!(formatter, "cannot encode config: {error}"),
        }
    }
}

impl Config {
    /// Reads the config file. A missing file is the default config, not an error.
    pub fn load(path: &Path) -> Loaded {
        match Self::read(path) {
            Ok(config) => Loaded {
                config,
                error: None,
            },
            Err(error) => Loaded {
                config: Self::default(),
                error: Some(error.to_string()),
            },
        }
    }

    pub fn read(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(ConfigError::Parse),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(ConfigError::Read(error)),
        }
    }

    pub fn to_toml(&self) -> Result<String, ConfigError> {
        toml::to_string_pretty(self).map_err(ConfigError::Encode)
    }

    /// Mistakes that parse but cannot work: unknown ids in the layout, custom widgets that clash or do nothing.
    /// Shown by `statusrail check` and by the configurator before saving.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.refresh_interval == 0 {
            problems.push("refresh_interval must be at least 1 second".to_owned());
        }
        if self.context.window == Some(0) {
            problems.push("context.window must be greater than 0".to_owned());
        }
        for (index, custom) in self.custom.iter().enumerate() {
            if widgets::is_reserved(&custom.id) {
                problems.push(format!("custom widget id {:?} is a built-in id", custom.id));
            }
            if self
                .custom
                .iter()
                .take(index)
                .any(|other| other.id == custom.id)
            {
                problems.push(format!("custom widget id {:?} is defined twice", custom.id));
            }
            if custom.text.is_none() && custom.command.is_none() {
                problems.push(format!(
                    "custom widget {:?} needs `text` or `command`",
                    custom.id
                ));
            }
        }
        for id in self.lines.iter().flatten() {
            let known =
                widgets::is_reserved(id) || self.custom.iter().any(|custom| &custom.id == id);
            if !known {
                problems.push(format!("unknown widget {id:?} in `lines`"));
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_threshold_and_zero_window_are_refused() {
        assert!(toml::from_str::<Config>("[context]\ndanger = 0\n").is_err());
        assert!(toml::from_str::<Config>("[context]\ndanger = 300000\n").is_ok());
        let config: Config = toml::from_str("[context]\nwindow = 0\n").unwrap();
        assert_eq!(config.problems(), ["context.window must be greater than 0"]);
    }

    #[test]
    fn default_round_trips_through_toml() {
        let config = Config::default();
        let text = config.to_toml().unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed, config);
        assert!(config.problems().is_empty(), "{:?}", config.problems());
    }

    #[test]
    fn thresholds_accept_percent_and_token_forms() {
        let config: Config =
            toml::from_str("[context]\nwarn = \"60%\"\ndanger = \"1.5M\"").unwrap();
        assert_eq!(config.context.warn, Threshold::Percent(60.0));
        assert_eq!(config.context.danger, Threshold::Tokens(1_500_000));
        let config: Config = toml::from_str("[context]\nwarn = 300000\ndanger = \"500k\"").unwrap();
        assert_eq!(config.context.warn, Threshold::Tokens(300_000));
        assert_eq!(config.context.danger, Threshold::Tokens(500_000));
    }

    #[test]
    fn bad_threshold_and_unknown_key_are_rejected() {
        assert!(toml::from_str::<Config>("[context]\nwarn = \"150%\"").is_err());
        assert!(toml::from_str::<Config>("[context]\nwarn = \"soon\"").is_err());
        assert!(toml::from_str::<Config>("refresh = 3").is_err());
    }

    #[test]
    fn json_and_toml_share_one_shape() {
        let json = r#"{"refresh_interval":2,"lines":[["model"],["cost-note"]],
            "context":{"warn":"70%","danger":350000},
            "custom":[{"id":"cost-note","text":"hi"}]}"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.refresh_interval, 2);
        assert_eq!(config.context.danger, Threshold::Tokens(350_000));
        assert_eq!(config.custom.first().map(|custom| custom.ttl), Some(60));
        assert_eq!(config.problems(), [] as [std::string::String; 0]);
        let back: Config = toml::from_str(&config.to_toml().unwrap()).unwrap();
        assert_eq!(back, config);
    }

    #[test]
    fn problems_name_what_is_wrong() {
        let mut config = Config {
            refresh_interval: 0,
            ..Config::default()
        };
        config.lines.push(vec!["nope".to_owned()]);
        config.custom.push(CustomWidget {
            id: "model".to_owned(),
            text: None,
            command: None,
            ttl: 60,
            timeout_ms: 1000,
            when_path: None,
        });
        let problems = config.problems().join("\n");
        assert!(problems.contains("refresh_interval"));
        assert!(problems.contains("\"nope\""));
        assert!(problems.contains("built-in id"));
        assert!(problems.contains("needs `text` or `command`"));
    }

    #[test]
    fn missing_file_is_default_and_broken_file_reports() {
        let dir = std::env::temp_dir().join(format!("statusrail-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let loaded = Config::load(&dir.join("absent.toml"));
        assert!(loaded.error.is_none());
        let broken = dir.join("broken.toml");
        std::fs::write(&broken, "lines = 3").unwrap();
        let loaded = Config::load(&broken);
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.error.unwrap().contains("invalid config"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
