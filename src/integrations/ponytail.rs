//! ponytail (code-minimalism plugin): how many existing definitions it reused instead of writing new code, in this
//! session and today.
//!
//! ponytail appends one CSV row per turn to a log per project. The count of reused definitions is the only measured
//! figure in it: there is no "without ponytail" baseline, so no money or token saving is derived.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Integration;
use crate::widgets::{Ctx, Spec, spend};
use crate::{format, state, style};

pub const INTEGRATION: Integration = Integration {
    spec: Spec {
        id: "ponytail",
        label: "ponytail",
        description: "Definitions ponytail reused instead of writing new code, in this session and today. Shown when its log exists.",
        sample: "ᓏ 5 · 9",
        options: &[],
        render: |ctx| Some(render(ctx)),
    },
    detect,
};

/// Rows are keyed `<session id prefix>-<turn>`; the prefix is this long.
const SESSION_PREFIX_CHARS: usize = 8;
const MIN_COLUMNS: usize = 16;
/// `reused` is the 6th column from the end. Counted from the end because the task name, earlier in the row, may
/// contain commas; the columns after `reused` never do.
const REUSED_FROM_END: usize = 6;

#[derive(Debug, Default, PartialEq, Eq)]
struct Reused {
    session: u64,
    today: u64,
}

/// `ponytail.json`: the session count shown by the previous render, in the layout of the spend widget's state.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    sessions: BTreeMap<String, u64>,
    touched: BTreeMap<String, i64>,
}

fn log_dir(ctx: &Ctx<'_>) -> PathBuf {
    ctx.env
        .var("PONYTAIL_BAND_DIR")
        .map_or_else(|| ctx.env.home.join(".config/ponytail/band"), PathBuf::from)
}

fn logs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "csv"))
}

fn detect(ctx: &Ctx<'_>) -> bool {
    logs(&log_dir(ctx)).next().is_some()
}

