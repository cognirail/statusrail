---
description: Point Claude Code's status line at statusrail
allowed-tools: Bash(statusrail setup:*)
---

!`statusrail setup 2>&1 || echo "statusrail is not on PATH. Install it first: see the Install section of the statusrail README."`

The line above is the result of the setup. Reply with one sentence: either that the status line now uses statusrail and takes effect after restarting Claude Code, or the error shown, verbatim.
