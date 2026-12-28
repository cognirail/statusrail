# statusrail

A status line for [Claude Code](https://code.claude.com/docs/en/statusline) that is fast, driven by one config
file, and counts subagents correctly.

![The status line on a 1M model in three states: normal, 312K with "compact", and 372K with "/compact"](docs/statusline.png)

- **A warning before auto-compact.** The bar and the figures show the model's full window. The alerts follow the
  auto-compact window: a 1M model that auto-compacts at 400K turns yellow at 300K and red at 360K. `┃` on the
  bar marks where that window ends. With auto-compact off, there is no mark and the same thresholds apply to the full
  window.
- **Subagent tokens and cost.** Session cost includes subagents. Token totals are read from the main transcript and
  every subagent transcript, each API message counted once (a transcript repeats a message on several lines, and a
  forked subagent starts with a copy of its parent's message).
- **Live while subagents work.** Claude Code only re-renders on main-session events. statusrail sets
  `refreshInterval`, so cost and tokens keep moving while the main session waits for a subagent.
- **One config file.** Which widgets, in which order, on which line; alert thresholds; refresh interval; your own
  widgets. Edit the TOML, or arrange it by drag and drop with `statusrail configure`.
- **Fast.** A single native binary; a render takes a few milliseconds plus two `git` calls.

## Install

macOS and Linux, Apple silicon / ARM64 and x86-64. Pick one.

**As a Claude Code plugin**, which keeps the binary up to date with the plugin:

```text
/plugin marketplace add cognirail/statusrail
/plugin install statusrail@statusrail
```

Restart Claude Code, then run `/statusrail:setup`. `/statusrail:configure` opens the layout editor. To update
automatically, turn on auto-update for the `statusrail` marketplace in `/plugin` → **Marketplaces**; Claude Code leaves
it off for third-party marketplaces.

**From the command line**, into `~/.local/bin` (`sh -s -- --dir <path>` for another place):

```bash
curl -fsSL https://github.com/cognirail/statusrail/releases/latest/download/install.sh | sh
~/.local/bin/statusrail setup
```

Run the first line again to update.

**From source**, with Rust 1.99 or newer:

```bash
cargo install --git https://github.com/cognirail/statusrail --locked
statusrail setup
```

`statusrail setup` writes the `statusLine` entry in `~/.claude/settings.json` (only that entry; everything else in
the file is kept). `statusrail setup --print` shows the entry without writing it. To uninstall, delete that entry,
then the plugin or the binary.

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
lines = [
  ["project", "context", "duration", "tasks"],
  ["model", "tokens", "limits", "spend", "integrations"],
]

[general]
refresh_interval = 5          # seconds; applied by `statusrail setup`
separator = " │ "

[context]
warn = "75%"                  # share of the auto-compact window, or a token count: 300000, "300K"
danger = "90%"
bar_width = 10
bar_fill = "█"                # one character for a filled cell
# bar_warn_fill = "▇"         # filled cells while yellow; bar_fill when not set. ▇ stands a little lower
bar_partial = ""              # "▏▎▍▌▋▊▉" moves the bar in eighths of a cell; "" fills whole cells only
bar_empty = "░"
bar_tick = "┃"                # where the auto-compact window ends
# bar_track = "#222a3a"       # color behind the bar; none when not set. With bar_partial, set it and use
                              # bar_empty = " ": the rest of a partly filled cell then looks like an empty cell

[tasks]
placeholder = "Tasks 0/0"     # shown while there is no data; "" hides the widget until there is

[tokens]
sub_label = "sub"             # tok 24.9M +sub 7.6M; "" gives tok 24.9M · 7.6M
placeholder = "tok 0"

[limits]
placeholder = "5h - · 7d -"

[spend]
keep_days = 7
```

`statusrail check` validates the file. If it is broken, the status line keeps rendering with defaults and says so.

## Widgets

| id | shows |
| --- | --- |
| `project` | folder and git branch, `*` when there are uncommitted changes |
| `context` | context in use against the model's full window; `┃` where the auto-compact window ends; `⚠ compact` at `warn`, `⛔ /compact` at `danger` |
| `duration` | session wall-clock time |
| `burn` | tokens per minute used by the main agent and by subagents, over the last 5 minutes |
| `tasks` | completed / total tasks |
| `model` | model and reasoning effort |
| `tokens` | tokens used by the main agent and by subagents |
| `limits` | 5-hour and 7-day rate limit usage and reset times, from the data Claude Code passes in |
| `spend` | `Σ` session cost, `Δ` cost of the current turn, `💰` today across all sessions |
| `integrations` | every detected integration that is not placed by its own id |

A new session has no tasks, tokens or limits yet: those widgets show their `placeholder` until they do. Any other widget
with nothing to show takes no space.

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
- It does not read credentials and makes no network requests. Only the installer does: it downloads the binary and its
  SHA-256 from this repository's GitHub Releases. The plugin runs the installer when a session starts, and downloads
  only when its binary is missing or is not the plugin's version.
- `NO_COLOR` turns colors off.

## Development

```bash
cargo test
cognirail-rust-lint-config check    # https://github.com/cognirail/rust-lint-config
```

To release, set the same version in `Cargo.toml` and `.claude-plugin/plugin.json`, describe the changes in
[CHANGELOG.md](./CHANGELOG.md), merge, and push the tag `v<version>`: CI builds the four binaries and publishes them.

A widget is one file in `src/widgets/` and one line in `BUILTIN`; an integration is one file in `src/integrations/`
and one line in `ALL`.

A setting is one line in the `settings!` block of the table it belongs to: its key, type, default, and the label and
hint the configure page shows.

```rust
bar_fill: char = '█', "Filled cell", "";
```

The config file accepts the key, and the configure page shows a field for it, from that line alone. The Chinese label
goes in `ZH_OPTIONS` in `assets/configurator.html`; a test fails when it is missing. A widget's first setting also
needs the table: a `settings!` block in the widget's file, `options: <Table>::OPTIONS` in its `SPEC`, and a field
named after the widget's id in `Config`.

## License

[MIT](./LICENSE)
