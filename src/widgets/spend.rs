//! `spend` widget: session cost, cost of the current turn, and today's total across sessions.
//!
//! All three figures come from one locked read-modify-write of `daily.json`. The turn and today figures both need the
//! session cost recorded by the previous render, and the same update overwrites it, so splitting them into separate
//! widgets would make the result depend on the order they run in.
//!
//! Costs are differences of Claude Code's own `total_cost_usd`; no price table is involved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Number;

use super::{Ctx, Spec};
use crate::settings::settings;
use crate::{format, state, style};

pub const SPEC: Spec = Spec {
    id: "spend",
    label: "Spend",
    description: "Session cost (subagents included), cost of the current turn, and today's total across sessions.",
    sample: "Σ$10.00 Δ$0.21 · 💰 $37.40",
    options: SpendConfig::OPTIONS,
    render: |ctx| Some(render(ctx)),
};

settings! {
    /// The `[spend]` table of the config file.
    pub struct SpendConfig {
        keep_days: u32 = 7, "Days to keep session baselines", "Per-session cost baselines older than this are dropped.";
    }
}

const SECONDS_PER_DAY: i64 = 86_400;
/// Smallest turn cost that does not print as `$0.00`.
const SHOWN_FROM_USD: f64 = 0.005;

/// `daily.json`. `sessions` and `touched` keep the layout of the bash status line this file was inherited from.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
struct Daily {
    date: String,
    /// Spend on `date` across all sessions.
    total: Number,
    /// Last recorded cost per session. Kept as [`Number`] so entries this render does not touch are written back
    /// with the digits they were read with.
    sessions: BTreeMap<String, Number>,
    /// Epoch seconds a session's cost last grew; entries idle for `keep_days` are dropped.
    touched: BTreeMap<String, i64>,
    /// Where each session's current turn started.
    prompts: BTreeMap<String, Turn>,
}

