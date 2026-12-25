---
description: Open the statusrail layout editor in your browser
allowed-tools: Bash(sh "${CLAUDE_PLUGIN_ROOT}/scripts/plugin-statusrail.sh" *)
---

Run this in the background with the Bash tool:

```bash
sh "${CLAUDE_PLUGIN_ROOT}/scripts/plugin-statusrail.sh" "${CLAUDE_PLUGIN_DATA}" configure
```

It prints a local URL and opens it in the browser; it exits when the user clicks Done on the page or after 15 minutes without requests.

Reply with the URL it printed and nothing else, or with the error it printed, verbatim.
