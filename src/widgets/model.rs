//! `model` widget: the model's short name and the session's reasoning effort.

use super::{Ctx, Spec};
use crate::style;

pub const SPEC: Spec = Spec {
    id: "model",
    label: "Model",
    description: "Model name and reasoning effort. Opus, Sonnet and Haiku are shortened to family and version.",
    sample: "◆ Opus 4.6(H)",
    options: &[],
    render: |ctx| Some(render(ctx)),
};

const FAMILIES: [&str; 3] = ["Opus", "Sonnet", "Haiku"];

fn render(ctx: &Ctx<'_>) -> String {
    text(
        ctx.input.model.display_name.as_deref(),
        ctx.input.effort.level.as_deref(),
    )
}

fn text(display_name: Option<&str>, effort: Option<&str>) -> String {
    let Some(name) = display_name.filter(|name| !name.is_empty()) else {
        return style::paint(style::MODEL, "◆ -");
    };
    let label = format!("◆ {}{}", short_name(name), effort_tag(effort));
    style::paint(style::MODEL, &label)
}

/// `Claude Opus 4.6 (1M context)` → `Opus 4.6`. Names outside the three families are kept whole.
fn short_name(name: &str) -> String {
    let Some(family) = FAMILIES.into_iter().find(|family| name.contains(family)) else {
        return name.to_owned();
    };
    name.match_indices(family)
        .find_map(|(start, _)| {
            let version = name.get(start + family.len()..)?.strip_prefix(' ')?;
            let end = version
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(version.len());
            let version = version.get(..end).filter(|version| !version.is_empty())?;
            Some(format!("{family} {version}"))
        })
        .unwrap_or_else(|| family.to_owned())
}

/// Empty for an absent or unknown level: models without effort support send none.
fn effort_tag(level: Option<&str>) -> &'static str {
    match level {
        Some("max") => "(MAX)",
        Some("xhigh") => "(XH)",
        Some("high") => "(H)",
        Some("medium") => "(M)",
        Some("low") => "(L)",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::testing::{Sandbox, input};

    fn plain(display_name: Option<&str>, effort: Option<&str>) -> String {
        style::strip(&text(display_name, effort))
    }

    #[test]
    fn known_families_shorten_to_family_and_version() {
        let cases = [
            ("Claude Opus 4.6 (1M context)", "◆ Opus 4.6"),
            ("Opus 4.6", "◆ Opus 4.6"),
            ("Claude Sonnet 5.6", "◆ Sonnet 5.6"),
            ("Haiku 4.5", "◆ Haiku 4.5"),
            ("Opus", "◆ Opus"),
            ("Opus (preview)", "◆ Opus"),
            ("Opus plan, Opus 5", "◆ Opus 5"),
        ];
        for (name, expected) in cases {
            assert_eq!(plain(Some(name), None), expected, "{name}");
        }
    }

    #[test]
    fn other_models_keep_the_whole_display_name() {
        assert_eq!(plain(Some("Fable 5.2"), None), "◆ Fable 5.2");
        assert_eq!(plain(Some("glm-4.6"), Some("high")), "◆ glm-4.6(H)");
    }

    #[test]
    fn effort_levels_map_to_tags() {
        let cases = [
            ("max", "◆ Opus 4.6(MAX)"),
            ("xhigh", "◆ Opus 4.6(XH)"),
            ("high", "◆ Opus 4.6(H)"),
            ("medium", "◆ Opus 4.6(M)"),
            ("low", "◆ Opus 4.6(L)"),
            ("turbo", "◆ Opus 4.6"),
        ];
        for (level, expected) in cases {
            assert_eq!(plain(Some("Opus 4.6"), Some(level)), expected, "{level}");
        }
    }

    #[test]
    fn missing_display_name_shows_a_dash() {
        assert_eq!(plain(None, Some("high")), "◆ -");
        assert_eq!(plain(Some(""), None), "◆ -");
    }

    #[test]
    fn reads_name_and_effort_from_stdin() {
        let sandbox = Sandbox::new("model", &[]);
        let input =
            input(r#"{"model":{"display_name":"Claude Opus 4.6"},"effort":{"level":"xhigh"}}"#);
        let config = Config::default();
        let rendered = render(&Ctx::new(&input, &config, &sandbox.env));
        assert_eq!(rendered, style::paint(style::MODEL, "◆ Opus 4.6(XH)"));
    }
}
