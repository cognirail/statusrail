//! Token usage and task counts read from the session's transcript files.
//!
//! Transcripts are append-only JSONL files that grow to hundreds of megabytes, so [`scan`] is incremental: a state
//! file keeps how far each file has been read plus the running totals, and a render reads only what was appended
//! since the previous one.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chrono::DateTime;
use serde::{Deserialize, Serialize};

use crate::state;

/// Most bytes one render reads, so a large session is caught up over several renders instead of one slow one.
/// 24 MB take 20 to 50 ms on an M-series laptop once the file is in the page cache.
const BYTE_BUDGET: u64 = 24 * 1024 * 1024;

/// The burn rate is averaged over this long. A message's usage is written when the message ends, so a shorter window
/// would jump between nothing and one large message.
const RATE_MINUTES: u32 = 5;

/// Tokens of the four kinds the API bills.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write + self.cache_read
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tasks {
    /// Tasks created and not deleted.
    pub total: u64,
    pub completed: u64,
}

/// Tokens per minute over the last [`RATE_MINUTES`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PerMinute {
    pub main: u64,
    pub sub: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Scan {
    /// Usage of the main agent.
    pub main: Usage,
    /// Usage of all subagents (including workflow agents), each API message counted once.
    pub sub: Usage,
    pub per_minute: PerMinute,
    pub tasks: Tasks,
    /// False while a large transcript is still being read in slices across renders; totals are then a lower bound.
    pub caught_up: bool,
}

/// Reads what was appended to the session's transcripts since the last render and returns the running totals.
///
/// `transcript` is the main `<session>.jsonl`; subagent files live under the sibling `<session>/subagents/` directory.
/// `state_file` keeps byte offsets and totals between renders. `now` is in epoch seconds.
pub fn scan(transcript: &Path, state_file: &Path, now: i64) -> Scan {
    scan_within(transcript, state_file, now, BYTE_BUDGET)
}

fn scan_within(transcript: &Path, state_file: &Path, now: i64, budget: u64) -> Scan {
    // Most renders find nothing appended. They are answered from a plain read: taking the lock and rewriting the
    // state file costs about 15 ms on macOS, against 0.5 ms for the read and the directory listing.
    let state: State = state::read(state_file);
    match sources(transcript) {
        None => return state.totals(false, now),
        Some(sources)
            if sources
                .iter()
                .all(|source| source.len == state.offset(source)) =>
        {
            return state.totals(true, now);
        }
        Some(_) => {}
    }
    let mut computed = None;
    let saved = state::update(state_file, |state: &mut State| {
        *computed.insert(state.advance(transcript, now, budget))
    });
    // When the state cannot be locked or written back, the status line still shows what this render worked out.
    saved
        .ok()
        .or(computed)
        .unwrap_or_else(|| State::default().advance(transcript, now, budget))
}

struct Source {
    /// The path as text: the key of this file's offset in the state.
    key: String,
    path: PathBuf,
    len: u64,
}

impl Source {
    fn stat(path: PathBuf) -> Option<Self> {
        let len = fs::metadata(&path).ok()?.len();
        Some(Self {
            key: path.to_string_lossy().into_owned(),
            path,
            len,
        })
    }
}

/// The main transcript followed by its subagent files. `None` when the main transcript cannot be read.
///
/// A fork's file starts with a copy of its parent message, which is in the main transcript before the fork's file
/// exists. The subagent files are therefore listed first and the main transcript measured after: every listed fork
/// then has its parent within the measured length, so reading the main transcript first always sees the parent
/// first and the copy is the one dropped as a duplicate.
fn sources(transcript: &Path) -> Option<Vec<Source>> {
    let subagents = subagent_files(transcript);
    let mut sources = vec![Source::stat(transcript.to_path_buf())?];
    sources.extend(subagents.into_iter().filter_map(Source::stat));
    Some(sources)
}

/// `agent-*.jsonl` anywhere under `<session>/subagents/`, sorted by path.
fn subagent_files(transcript: &Path) -> Vec<PathBuf> {
    let mut pending = vec![transcript.with_extension("").join("subagents")];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // `file_type` does not follow symlinks, so a link back to a parent cannot loop.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path);
            } else if name.starts_with("agent-") && name.ends_with(".jsonl") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

fn open_at(path: &Path, offset: u64) -> io::Result<BufReader<File>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(BufReader::with_capacity(1 << 20, file))
}

// Only the fields that are counted; serde skips everything else in the line without building it.