fn is_row_key(key: &str) -> bool {
    key.split_once('-').is_some_and(|(session, turn)| {
        !session.is_empty()
            && session
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && !turn.is_empty()
            && turn.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Adds one complete CSV record. Headers and malformed records add nothing.
fn add_record(record: &str, session: &str, today: &str, reused: &mut Reused) {
    let fields: Vec<&str> = record.split(',').collect();
    let (Some(key), Some(started)) = (fields.first(), fields.get(1)) else {
        return;
    };
    if fields.len() < MIN_COLUMNS || !is_row_key(key) {
        return;
    }
    let count: u64 = fields
        .get(fields.len() - REUSED_FROM_END)
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0);
    if key.get(..SESSION_PREFIX_CHARS).unwrap_or(key) == session {
        reused.session += count;
    }
    if started.starts_with(today) {
        reused.today += count;
    }
}

/// Adds every row of one log. `session` is the first [`SESSION_PREFIX_CHARS`] of the session id, so the count carries
/// across `/clear`; `today` is `YYYY-MM-DD`.
fn add_log(csv: &str, session: &str, today: &str, reused: &mut Reused) {
    let mut record = String::new();
    for line in csv.lines() {
        if !record.is_empty() {
            record.push('\n');
        }
        record.push_str(line);
        // A quoted field (the task name) may contain line breaks: an odd number of quotes means the record goes on.
        if record.matches('"').count() % 2 == 1 {
            continue;
        }
        add_record(&record, session, today, reused);
        record.clear();
    }
}

/// How much the session count grew since the previous render. A session seen for the first time only records its
/// count.
fn growth(seen: &mut Seen, session: &str, count: u64, now: i64, keep_days: u32) -> u64 {
    spend::drop_stale(&mut seen.sessions, &mut seen.touched, now, keep_days);
    seen.touched.insert(session.to_owned(), now);
    seen.sessions
        .insert(session.to_owned(), count)
        .map_or(0, |before| count.saturating_sub(before))
}

fn text(reused: &Reused, growth: u64) -> String {
    let mut parts = vec![
        style::paint(style::BRANCH, "ᓏ"),
        format::tokens(reused.session),
    ];
    if growth > 0 {
        parts.push(style::paint(
            style::INFO,
            &format!("Δ{}", format::tokens(growth)),
        ));
    }
    parts.push(style::paint(style::DIM, "·"));
    parts.push(format::tokens(reused.today));
    parts.join(" ")
}

fn render(ctx: &Ctx<'_>) -> String {
    let session: String = ctx
        .input
        .session_id
        .as_deref()
        .unwrap_or_default()
        .chars()
        .take(SESSION_PREFIX_CHARS)
        .collect();
    let today = ctx.env.now.date_naive().to_string();
    let mut reused = Reused::default();
    for log in logs(&log_dir(ctx)) {
        if let Ok(bytes) = fs::read(&log) {
            add_log(
                &String::from_utf8_lossy(&bytes),
                &session,
                &today,
                &mut reused,
            );
        }
    }
    let file = ctx.env.cache_dir.join("ponytail.json");
    let now = ctx.env.now.timestamp();
    let keep_days = ctx.config.spend.keep_days;
    let growth = state::update(&file, |seen: &mut Seen| {
        growth(seen, &session, reused.session, now, keep_days)
    })
    .unwrap_or(0);
    text(&reused, growth)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::config::Config;
    use crate::testing::{self, Sandbox};

    const HEADER: &str = "key,started,project,name,cost_usd,turns,agent_minutes,tokens_total,tokens_output,reuse_pct,reused,new,callers_open,tests,level,model";

    /// A sandbox and the default log directory under its home.
    fn sandbox(name: &str) -> (Sandbox, PathBuf) {
        let sandbox = Sandbox::new(name, &[]);
        let dir = sandbox.env.home.join(".config/ponytail/band");
        (sandbox, dir)
    }

    fn write_log(dir: &Path, name: &str, rows: &[String]) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), format!("{HEADER}\n{}\n", rows.join("\n"))).unwrap();
    }

    /// What the renderer shows: nothing unless detected.
    fn show(sandbox: &Sandbox, session: &str) -> Option<String> {
        let input = testing::input(&format!(r#"{{"session_id":"{session}"}}"#));
        let config = Config::default();
        let ctx = Ctx::new(&input, &config, &sandbox.env);
        detect(&ctx).then(|| style::strip(&render(&ctx)))
    }

    fn two_projects(sandbox: &Sandbox, dir: &Path) {
        let today = sandbox.env.now.date_naive();
        write_log(
            dir,
            "p1.csv",
            &[
                format!(
                    "abcdef12-1,{today} 09:00,p1,\"a, b\",1.00,1,1.0,1,1,,3,1,0,not run,full,m"
                ),
                format!(
                    "abcdef12-2,{today} 10:00,p1,\"line1\nline2\",1.00,1,1.0,1,1,,2,0,0,2 passed,full,m"
                ),
                "99999999-3,2020-01-01 10:00,p1,old,1.00,1,1.0,1,1,,9,9,0,not run,full,m"
                    .to_owned(),
            ],
        );
        write_log(
            dir,
            "p2.csv",
            &[format!(
                "11111111-4,{today} 11:00,p2,x,1.00,1,1.0,1,1,,4,2,0,not run,full,m"
            )],
        );
    }

    #[test]
    fn hidden_until_a_log_exists() {
        let (sandbox, dir) = sandbox("absent");
        assert_eq!(show(&sandbox, "abcdef12-0000"), None);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("notes.txt"), "not a log").unwrap();
        assert_eq!(show(&sandbox, "abcdef12-0000"), None);
        fs::write(dir.join("p1.csv"), format!("{HEADER}\n")).unwrap();
        assert_eq!(show(&sandbox, "abcdef12-0000").as_deref(), Some("ᓏ 0 · 0"));
    }

    #[test]
    fn env_var_moves_the_log_dir() {
        let dir = std::env::temp_dir().join(format!("statusrail-band-{}", std::process::id()));
        let sandbox = Sandbox::new(
            "ponytail-var",
            &[("PONYTAIL_BAND_DIR", dir.to_str().unwrap())],
        );
        write_log(
            &sandbox.env.home.join(".config/ponytail/band"),
            "p1.csv",
            &[],
        );
        assert_eq!(show(&sandbox, "abcdef12-0000"), None);
        write_log(&dir, "p1.csv", &[]);
        assert_eq!(show(&sandbox, "abcdef12-0000").as_deref(), Some("ᓏ 0 · 0"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn session_sums_by_id_prefix_and_today_sums_across_projects() {
        let (sandbox, dir) = sandbox("sums");
        two_projects(&sandbox, &dir);
        assert_eq!(
            show(&sandbox, "abcdef12-0000").as_deref(),
            Some("ᓏ 5 · 9"),
            "first sight only records the count"
        );
        assert_eq!(show(&sandbox, "77777777-0000").as_deref(), Some("ᓏ 0 · 9"));
    }

    #[test]
    fn growth_since_the_previous_render_is_shown_once() {
        let (sandbox, dir) = sandbox("growth");
        write_log(&dir, "p1.csv", &[]);
        assert_eq!(show(&sandbox, "abcdef12-0000").as_deref(), Some("ᓏ 0 · 0"));
        two_projects(&sandbox, &dir);
        assert_eq!(
            show(&sandbox, "abcdef12-0000").as_deref(),
            Some("ᓏ 5 Δ5 · 9")
        );
        let today = sandbox.env.now.date_naive();
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(dir.join("p1.csv"))
            .unwrap();
        writeln!(
            log,
            "abcdef12-5,{today} 12:00,p1,y,1.00,1,1.0,1,1,,2,0,0,not run,full,m"
        )
        .unwrap();
        assert_eq!(
            show(&sandbox, "abcdef12-0000").as_deref(),
            Some("ᓏ 7 Δ2 · 11")
        );
        assert_eq!(show(&sandbox, "abcdef12-0000").as_deref(), Some("ᓏ 7 · 11"));
    }

    #[test]
    fn malformed_rows_and_unreadable_logs_are_skipped() {
        let mut reused = Reused::default();
        let csv = "\
short,row\n\
NOT-A-KEY,2026-01-02 09:00,p,n,1,1,1,1,1,,7,0,0,t,l,m\n\
abcdef12-1,2026-01-02 09:00,p,n,1,1,1,1,1,,many,0,0,t,l,m\n\
abcdef12-2,2026-01-02 09:00,p,\"never closed,1,1,1,1,1,,5,0,0,t,l,m\n\
abcdef12-3,2026-01-02 09:00,p,n,1,1,1,1,1,,6,0,0,t,l,m\n";
        add_log(csv, "abcdef12", "2026-01-02", &mut reused);
        assert_eq!(
            reused,
            Reused::default(),
            "the unclosed quote swallows the rest"
        );
        add_log(
            &csv.replace("\"never", "never"),
            "abcdef12",
            "2026-01-02",
            &mut reused,
        );
        assert_eq!(
            reused,
            Reused {
                session: 11,
                today: 11
            }
        );

        let (sandbox, dir) = sandbox("unreadable");
        fs::create_dir_all(dir.join("folder.csv")).unwrap();
        fs::write(dir.join("binary.csv"), [0xff, 0xfe, b'\n', 0x00]).unwrap();
        assert_eq!(show(&sandbox, "abcdef12-0000").as_deref(), Some("ᓏ 0 · 0"));
    }

    #[test]
    fn stale_sessions_are_dropped_from_the_state() {
        let mut seen = Seen::default();
        assert_eq!(growth(&mut seen, "old", 4, 1_000, 7), 0);
        assert_eq!(growth(&mut seen, "old", 6, 2_000, 7), 2);
        assert_eq!(growth(&mut seen, "old", 5, 3_000, 7), 0, "never negative");
        let later = 3_000 + 8 * 86_400;
        assert_eq!(growth(&mut seen, "new", 1, later, 7), 0);
        assert_eq!(seen.sessions.keys().collect::<Vec<_>>(), ["new"]);
        assert_eq!(seen.touched.keys().collect::<Vec<_>>(), ["new"]);
    }
}
