# statusrail

A status line for [Claude Code](https://code.claude.com/docs/en/statusline) that is fast, driven by one config
file, and counts subagents correctly.

![The status line in three states: normal, 78% of the auto-compact window with "compact soon", and 93% with "/compact"](docs/statusline.png)

- **Context against the auto-compact window.** A 1M-token model auto-compacts at 400K by default. The bar, the
  percentage and the alerts follow that window, so the red alert arrives before the compaction, not after.
- **Subagent tokens and cost.** Session cost includes subagents. Token totals are read from the main transcript and
  every subagent transcript, each API message counted once (a transcript repeats a message on several lines, and a
  forked subagent starts with a copy of its parent's message).
- **Live while subagents work.** Claude Code only re-renders on main-session events. statusrail sets
  `refreshInterval`, so cost and tokens keep moving while the main session waits for a subagent.
- **One config file.** Which widgets, in which order, on which line; alert thresholds; refresh interval; your own
  widgets. Edit the TOML, or arrange it by drag and drop with `statusrail configure`.
- **Fast.** A single native binary; a render takes a few milliseconds plus two `git` calls.

## Install

Build from source (Rust 1.99 or newer):

```bash
git clone https://github.com/cognirail/statusrail
cargo install --path statusrail --locked
statusrail setup
```

`statusrail setup` writes the `statusLine` entry in `~/.claude/settings.json` (only that entry; everything else in
the file is kept). `statusrail setup --print` shows the entry without writing it.

## Configure

```bash
statusrail configure
```

opens a local page: drag widgets between lines, change thresholds, and see a preview. Saving writes
`~/.config/statusrail/config.toml` (`$STATUSRAIL_CONFIG` overrides the path).

![The configure page: a live preview on top, widgets arranged in lines on the left, thresholds on the right](docs/configure.png)

The page is in English or Chinese ([screenshot](docs/configure-zh.png)): it follows the browser's language, and the
button at the top right switches and remembers the choice.

The same file by hand:

```toml
refresh_interval = 5          # seconds; applied by `statusrail setup`
separator = " │ "
lines = [
  ["project", "context", "duration", "tasks"],
  ["model", "tokens", "limits", "spend", "integrations"],
]

[context]
warn = "75%"                  # share of the auto-compact window, or a token count: 300000, "300K"
danger = "90%"
bar_width = 10
# window = 400000             # auto-compact window; inferred from Claude Code's data when unset

[tokens]
sub_label = "sub"

[spend]
keep_days = 7
```

`statusrail check` validates the file. If it is broken, the status line keeps rendering with defaults and says so.

## Widgets

| id | shows |
| --- | --- |
| `project` | folder and git branch, `*` when there are uncommitted changes |
| `context` | context in use against the auto-compact window; `⚠ compact soon` at `warn`, `⛔ /compact` at `danger` |
| `duration` | session wall-clock time |
| `tasks` | completed / total tasks |
| `model` | model and reasoning effort |
| `tokens` | tokens used by the main agent and by subagents |
| `limits` | 5-hour and 7-day rate limit usage and reset times, from the data Claude Code passes in |
| `spend` | `Σ` session cost, `Δ` cost of the current turn, `💰` today across all sessions |
| `integrations` | every detected integration that is not placed by its own id |

A widget with nothing to show takes no space.

### Integrations

An integration is a widget for another tool that appears only when that tool is present.

| id | tool | detected by |
| --- | --- | --- |
| `ponytail` | [ponytail](https://github.com/DietrichGebert/ponytail): definitions reused instead of new code, this session · today | `~/.config/ponytail/band/*.csv` |

Put `integrations` in a line to show whatever is detected, or an integration's id to pin its position.

### Your own widgets

```toml
[[custom]]
id = "branch-age"
command = "git log -1 --format=%cr"   # first line of stdout is shown; empty output hides the widget
ttl = 60                              # seconds to reuse the output
timeout_ms = 1000

[[custom]]
id = "k8s"
command = "kubectl config current-context"
when_path = "~/.kube/config"          # show only when this path exists
```

Add the id to `lines`. The command runs with `sh -c`, gets the same JSON on stdin that Claude Code gives the status
line, and may print ANSI colors. `text = "…"` instead of `command` shows fixed text.

A script kept next to the config file is reached through `$STATUSRAIL_CONFIG_DIR`, the directory of the config file
with symlinks resolved: `command = '"$STATUSRAIL_CONFIG_DIR/widgets/quota.sh"'`.

The output is cached per session and working directory. `timeout_ms` is enforced by the render that started the
command: when Claude Code cancels that render the command keeps running until it ends by itself, so give a command
that talks to the network its own timeout (`curl --max-time 2 …`).

## What statusrail reads and writes

- Reads: stdin from Claude Code, the session's transcript files, its own config, `git` in the project directory.
- Writes: its state under `~/.cache/statusrail/` (`$STATUSRAIL_CACHE_DIR`), and its config when you save from the
  configure page.
- It does not read credentials and makes no network requests.
- `NO_COLOR` turns colors off.

## Development

```bash
cargo test
cognirail-rust-lint-config check    # https://github.com/cognirail/rust-lint-config
```

A widget is one file in `src/widgets/` and one line in `BUILTIN`; an integration is one file in `src/integrations/`
and one line in `ALL`.

## License

[MIT](./LICENSE)
