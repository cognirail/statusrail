//! Declared settings: one line per setting gives its key, type, default, and the text the configure page shows.
//!
//! [`settings!`] turns a list of those lines into a table of the config file: the struct serde reads and writes, its
//! defaults, and the [`Opt`] list the configure page builds the table's form from. A setting's type decides both what
//! the config file accepts and which field the page shows ([`Setting::KIND`]), so the two cannot disagree.

use std::num::NonZeroU32;

use serde::Serialize;

/// One setting, as the configure page needs it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Opt {
    pub key: &'static str,
    /// Names the setting on the page and in its error messages.
    pub label: &'static str,
    /// Shown under the field; text between backticks is set as code. Empty for none.
    pub hint: &'static str,
    #[serde(flatten)]
    pub kind: Kind,
}

/// What a setting holds, which decides its field on the configure page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// One character.
    Glyph,
    /// One character, or not set.
    OptionalGlyph,
    Text,
    /// A whole number from `min` to `max`.
    Whole {
        min: u64,
        max: u64,
    },
    /// A [`crate::config::Threshold`].
    Threshold,
    /// A [`crate::style::Color`], or not set.
    OptionalColor,
}

/// A type a setting can have.
pub trait Setting {
    const KIND: Kind;
}

impl Setting for char {
    const KIND: Kind = Kind::Glyph;
}

impl Setting for Option<char> {
    const KIND: Kind = Kind::OptionalGlyph;
}

impl Setting for String {
    const KIND: Kind = Kind::Text;
}

impl Setting for u8 {
    const KIND: Kind = Kind::Whole { min: 0, max: 255 };
}

impl Setting for u32 {
    const KIND: Kind = Kind::Whole {
        min: 0,
        max: 4_294_967_295,
    };
}

impl Setting for NonZeroU32 {
    const KIND: Kind = Kind::Whole {
        min: 1,
        max: 4_294_967_295,
    };
}

/// Declares a table of the config file. Each line is `key: Type = default, "label", "hint";`.
macro_rules! settings {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $field:ident: $type:ty = $default:expr, $label:literal, $hint:literal; )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $( pub $field: $type, )*
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    $( $field: $default, )*
                }
            }
        }

        impl $name {
            pub const OPTIONS: &'static [$crate::settings::Opt] = &[
                $( $crate::settings::Opt {
                    key: stringify!($field),
                    label: $label,
                    hint: $hint,
                    kind: <$type as $crate::settings::Setting>::KIND,
                }, )*
            ];
        }
    };
}

pub(crate) use settings;
