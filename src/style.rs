//! Colors (Tokyo Night, 24-bit) and the two helpers every widget uses to apply them.
//!
//! Widgets always emit color; [`strip`] removes it at the end when `NO_COLOR` is set.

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
}