impl Default for Daily {
    fn default() -> Self {
        Self {
            date: String::new(),
            total: Number::from(0),
            sessions: BTreeMap::new(),
            touched: BTreeMap::new(),
            prompts: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Turn {
    /// The `prompt_id` this turn belongs to.
    id: String,
    /// Session cost when the turn began.
    base: f64,
}

/// One render's view of the session.
struct Tick<'a> {
    session: &'a str,
    /// Absent on Claude Code versions that do not send `prompt_id`.
    prompt: Option<&'a str>,
    cost: f64,
    date: String,
    now: i64,
    keep_days: u32,
}

#[derive(Debug, Default)]
struct Shown {
    turn: Option<f64>,
    today: f64,
}

fn round4(usd: f64) -> f64 {
    (usd * 10_000.0).round() / 10_000.0
}

fn number(usd: f64) -> Number {
    Number::from_f64(usd).unwrap_or_else(|| Number::from(0))
}

/// Drops sessions whose cost has not grown for `keep_days`, so the maps do not grow without bound. A session with no
/// `touched` entry (written by an older version) is stamped `now` first instead of being dropped on sight.
pub fn drop_stale<V>(
    sessions: &mut BTreeMap<String, V>,
    touched: &mut BTreeMap<String, i64>,
    now: i64,
    keep_days: u32,
) {
    let cutoff = now - i64::from(keep_days) * SECONDS_PER_DAY;
    for session in sessions.keys() {
        touched.entry(session.clone()).or_insert(now);
    }
    touched.retain(|_, at| *at >= cutoff);
    sessions.retain(|session, _| touched.contains_key(session));
}

/// Cost of the current turn, recording where the turn started when `prompt` is new.
fn turn_cost(daily: &mut Daily, tick: &Tick<'_>, prompt: &str, recorded: Option<f64>) -> f64 {
    let base = match daily.prompts.get(tick.session) {
        Some(turn) if turn.id == prompt => turn.base,
        // A new prompt, or the first render that carries one, starts where the last render left the session cost.
        // A session never seen before may be mid-turn: where the turn started is unknown, so it counts from here.
        _ => recorded.unwrap_or(tick.cost),
    };
    daily.prompts.insert(
        tick.session.to_owned(),
        Turn {
            id: prompt.to_owned(),
            base,
        },
    );
    round4(tick.cost - base)
}

fn advance(daily: &mut Daily, tick: &Tick<'_>) -> Shown {
    if daily.date != tick.date {
        // A new day resets the total only. Dropping the session costs as well would make a session resumed the next
        // day look new, and its whole history would be booked as today's spend.
        tick.date.clone_into(&mut daily.date);
        daily.total = Number::from(0);
    }
    drop_stale(
        &mut daily.sessions,
        &mut daily.touched,
        tick.now,
        tick.keep_days,
    );
    daily
        .prompts
        .retain(|session, _| daily.sessions.contains_key(session));

    let recorded = daily.sessions.get(tick.session).and_then(Number::as_f64);
    let turn = tick
        .prompt
        .map(|prompt| turn_cost(daily, tick, prompt, recorded));
    // A session seen for the first time adds nothing: how much of its cost was spent today is unknown, and booking
    // all of it is far worse than missing the part spent before this render.
    let grown = (tick.cost - recorded.unwrap_or(tick.cost)).max(0.0);
    let mut today = daily.total.as_f64().unwrap_or(0.0);
    if grown > 0.0 {
        // Nine decimals only strip float noise. Rounding each step to a display precision would add up, over the
        // thousands of renders in a day, into visible cents.
        today = ((today + grown) * 1e9).round() / 1e9;
        daily.total = number(today);
    }
    if grown > 0.0 || recorded.is_none() {
        daily
            .sessions
            .insert(tick.session.to_owned(), number(tick.cost));
        daily.touched.insert(tick.session.to_owned(), tick.now);
    }
    Shown { turn, today }
}

fn text(session_cost: f64, shown: &Shown) -> String {
    let mut parts = vec![style::paint(
        style::ACCENT,
        &format!("Σ{}", format::cost(session_cost)),
    )];
    if let Some(turn) = shown.turn.filter(|turn| *turn >= SHOWN_FROM_USD) {
        parts.push(style::paint(
            style::INFO,
            &format!("Δ{}", format::cost(turn)),
        ));
    }
    if shown.today > 0.0 {
        parts.push(style::paint(style::DIM, "·"));
        parts.push(style::paint(
            style::SECONDARY,
            &format!("💰 {}", format::cost(shown.today)),
        ));
    }
    parts.join(" ")
}

fn render(ctx: &Ctx<'_>) -> String {
    let cost = ctx.input.cost.total_cost_usd.unwrap_or(0.0);
    let tick = Tick {
        session: ctx.input.session_id.as_deref().unwrap_or("default"),
        prompt: ctx.input.prompt_id.as_deref(),
        cost,
        date: ctx.env.now.date_naive().to_string(),
        now: ctx.env.now.timestamp(),
        keep_days: ctx.config.spend.keep_days,
    };
    let file = ctx.env.cache_dir.join("daily.json");
    // Without a writable state file the session cost is still worth showing.
    let shown = state::update(&file, |daily: &mut Daily| advance(daily, &tick)).unwrap_or_default();
    text(cost, &shown)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::Value;

    use super::*;
    use crate::config::Config;
    use crate::testing::{self, Sandbox};

    fn show(sandbox: &Sandbox, session: &str, prompt: Option<&str>, cost: f64) -> String {
        let json = serde_json::json!({
            "session_id": session,
            "prompt_id": prompt,
            "cost": { "total_cost_usd": cost },
        });
        show_json(sandbox, &json.to_string())
    }

    fn show_json(sandbox: &Sandbox, json: &str) -> String {
        let input = testing::input(json);
        let config = Config::default();
        style::strip(&render(&Ctx::new(&input, &config, &sandbox.env)))
    }

    fn state_file(sandbox: &Sandbox) -> std::path::PathBuf {
        sandbox.env.cache_dir.join("daily.json")
    }

    fn daily(sandbox: &Sandbox) -> Value {
        state::read(&state_file(sandbox))
    }

    fn edit(sandbox: &Sandbox, change: impl FnOnce(&mut Value)) {
        let mut value = daily(sandbox);
        change(&mut value);
        fs::write(state_file(sandbox), value.to_string()).unwrap();
    }

    fn total(sandbox: &Sandbox) -> f64 {
        daily(sandbox)["total"].as_f64().unwrap()
    }

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-9
    }

    #[test]
    fn first_sight_records_the_cost_without_adding_to_today() {
        let sandbox = Sandbox::new("spend-first", &[]);
        assert_eq!(show(&sandbox, "sA", None, 10.0), "Σ$10.00");
        assert!(close(total(&sandbox), 0.0));
        assert!(close(
            daily(&sandbox)["sessions"]["sA"].as_f64().unwrap(),
            10.0
        ));
    }

    #[test]
    fn growth_is_added_to_today_once() {
        let sandbox = Sandbox::new("spend-growth", &[]);
        show(&sandbox, "sA", None, 10.0);
        assert_eq!(show(&sandbox, "sA", None, 10.21), "Σ$10.21 · 💰 $0.21");
        assert!(close(total(&sandbox), 0.21));
        assert_eq!(show(&sandbox, "sA", None, 10.21), "Σ$10.21 · 💰 $0.21");
        assert!(close(total(&sandbox), 0.21));
    }

    #[test]
    fn turn_cost_counts_from_the_prompt_and_survives_idle_renders() {
        let sandbox = Sandbox::new("spend-turn", &[]);
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 10.0),
            "Σ$10.00",
            "joined mid-turn"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 10.21),
            "Σ$10.21 Δ$0.21 · 💰 $0.21"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 10.21),
            "Σ$10.21 Δ$0.21 · 💰 $0.21",
            "the turn's cost stays while nothing is spent"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("p2"), 10.21),
            "Σ$10.21 · 💰 $0.21"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("p2"), 10.31),
            "Σ$10.31 Δ$0.10 · 💰 $0.31"
        );
    }

    #[test]
    fn new_prompt_starts_at_the_previously_recorded_cost() {
        let sandbox = Sandbox::new("spend-base", &[]);
        show(&sandbox, "sA", Some("p1"), 5.0);
        show(&sandbox, "sA", Some("p1"), 5.5);
        // The first render of p2 arrives after p2 has already cost 0.20.
        assert_eq!(
            show(&sandbox, "sA", Some("p2"), 5.7),
            "Σ$5.70 Δ$0.20 · 💰 $0.70"
        );
        assert!(close(
            daily(&sandbox)["prompts"]["sA"]["base"].as_f64().unwrap(),
            5.5
        ));
    }

    #[test]
    fn turn_cost_under_half_a_cent_and_missing_prompt_id_are_hidden() {
        let sandbox = Sandbox::new("spend-hidden", &[]);
        show(&sandbox, "sA", Some("p1"), 1.0);
        assert_eq!(show(&sandbox, "sA", Some("p1"), 1.004), "Σ$1.00 · 💰 $0.00");
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 1.005),
            "Σ$1.00 Δ$0.01 · 💰 $0.01"
        );
        assert_eq!(show(&sandbox, "sA", None, 2.0), "Σ$2.00 · 💰 $1.00");
    }

    #[test]
    fn resumed_session_does_not_book_its_history_as_today() {
        let sandbox = Sandbox::new("spend-resume", &[]);
        show(&sandbox, "sA", None, 10.0);
        show(&sandbox, "sA", None, 10.21);
        show(&sandbox, "sBig", None, 178.38);
        assert!(close(total(&sandbox), 0.21));
        show(&sandbox, "sBig", None, 178.59);
        assert!(close(total(&sandbox), 0.42));
    }

    #[test]
    fn new_day_resets_the_total_and_keeps_session_costs() {
        let sandbox = Sandbox::new("spend-day", &[]);
        show(&sandbox, "sBig", None, 178.38);
        show(&sandbox, "sBig", None, 178.59);
        edit(&sandbox, |daily| daily["date"] = "2020-01-01".into());
        show(&sandbox, "sBig", None, 178.59);
        assert!(close(total(&sandbox), 0.0));
        assert!(close(
            daily(&sandbox)["sessions"]["sBig"].as_f64().unwrap(),
            178.59
        ));
        assert_eq!(
            daily(&sandbox)["date"],
            sandbox.env.now.date_naive().to_string()
        );
        show(&sandbox, "sBig", None, 179.59);
        assert!(close(total(&sandbox), 1.0));
    }

    #[test]
    fn stale_sessions_are_dropped_and_untouched_entries_keep_their_digits() {
        let sandbox = Sandbox::new("spend-prune", &[]);
        show(&sandbox, "sBig", Some("p1"), 179.59);
        let old = sandbox.env.now.timestamp() - 8 * SECONDS_PER_DAY;
        edit(&sandbox, |daily| {
            daily["sessions"]["stale"] = 5.into();
            daily["touched"]["stale"] = old.into();
            daily["prompts"]["stale"] = serde_json::json!({ "id": "p0", "base": 4.0 });
            daily["sessions"]["legacy"] = 3.into();
        });
        show(&sandbox, "sBig", Some("p1"), 179.59);
        let daily = daily(&sandbox);
        assert!(daily["sessions"].get("stale").is_none());
        assert!(daily["touched"].get("stale").is_none());
        assert!(daily["prompts"].get("stale").is_none());
        assert_eq!(daily["sessions"]["legacy"].to_string(), "3");
        assert_eq!(daily["touched"]["legacy"], sandbox.env.now.timestamp());
        assert!(daily["prompts"].get("sBig").is_some());
    }

    #[test]
    fn file_written_by_the_bash_status_line_is_continued() {
        let sandbox = Sandbox::new("spend-legacy", &[]);
        let today = sandbox.env.now.date_naive();
        let touched = sandbox.env.now.timestamp() - 60;
        fs::create_dir_all(&sandbox.env.cache_dir).unwrap();
        fs::write(
            state_file(&sandbox),
            format!(
                r#"{{"date":"{today}","total":1.5,"sessions":{{"sA":10.00}},"touched":{{"sA":{touched}}}}}"#
            ),
        )
        .unwrap();
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 10.5),
            "Σ$10.50 Δ$0.50 · 💰 $2.00"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 10.75),
            "Σ$10.75 Δ$0.75 · 💰 $2.25"
        );
    }

    #[test]
    fn first_prompt_counts_from_the_render_before_it() {
        let sandbox = Sandbox::new("spend-first-prompt", &[]);
        show(&sandbox, "sA", None, 5.0);
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 5.2),
            "Σ$5.20 Δ$0.20 · 💰 $0.20"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("p1"), 5.3),
            "Σ$5.30 Δ$0.30 · 💰 $0.30"
        );
    }

    #[test]
    fn many_small_increments_do_not_drift() {
        let sandbox = Sandbox::new("spend-drift", &[]);
        for step in 0..=200_u32 {
            show(&sandbox, "sA", None, 1.0 + f64::from(step) * 0.010_04);
        }
        assert!(
            (total(&sandbox) - 2.008).abs() < 1e-6,
            "{}",
            total(&sandbox)
        );
    }

    #[test]
    fn missing_fields_fall_back_to_zero_cost() {
        let sandbox = Sandbox::new("spend-missing", &[]);
        for payload in ["{}", r#"{"session_id":"x"}"#, r#"{"cost":{}}"#] {
            assert_eq!(show_json(&sandbox, payload), "Σ$0.00", "{payload}");
        }
        assert!(daily(&sandbox)["sessions"].get("default").is_some());
    }

    #[test]
    fn unwritable_cache_dir_still_shows_the_session_cost() {
        let sandbox = Sandbox::new("spend-unwritable", &[]);
        fs::write(
            &sandbox.env.cache_dir,
            "a file where the directory should be",
        )
        .unwrap();
        assert_eq!(show(&sandbox, "sA", Some("p1"), 3.0), "Σ$3.00");
    }

    #[test]
    fn two_sessions_taking_turns_share_one_total() {
        let sandbox = Sandbox::new("spend-two", &[]);
        show(&sandbox, "sA", Some("a1"), 1.0);
        show(&sandbox, "sB", Some("b1"), 20.0);
        assert_eq!(
            show(&sandbox, "sA", Some("a1"), 1.3),
            "Σ$1.30 Δ$0.30 · 💰 $0.30"
        );
        assert_eq!(
            show(&sandbox, "sB", Some("b1"), 20.5),
            "Σ$20.50 Δ$0.50 · 💰 $0.80"
        );
        assert_eq!(
            show(&sandbox, "sA", Some("a2"), 1.4),
            "Σ$1.40 Δ$0.10 · 💰 $0.90"
        );
        assert_eq!(
            show(&sandbox, "sB", Some("b1"), 20.5),
            "Σ$20.50 Δ$0.50 · 💰 $0.90"
        );
    }

    fn spend_20_cents_in_steps(sandbox: &Sandbox, session: &str) {
        for cents in 100..=120_u32 {
            show(sandbox, session, Some("p"), f64::from(cents) / 100.0);
        }
    }

    #[test]
    fn concurrent_renders_do_not_lose_growth() {
        let sandbox = Sandbox::new("spend-race", &[]);
        let sandbox = &sandbox;
        std::thread::scope(|scope| {
            for session in 0..8 {
                scope.spawn(move || spend_20_cents_in_steps(sandbox, &format!("s{session}")));
            }
        });
        assert!(close(total(sandbox), 8.0 * 0.20), "{}", total(sandbox));
        assert_eq!(daily(sandbox)["sessions"].as_object().unwrap().len(), 8);
    }
}
