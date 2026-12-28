//! The user's configuration: which widgets go on which line, each widget's settings, refresh interval, custom
//! widgets.
//!
//! Stored as TOML at [`crate::env::Env::config_path`]. The configurator page reads and writes the same struct as JSON,
//! so field names here are the contract for both. A widget's settings are a table named after the widget's id, and
//! its struct lives in the widget's file.

use std::fmt;
use std::num::NonZeroU32;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::integrations;
use crate::settings::{Kind, Setting, settings};
use crate::widgets;
use crate::widgets::context::ContextConfig;
use crate::widgets::limits::LimitsConfig;
use crate::widgets::spend::SpendConfig;
use crate::widgets::tasks::TasksConfig;
use crate::widgets::tokens::TokensConfig;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// One inner list per output line; each entry is a widget id, an integration id, a custom widget id, or the
    /// [`integrations::SLOT`] placeholder.
    pub lines: Vec<Vec<String>>,
    pub general: GeneralConfig,
    pub context: ContextConfig,
    pub tasks: TasksConfig,
    pub tokens: TokensConfig,
    pub limits: LimitsConfig,
    pub spend: SpendConfig,
    pub custom: Vec<CustomWidget>,
}

impl Default for Config {
    fn default() -> Self {
        let line = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        Self {
            lines: vec![
                line(&["project", "context", "duration", "tasks"]),
                line(&["model", "tokens", "limits", "spend", integrations::SLOT]),
            ],
            general: GeneralConfig::default(),
            context: ContextConfig::default(),
            tasks: TasksConfig::default(),
            tokens: TokensConfig::default(),
            limits: LimitsConfig::default(),
            spend: SpendConfig::default(),
            custom: Vec::new(),
        }
    }
}

settings! {
    /// The `[general]` table of the config file: what is not a widget's.
    pub struct GeneralConfig {
        refresh_interval: NonZeroU32 = NonZeroU32::new(5).unwrap_or(NonZeroU32::MIN), "Refresh interval (seconds)", "Re-renders on a timer, so cost and tokens keep moving while only subagents are working. Claude Code picks up a new value after you run `statusrail setup`.";
        separator: String = " │ ".to_owned(), "Separator", "Printed between widgets. Spaces count.";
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

/// A context alert threshold: a share of the auto-compact window, or of the full window when auto-compact is off
/// (`"75%"`), or a token count (`300000`, `"300K"`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawThreshold", into = "RawThreshold")]
pub enum Threshold {
    Percent(f64),
    Tokens(u64),
}

impl Setting for Threshold {
    const KIND: Kind = Kind::Threshold;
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
    fn zero_threshold_is_refused() {
        assert!(toml::from_str::<Config>("[context]\ndanger = 0\n").is_err());
        assert!(toml::from_str::<Config>("[context]\ndanger = 300000\n").is_ok());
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
        assert!(toml::from_str::<Config>("[general]\nrefresh = 3").is_err());
    }

    #[test]
    fn refresh_interval_starts_at_one_second() {
        assert!(toml::from_str::<Config>("[general]\nrefresh_interval = 0").is_err());
        let config: Config = toml::from_str("[general]\nrefresh_interval = 1").unwrap();
        assert_eq!(config.general.refresh_interval.get(), 1);
        assert_eq!(Config::default().general.refresh_interval.get(), 5);
    }

    #[test]
    fn bar_style_is_one_character_per_cell_kind() {
        let config: Config = toml::from_str(
            "[context]\nbar_fill = \"■\"\nbar_warn_fill = \"▇\"\nbar_empty = \"□\"\nbar_tick = \"|\"\nbar_partial = \"▏▎▍▌▋▊▉\"",
        )
        .unwrap();
        assert_eq!(config.context.bar_fill, '■');
        assert_eq!(config.context.bar_warn_fill, Some('▇'));
        assert_eq!(config.context.bar_empty, '□');
        assert_eq!(config.context.bar_tick, '|');
        assert_eq!(config.context.bar_partial, "▏▎▍▌▋▊▉");
        let back: Config = toml::from_str(&config.to_toml().unwrap()).unwrap();
        assert_eq!(back, config);
        let tracked: Config =
            toml::from_str("[context]\nbar_empty = \" \"\nbar_track = \"#222a3a\"").unwrap();
        assert!(tracked.context.bar_track.is_some());
        let back: Config = toml::from_str(&tracked.to_toml().unwrap()).unwrap();
        assert_eq!(back, tracked);
        for bad in [
            "bar_fill = \"██\"",
            "bar_empty = \"\"",
            "bar_tick = 1",
            "bar_track = \"\"",
            "bar_track = \"blue\"",
        ] {
            assert!(
                toml::from_str::<Config>(&format!("[context]\n{bad}")).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn json_and_toml_share_one_shape() {
        let json = r#"{"general":{"refresh_interval":2},"lines":[["model"],["cost-note"]],
            "context":{"warn":"70%","danger":350000,"bar_warn_fill":null},
            "custom":[{"id":"cost-note","text":"hi"}]}"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.general.refresh_interval.get(), 2);
        assert_eq!(config.context.bar_warn_fill, None);
        assert_eq!(config.context.danger, Threshold::Tokens(350_000));
        assert_eq!(config.custom.first().map(|custom| custom.ttl), Some(60));
        assert_eq!(config.problems(), [] as [std::string::String; 0]);
        let back: Config = toml::from_str(&config.to_toml().unwrap()).unwrap();
        assert_eq!(back, config);
    }

    #[test]
    fn problems_name_what_is_wrong() {
        let mut config = Config::default();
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
