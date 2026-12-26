//! Colors (Tokyo Night, 24-bit) and the two helpers every widget uses to apply them.
//!
//! Widgets always emit color; [`strip`] removes it at the end when `NO_COLOR` is set.

use serde::{Deserialize, Serialize};

use crate::settings::{Kind, Setting};

pub const RESET: &str = "\x1b[0m";
pub const DIM: &str = "\x1b[2m";

pub const MODEL: &str = "\x1b[38;2;122;162;247m";
pub const FOLDER: &str = "\x1b[38;2;224;175;104m";
pub const BRANCH: &str = "\x1b[38;2;187;154;247m";
pub const SAFE: &str = "\x1b[38;2;158;206;106m";
pub const WARN: &str = "\x1b[38;2;224;175;104m";
pub const DANGER: &str = "\x1b[38;2;247;118;142m";
pub const SECONDARY: &str = "\x1b[38;2;86;95;137m";
pub const ACCENT: &str = "\x1b[38;2;255;158;100m";
pub const INFO: &str = "\x1b[38;2;125;207;255m";
pub const BAR_EMPTY: &str = "\x1b[38;2;100;110;150m";
pub const BAR_TICK: &str = "\x1b[38;2;192;202;245m";

/// A 24-bit color, written `#rrggbb` in the config file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color {
    red: u8,
    green: u8,
    blue: u8,
}

impl Color {
    /// The escape sequence that puts this color behind the text after it.
    pub fn background(self) -> String {
        format!("\x1b[48;2;{};{};{}m", self.red, self.green, self.blue)
    }
}

impl Setting for Option<Color> {
    const KIND: Kind = Kind::OptionalColor;
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
    }
}

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let invalid = || format!("invalid color {text:?}: use \"#rrggbb\", like \"#222a3a\"");
        // Six hex digits and nothing else: `from_str_radix` alone would take a sign.
        let hex = text
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .ok_or_else(invalid)?;
        let [_, red, green, blue] = u32::from_str_radix(hex, 16)
            .map_err(|_| invalid())?
            .to_be_bytes();
        Ok(Self { red, green, blue })
    }
}

/// `text` in `color`, followed by a reset.
pub fn paint(color: &str, text: &str) -> String {
    format!("{color}{text}{RESET}")
}

/// Removes ANSI CSI sequences (`ESC [ … final-byte`).
pub fn strip(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
        } else if chars.next() == Some('[') {
            // Skip parameter bytes up to and including the final byte (`@`..=`~`).
            chars
                .by_ref()
                .find(|follower| ('\x40'..='\x7e').contains(follower));
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_removes_what_paint_adds() {
        let painted = format!(
            "{} {DIM}│{RESET} {}",
            paint(MODEL, "Opus 4.6"),
            paint(SAFE, "██░")
        );
        assert_eq!(strip(&painted), "Opus 4.6 │ ██░");
    }

    #[test]
    fn a_color_is_six_hex_digits_after_a_hash() {
        let color = Color::try_from("#222A3a".to_owned()).unwrap();
        assert_eq!(color.background(), "\x1b[48;2;34;42;58m");
        assert_eq!(String::from(color), "#222a3a");
        assert_eq!(strip(&format!("{}█ ", color.background())), "█ ");
        for bad in [
            "", "222a3a", "#fff", "#+12345", "#222a3g", "#222a3a0", "red",
        ] {
            assert!(Color::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }
}