#[derive(Default, Deserialize)]
#[serde(default)]
struct UsageLine {
    #[serde(rename = "type")]
    kind: String,
    /// RFC 3339.
    timestamp: String,
    message: Option<UsageMessage>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UsageMessage {
    id: Option<String>,
    usage: Option<RawUsage>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawUsage {
    #[serde(rename = "input_tokens")]
    input: Option<u64>,
    #[serde(rename = "output_tokens")]
    output: Option<u64>,
    #[serde(rename = "cache_creation_input_tokens")]
    cache_write: Option<u64>,
    #[serde(rename = "cache_read_input_tokens")]
    cache_read: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TaskLine {
    #[serde(rename = "type")]
    kind: String,
    message: Option<TaskMessage>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TaskMessage {
    content: Vec<Block>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    input: Option<TaskInput>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TaskInput {
    #[serde(rename = "taskId")]
    task_id: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Bytes consumed per file, keyed by path. Always on a line boundary.
    offsets: BTreeMap<String, u64>,
    main: Usage,
    sub: Usage,
    tasks_created: u64,
    /// Ids of tasks whose latest status is `completed`.
    tasks_completed: BTreeSet<String>,
    tasks_deleted: BTreeSet<String>,
    /// FNV-1a hashes of the `message.id`s already counted, across all files.
    seen: HashSet<u64>,
    /// The messages of the last [`RATE_MINUTES`].
    recent: Vec<Recent>,
}

/// One counted message, for the burn rate.
#[derive(Debug, Serialize, Deserialize)]
struct Recent {
    /// Epoch seconds.
    at: i64,
    is_main: bool,
    tokens: u64,
}

/// Messages from this moment on are part of the burn rate at `now`.
fn rate_since(now: i64) -> i64 {
    now - i64::from(RATE_MINUTES) * 60
}

impl State {
    fn advance(&mut self, transcript: &Path, now: i64, mut budget: u64) -> Scan {
        // Listed here, under the state lock: against a listing taken before waiting for the lock, the offsets
        // another render saved in the meantime would look like truncated files.
        let Some(sources) = sources(transcript) else {
            return self.totals(false, now);
        };
        // A file shorter than what was consumed was truncated or replaced; its old totals cannot be subtracted.
        if sources
            .iter()
            .any(|source| source.len < self.offset(source))
        {
            *self = Self::default();
        }
        self.recent.retain(|message| message.at >= rate_since(now));
        let mut caught_up = true;
        for (index, source) in sources.iter().enumerate() {
            if source.len <= self.offset(source) {
                continue;
            }
            let is_main = index == 0;
            if budget > 0 && self.read_appended(source, is_main, now, &mut budget) {
                continue;
            }
            caught_up = false;
            if is_main || budget == 0 {
                break;
            }
        }
        self.totals(caught_up, now)
    }

    fn offset(&self, source: &Source) -> u64 {
        self.offsets.get(&source.key).copied().unwrap_or(0)
    }

    fn per_minute(&self, is_main: bool, now: i64) -> u64 {
        let tokens: u64 = self
            .recent
            .iter()
            .filter(|message| message.is_main == is_main && message.at >= rate_since(now))
            .map(|message| message.tokens)
            .sum();
        tokens / u64::from(RATE_MINUTES)
    }

    fn totals(&self, caught_up: bool, now: i64) -> Scan {
        let total = self
            .tasks_created
            .saturating_sub(count(self.tasks_deleted.len()));
        Scan {
            main: self.main,
            sub: self.sub,
            per_minute: PerMinute {
                main: self.per_minute(true, now),
                sub: self.per_minute(false, now),
            },
            tasks: Tasks {
                total,
                completed: count(self.tasks_completed.len()).min(total),
            },
            caught_up,
        }
    }

    /// Counts the complete lines after the consumed offset. True when the end of the file was reached.
    fn read_appended(
        &mut self,
        source: &Source,
        is_main: bool,
        now: i64,
        budget: &mut u64,
    ) -> bool {
        let mut offset = self.offset(source);
        let Ok(mut reader) = open_at(&source.path, offset) else {
            return false;
        };
        let mut line = Vec::new();
        let reached_end = loop {
            if *budget == 0 {
                break reader.fill_buf().is_ok_and(<[u8]>::is_empty);
            }
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break true,
                Ok(read) if line.ends_with(b"\n") => {
                    offset += count(read);
                    *budget = budget.saturating_sub(count(read));
                    self.count_line(&line, is_main, now);
                }
                // The writer is in the middle of the last line; it is read once it ends with a newline.
                Ok(_) => break true,
                Err(_) => break false,
            }
        };
        self.offsets.insert(source.key.clone(), offset);
        reached_end
    }

    fn count_line(&mut self, line: &[u8], is_main: bool, now: i64) {
        // Most bytes are tool output and attachments; a substring search keeps them away from the JSON parser. A
        // quote inside a JSON string is always escaped, so these needles only match real keys and values.
        let Ok(line) = std::str::from_utf8(line) else {
            return;
        };
        if !line.contains(r#""type":"assistant""#) {
            return;
        }
        if line.contains(r#""usage""#) {
            self.count_usage(line, is_main, now);
        }
        // Task tools belong to the main agent's task list.
        if is_main && line.contains(r#""name":"Task"#) {
            self.count_tasks(line);
        }
    }

    fn count_usage(&mut self, line: &str, is_main: bool, now: i64) {
        let Ok(parsed) = serde_json::from_str::<UsageLine>(line) else {
            return;
        };
        let Some(UsageMessage {
            id: Some(id),
            usage: Some(usage),
        }) = parsed.message
        else {
            return;
        };
        // One API message is written as one line per content block, each repeating the usage.
        if parsed.kind != "assistant" || !self.seen.insert(fnv1a(id.as_bytes())) {
            return;
        }
        let usage = Usage {
            input: usage.input.unwrap_or(0),
            output: usage.output.unwrap_or(0),
            cache_write: usage.cache_write.unwrap_or(0),
            cache_read: usage.cache_read.unwrap_or(0),
        };
        let total = if is_main {
            &mut self.main
        } else {
            &mut self.sub
        };
        total.input += usage.input;
        total.output += usage.output;
        total.cache_write += usage.cache_write;
        total.cache_read += usage.cache_read;
        // Only recent messages are kept, so the first scan of a long session does not collect all of them.
        if let Ok(at) = DateTime::parse_from_rfc3339(&parsed.timestamp)
            && at.timestamp() >= rate_since(now)
        {
            self.recent.push(Recent {
                at: at.timestamp(),
                is_main,
                tokens: usage.total(),
            });
        }
    }

    fn count_tasks(&mut self, line: &str) {
        let Ok(parsed) = serde_json::from_str::<TaskLine>(line) else {
            return;
        };
        // The transcript also stores the tool definitions; only an assistant's `tool_use` block is a call.
        if parsed.kind != "assistant" {
            return;
        }
        let blocks = parsed.message.unwrap_or_default().content;
        for block in blocks.into_iter().filter(|block| block.kind == "tool_use") {
            let input = block.input.unwrap_or_default();
            match (block.name.as_str(), input.task_id, input.status) {
                ("TaskCreate", _, _) => self.tasks_created += 1,
                ("TaskUpdate", Some(id), Some(status)) => self.set_task_status(id, &status),
                _ => {}
            }
        }
    }

    fn set_task_status(&mut self, id: String, status: &str) {
        if self.tasks_deleted.contains(&id) {
            return;
        }
        match status {
            "completed" => {
                self.tasks_completed.insert(id);
            }
            "deleted" => {
                self.tasks_completed.remove(&id);
                self.tasks_deleted.insert(id);
            }
            // Back to `pending` or `in_progress`: no longer completed.
            _ => {
                self.tasks_completed.remove(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::testing::Sandbox;

    const ONE: Usage = Usage {
        input: 1,
        output: 2,
        cache_write: 3,
        cache_read: 4,
    };
    const TEN: Usage = Usage {
        input: 10,
        output: 20,
        cache_write: 30,
        cache_read: 40,
    };

    fn assistant(id: &str, usage: Usage) -> String {
        let Usage {
            input,
            output,
            cache_write,
            cache_read,
        } = usage;
        format!(
            r#"{{"type":"assistant","message":{{"id":"{id}","usage":{{"input_tokens":{input},"output_tokens":{output},"cache_creation_input_tokens":{cache_write},"cache_read_input_tokens":{cache_read},"service_tier":"standard"}},"content":[{{"type":"text","text":"hi"}}]}}}}
"#
        )
    }

    fn task_call(name: &str, input: &str) -> String {
        format!(
            r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"t","name":"{name}","input":{input}}}]}}}}
"#
        )
    }

    fn append(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    struct Session {
        sandbox: Sandbox,
        main: PathBuf,
        state: PathBuf,
    }

    impl Session {
        fn new(name: &str) -> Self {
            let sandbox = Sandbox::new(name, &[]);
            let main = sandbox.dir.join("project").join("s1.jsonl");
            let state = sandbox.env.state_file("scan", "s1");
            Self {
                sandbox,
                main,
                state,
            }
        }

        fn sub(&self, relative: &str) -> PathBuf {
            self.sandbox.dir.join("project/s1/subagents").join(relative)
        }

        fn scan(&self) -> Scan {
            self.scan_at(0)
        }

        fn scan_at(&self, now: i64) -> Scan {
            scan(&self.main, &self.state, now)
        }
    }

    #[test]
    fn a_message_written_as_several_lines_counts_once() {
        let session = Session::new("same-id");
        let lines = assistant("m1", ONE).repeat(3) + &assistant("m2", TEN);
        append(&session.main, &lines);
        let scan = session.scan();
        assert_eq!(scan.main.total(), ONE.total() + TEN.total());
        assert_eq!(scan.main.cache_read, 44);
        assert_eq!(scan.sub, Usage::default());
        assert!(scan.caught_up);
    }

    #[test]
    fn burn_rate_averages_the_last_five_minutes_and_falls_to_zero_when_idle() {
        let session = Session::new("rate");
        let at = |time: &str, id: &str, input: u64| {
            let usage = Usage {
                input,
                ..Usage::default()
            };
            let stamp = format!(r#"{{"timestamp":"2026-12-28T{time}.500Z","type""#);
            assistant(id, usage).replacen(r#"{"type""#, &stamp, 1)
        };
        let clock = |time: &str| {
            DateTime::parse_from_rfc3339(&format!("2026-12-28T{time}Z"))
                .unwrap()
                .timestamp()
        };
        let lines = at("09:00:00", "old", 900_000)
            + &at("10:01:00", "m1", 5_000).repeat(2)
            + &at("10:04:00", "m2", 10_000);
        append(&session.main, &lines);
        append(&session.sub("agent-a.jsonl"), &at("10:03:00", "s1", 2_500));
        let rate = |time| session.scan_at(clock(time)).per_minute;
        let per_minute = |main, sub| PerMinute { main, sub };
        assert_eq!(rate("10:05:00"), per_minute(3_000, 500));
        // Nothing is appended from here on: the rate still falls as messages leave the window.
        assert_eq!(rate("10:07:00"), per_minute(2_000, 500));
        assert_eq!(rate("10:20:00"), per_minute(0, 0));
        // An append makes the state drop what left the window, and count what is new.
        append(&session.main, &at("10:20:30", "m3", 50_000));
        assert_eq!(rate("10:21:00"), per_minute(10_000, 0));
        let state: State = state::read(&session.state);
        assert_eq!(state.recent.len(), 1);
    }

    #[test]
    fn fork_copy_of_the_parent_message_stays_with_the_main_agent() {
        let session = Session::new("fork");
        append(&session.main, &assistant("m1", TEN));
        // The copy carries a partial usage; the main file's value is the one that counts.
        let fork = assistant("m1", ONE) + &assistant("s1", ONE).repeat(2);
        append(&session.sub("agent-a.jsonl"), &fork);
        append(&session.sub("agent-b.jsonl"), &assistant("s1", TEN));
        let scan = session.scan();
        assert_eq!(scan.main, TEN);
        assert_eq!(scan.sub, ONE);
    }

    #[test]
    fn only_appended_bytes_are_read() {
        let session = Session::new("incremental");
        append(&session.main, &assistant("m1", ONE));
        assert_eq!(session.scan().main, ONE);
        // Same length, different id: a reader that started from the top again would count it as a new message.
        fs::write(&session.main, assistant("zz", ONE)).unwrap();
        append(&session.main, &assistant("m2", TEN));
        append(&session.sub("agent-a.jsonl"), &assistant("s1", ONE));
        let scan = session.scan();
        assert_eq!(scan.main.total(), ONE.total() + TEN.total());
        assert_eq!(scan.sub, ONE);
        // With nothing appended, the state is neither locked nor rewritten.
        let lock = session.state.with_file_name("scan-s1.json.lock");
        fs::remove_file(&lock).unwrap();
        assert_eq!(session.scan(), scan);
        assert!(!lock.exists());
    }

    #[test]
    fn half_written_last_line_waits_for_its_newline() {
        let session = Session::new("half-line");
        let line = assistant("m2", TEN);
        let (head, tail) = line.split_at(line.len() / 2);
        append(&session.main, &(assistant("m1", ONE) + head));
        let scan = session.scan();
        assert_eq!(scan.main, ONE);
        assert!(scan.caught_up);
        append(&session.main, tail);
        assert_eq!(session.scan().main.total(), ONE.total() + TEN.total());
    }

    #[test]
    fn byte_budget_spreads_a_large_transcript_over_renders() {
        let session = Session::new("budget");
        let line = assistant("m1", ONE);
        append(
            &session.main,
            &(line.clone() + &assistant("m2", ONE) + &assistant("m3", ONE)),
        );
        append(&session.sub("agent-a.jsonl"), &assistant("s1", TEN));
        let budget = count(line.len());
        let step = || scan_within(&session.main, &session.state, 0, budget);
        for lines_read in 1..=3 {
            let scan = step();
            assert_eq!(scan.main.total(), ONE.total() * lines_read);
            // Subagent files wait until the main file is caught up.
            assert_eq!(scan.sub, Usage::default());
            assert!(!scan.caught_up);
        }
        let scan = step();
        assert_eq!(scan.sub, TEN);
        assert!(scan.caught_up);
    }

    #[test]
    fn truncated_file_starts_the_scan_over() {
        let session = Session::new("truncate");
        append(
            &session.main,
            &(assistant("m1", TEN) + &task_call("TaskCreate", "{}")),
        );
        append(&session.sub("agent-a.jsonl"), &assistant("s1", TEN));
        assert_eq!(session.scan().tasks.total, 1);
        fs::write(&session.main, assistant("m9", ONE)).unwrap();
        let scan = session.scan();
        assert_eq!(scan.main, ONE);
        assert_eq!(scan.sub, TEN);
        assert_eq!(scan.tasks, Tasks::default());
    }

    #[test]
    fn workflow_agents_count_and_other_files_do_not() {
        let session = Session::new("workflow");
        append(&session.main, &assistant("m1", ONE));
        append(
            &session.sub("workflows/wf_1/agent-x.jsonl"),
            &assistant("w1", TEN),
        );
        append(&session.sub("agent-a.jsonl"), &assistant("s1", ONE));
        append(&session.sub("agent-a.meta.json"), &assistant("x1", TEN));
        append(
            &session.sub("model-calls/call.jsonl"),
            &assistant("x2", TEN),
        );
        let scan = session.scan();
        assert_eq!(scan.sub.total(), ONE.total() + TEN.total());
    }

    #[test]
    fn tasks_follow_the_latest_status_of_each_id() {
        let session = Session::new("tasks");
        let definitions = r#"{"type":"attachment","attachment":{"type":"prompt_snapshot","tools":[{"name":"TaskCreate"},{"name":"TaskUpdate"}]}}"#;
        append(&session.main, &format!("{definitions}\n"));
        assert_eq!(session.scan().tasks, Tasks::default());
        let completed = |id| {
            task_call(
                "TaskUpdate",
                &format!(r#"{{"taskId":"{id}","status":"completed"}}"#),
            )
        };
        let calls = task_call("TaskCreate", r#"{"subject":"a"}"#).repeat(4)
            + &completed(1).repeat(2)
            + &completed(2)
            + &task_call("TaskUpdate", r#"{"taskId":"2","status":"in_progress"}"#)
            + &task_call("TaskUpdate", r#"{"taskId":"3","status":"deleted"}"#)
            + &completed(3)
            + &task_call("TaskUpdate", r#"{"taskId":"4","subject":"renamed"}"#);
        append(&session.main, &calls);
        // A subagent's task calls are not the session's task list.
        append(&session.sub("agent-a.jsonl"), &completed(4));
        let expected = Tasks {
            total: 3,
            completed: 1,
        };
        assert_eq!(session.scan().tasks, expected);
    }

    #[test]
    fn lines_that_cannot_be_counted_are_skipped() {
        let session = Session::new("bad-lines");
        let without_id = r#"{"type":"assistant","message":{"usage":{"input_tokens":500}}}"#;
        let tool_result = r#"{"type":"user","message":{"id":"u1","usage":{"input_tokens":500}},"toolUseResult":{"usage":{"input_tokens":500}}}"#;
        let lines = format!(
            "{without_id}\n{tool_result}\n{{\"usage\" broken\n\n{}",
            assistant("m1", ONE)
        );
        append(&session.main, &lines);
        let scan = session.scan();
        assert_eq!(scan.main, ONE);
        assert!(scan.caught_up);
    }

    #[test]
    fn missing_transcript_and_unwritable_state_still_return_a_scan() {
        let session = Session::new("failures");
        assert_eq!(session.scan(), Scan::default());
        append(&session.main, &assistant("m1", ONE));
        // The state file's directory is a regular file, so the state can be neither locked nor written.
        let blocker = session.sandbox.dir.join("blocker");
        fs::write(&blocker, "").unwrap();
        let scan = scan(&session.main, &blocker.join("scan.json"), 0);
        assert_eq!(scan.main, ONE);
        assert!(scan.caught_up);
    }
}
