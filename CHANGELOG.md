# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
