//! Turns the layout in the config into output lines.
//!
//! Each layout entry resolves to a job (built-in, integration or custom widget). Jobs of one render run on their own
//! threads, because the slow ones wait on other processes (git, custom commands) and should wait at the same time.

use std::thread;

use crate::config::{Config, CustomWidget};
use crate::env::Env;
use crate::input::Input;
use crate::integrations::{self, Integration};
use crate::style;
use crate::widgets::{self, Ctx, Spec};

/// How widgets that have nothing to show are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The real status line: empty widgets take no space, custom commands run.
    Live,
    /// The configurator preview: empty widgets show their sample dimmed so the layout stays visible, and custom
    /// commands are not run (the config being previewed has not been saved or reviewed yet).
    Preview,
}

enum Job<'a> {
    Builtin(&'a Spec),
    Integration(&'a Integration),
    Custom(&'a CustomWidget),
}

impl Job<'_> {
    fn run(&self, ctx: &Ctx<'_>, mode: Mode) -> Option<String> {
        let (live, sample) = match self {
            Job::Builtin(spec) => ((spec.render)(ctx), spec.sample),
            Job::Integration(integration) => {
                let detected = (integration.detect)(ctx);
                let text = if detected {
                    (integration.spec.render)(ctx)
                } else {
                    None
                };
                (text, integration.spec.sample)
            }
            Job::Custom(widget) if mode == Mode::Live => (widgets::custom::render(ctx, widget), ""),
            Job::Custom(widget) => (None, widget.text.as_deref().unwrap_or(widget.id.as_str())),
        };
        let text = live.filter(|text| !text.is_empty());
        match mode {
            Mode::Live => text,
            Mode::Preview => {
                text.or_else(|| Some(format!("{}{sample}{}", style::DIM, style::RESET)))
            }
        }
    }
}

fn is_pinned(config: &Config, id: &str) -> bool {
    config.lines.iter().flatten().any(|entry| entry == id)
}

fn jobs_for<'a>(config: &'a Config, id: &str) -> Vec<Job<'a>> {
    if id == integrations::SLOT {
        return integrations::ALL
            .iter()
            .filter(|integration| !is_pinned(config, integration.spec.id))
            .map(Job::Integration)
            .collect();
    }
    let builtin = widgets::BUILTIN
        .iter()
        .find(|spec| spec.id == id)
        .map(Job::Builtin);
    let integration = || {
        integrations::ALL
            .iter()
            .find(|integration| integration.spec.id == id)
            .map(Job::Integration)
    };
    let custom = || {
        config
            .custom
            .iter()
            .find(|widget| widget.id == id)
            .map(Job::Custom)
    };
    builtin
        .or_else(integration)
        .or_else(custom)
        .into_iter()
        .collect()
}

fn render_line(ctx: &Ctx<'_>, ids: &[String], mode: Mode) -> String {
    let jobs: Vec<Job<'_>> = ids.iter().flat_map(|id| jobs_for(ctx.config, id)).collect();
    let parts: Vec<String> = thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .iter()
            .map(|job| scope.spawn(move || job.run(ctx, mode)))
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok().flatten())
            .collect()
    });
    let separator = style::paint(style::DIM, &ctx.config.general.separator);
    parts.join(&separator)
}

/// The status line text: one line per non-empty layout line, joined by `\n`, without a trailing newline.
pub fn render(input: &Input, config: &Config, env: &Env, mode: Mode) -> String {
    let ctx = Ctx::new(input, config, env);
    let lines: Vec<String> = thread::scope(|scope| {
        let handles: Vec<_> = config
            .lines
            .iter()
            .map(|ids| {
                let ctx = &ctx;
                scope.spawn(move || render_line(ctx, ids, mode))
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .filter(|line| !line.is_empty())
            .collect()
    });
    let text = lines.join("\n");
    if env.color { text } else { style::strip(&text) }
}

#[cfg(test)]
mod tests {
    use chrono::Local;

    use super::*;
    use crate::config::CustomWidget;

    fn env(no_color: bool) -> Env {
        let dir = std::env::temp_dir().join(format!("statusrail-render-{}", std::process::id()));
        let mut vars = std::collections::HashMap::from([
            ("HOME".to_owned(), dir.display().to_string()),
            (
                "STATUSRAIL_CACHE_DIR".to_owned(),
                dir.join("cache").display().to_string(),
            ),
        ]);
        if no_color {
            vars.insert("NO_COLOR".to_owned(), "1".to_owned());
        }
        Env::from_vars(vars, Local::now())
    }

    fn text_widget(id: &str, text: &str) -> CustomWidget {
        CustomWidget {
            id: id.to_owned(),
            text: Some(text.to_owned()),
            command: None,
            ttl: 60,
            timeout_ms: 1000,
            when_path: None,
        }
    }

    #[test]
    fn preview_keeps_every_placed_widget_visible() {
        let input = Input::default();
        let mut config = Config::default();
        config.custom.push(text_widget("note", "hello"));
        config
            .lines
            .push(vec!["note".to_owned(), "nope".to_owned()]);
        let text = render(&input, &config, &env(true), Mode::Preview);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert_eq!(lines.first().map(|line| line.matches('│').count()), Some(3));
        assert_eq!(lines.get(2), Some(&"hello"), "unknown ids are skipped");
    }

    #[test]
    fn slot_skips_integrations_that_are_pinned() {
        let mut config = Config::default();
        assert_eq!(
            jobs_for(&config, integrations::SLOT).len(),
            integrations::ALL.len()
        );
        config.lines.push(vec!["ponytail".to_owned()]);
        assert!(jobs_for(&config, integrations::SLOT).is_empty());
        assert_eq!(jobs_for(&config, "ponytail").len(), 1);
    }

    #[test]
    fn no_color_output_has_no_escape_sequences() {
        let text = render(
            &Input::default(),
            &Config::default(),
            &env(true),
            Mode::Preview,
        );
        assert!(!text.contains('\x1b'), "{text:?}");
        let colored = render(
            &Input::default(),
            &Config::default(),
            &env(false),
            Mode::Preview,
        );
        assert!(colored.contains('\x1b'));
    }
}
