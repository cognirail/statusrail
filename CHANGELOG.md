# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **Breaking:** `refresh_interval` and `separator` moved from the top of the config file into a `[general]` table.
  A file that still has them at the top is reported as invalid, and the status line renders with the defaults until
  they are moved. Every table of the file now holds the settings of one thing: `[general]`, or a widget.
- `refresh_interval = 0` is refused when the file is read, not reported as a problem afterwards.
- On the configure page, each widget's settings are listed under the widget's name, built from what the widget
  declares.

### Added

- `burn`, a widget with the tokens per minute of the main agent and of subagents over the last 5 minutes:
  `🔥 420K +sub 96K/min`. It is not in the default layout.
- `sub_label = ""` under `[tokens]` separates the two totals with a dot, `tok 24.9M · 7.6M`, and shows the subagent
  total even when it is 0.
- `placeholder` under `[tasks]`, `[tokens]` and `[limits]`, and on the configure page: what the widget shows before
  there is data. A new session now starts with `Tasks 0/0`, `tok 0` and `5h - · 7d -` instead of leaving them out until
  the first reply. `placeholder = ""` hides the widget as before.
- The context bar's characters are settings: `bar_fill`, `bar_warn_fill`, `bar_empty`, `bar_tick` and `bar_partial`
  under `[context]`, and on the configure page. The defaults draw the bar as before.
- `bar_partial = "▏▎▍▌▋▊▉"` moves the bar in eighths of a cell. On a 1M model that auto-compacts at 400K the bar
  filled a cell three times before compacting; now it moves every 12.5K tokens up to 300K. The cell after that holds
  the auto-compact mark, so over the last 100K the bar stands still and only its colour changes.
- `bar_track = "#222a3a"` puts a color behind the bar. A partly filled cell leaves the rest of its cell to the
  terminal's background, which shows as a gap before the first `░`; with a track color and `bar_empty = " "` the bar is
  one piece.
- `bar_warn_fill = "▇"` brings back the lower yellow bar of 0.1.1, for terminals where yellow looks taller than green
  and red.

### Fixed

- A new session shows the model's window, `0%(0/1M)`. It showed `0%(-/-)` until the first reply, although Claude Code
  reports the size from the start.

## [0.1.2] - 2026-12-26

### Fixed

- The yellow context bar is as tall as the green and red ones. It was drawn with a block one eighth lower, so it stood
  below the empty cells and the tick beside it.

## [0.1.1] - 2026-12-25

### Added

- A tick on the context bar shows where auto-compact's window ends: `███┃░░░░░░ 36%(360K/1M) ⛔ /compact`. The bar is
  measured against the model's full window while the colors follow the auto-compact window, so on a 1M model that
  auto-compacts at 400K the bar turned red at a third of its length with nothing to explain it. Now it turns yellow and
  red as it reaches the tick. There is no tick when auto-compact is off, when its window ends with the bar, or in the
  first 10% of the window, where its size cannot be worked out reliably.

### Fixed

- `install.sh` on macOS stops at a download that fails and names it. The `curl` that ships with macOS exits 0 on a
  404 when `--retry` is set, so the script carried on without the file.

## [0.1.0] - 2026-12-25

First release: a status line for Claude Code in one native binary, set up by one config file.

- Context in use against the model's full window, with `⚠ compact` and `⛔ /compact` before auto-compact.
- Tokens and cost that include subagents, each API message counted once, and that keep moving while subagents work.
- Rate limits, session time, tasks, project and model; integrations that appear when their tool is detected; your own
  widgets from a command or fixed text.
- `statusrail configure`: a local page, in English or Chinese, to arrange widgets and change thresholds.
- Prebuilt binaries for macOS and Linux on ARM64 and x86-64, an install script, and a Claude Code plugin.

[0.1.2]: https://github.com/cognirail/statusrail/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/cognirail/statusrail/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/cognirail/statusrail/releases/tag/v0.1.0
