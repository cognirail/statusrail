---
description: Point Claude Code's status line at statusrail
allowed-tools: Bash(sh "${CLAUDE_PLUGIN_ROOT}/scripts/plugin-statusrail.sh" *)
---

!`sh "${CLAUDE_PLUGIN_ROOT}/scripts/plugin-statusrail.sh" "${CLAUDE_PLUGIN_DATA}" setup 2>&1 || echo "Setup failed."`

The lines above are the result of the setup. Reply with one sentence: either that the status line now uses statusrail and takes effect after restarting Claude Code, or the error shown, verbatim.
