#!/usr/bin/env bash
# Phase 161 — the `/plugins` page

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# the `/plugins` page (docs/plugins.md). Drive it end to end against a REAL
# local marketplace planted in a temp folder — a Claude Code plugin with a
# skill, a command, an agent and a Stop hook, and an Agent Plugins one with
# a skill — and a fresh config home: open it from the palette, add the
# marketplace on the `+ Add` tab by typing its folder, see its tab open
# under the notice, open a plugin's detail page, install it, answer the
# trust review its hook brings, switch it off and on from the list, and
# prove it PERSISTED — plugins.json and trust.json on disk, and a second
# process whose `/skills` lists the plugin's skill and command namespaced.
S161="${S}_plugins"
PL_CFG="$(mktemp -d)"
PL_MARKET="$(mktemp -d)"
mkdir -p "$PL_MARKET/.claude-plugin" \
	"$PL_MARKET/plugins/lint/.claude-plugin" "$PL_MARKET/plugins/lint/skills/fix" \
	"$PL_MARKET/plugins/lint/commands" "$PL_MARKET/plugins/lint/agents" \
	"$PL_MARKET/plugins/lint/hooks" "$PL_MARKET/plugins/portable/skills/summarize"
cat >"$PL_MARKET/.claude-plugin/marketplace.json" <<'JSON'
{"name": "acme-tools", "owner": {"name": "Acme"}, "plugins": [
  {"name": "lint", "source": "./plugins/lint", "description": "Lints every file the agent writes"},
  {"name": "portable", "source": "./plugins/portable"}
]}
JSON
cat >"$PL_MARKET/plugins/lint/.claude-plugin/plugin.json" <<'JSON'
{"name": "lint", "version": "1.2.0", "description": "Lints every file the agent writes and stops a turn that leaves a failure behind.", "author": {"name": "Acme"}}
JSON
cat >"$PL_MARKET/plugins/lint/skills/fix/SKILL.md" <<'SKILL'
---
description: Fix the lint failures in the files just written
---
Run ${CLAUDE_PLUGIN_ROOT}/fix.sh.
SKILL
printf -- '---\ndescription: Explain a lint rule\n---\nExplain $ARGUMENTS.\n' >"$PL_MARKET/plugins/lint/commands/explain.md"
printf -- '---\ndescription: Reviews lint output\n---\nYou review.\n' >"$PL_MARKET/plugins/lint/agents/reviewer.md"
cat >"$PL_MARKET/plugins/lint/hooks/hooks.json" <<'JSON'
{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/stop-check.sh"}]}]}}
JSON
cat >"$PL_MARKET/plugins/portable/plugin.json" <<'JSON'
{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "portable", "description": "Portable skills in the Agent Plugins format"}
JSON
printf -- '---\nname: summarize\ndescription: Summarize a document\n---\nSummarize.\n' >"$PL_MARKET/plugins/portable/skills/summarize/SKILL.md"
APP_PL="env ALTER_ZERO_TELEMETRY=0 ALTER_ZERO_UPDATE_CHECK=0 ALTER_ZERO_PROJECT_CONFIG=0 ALTER_ZERO_CONFIG_DIR=$PL_CFG ALTER_ZERO_CHECKPOINTS=0 ALTER_ZERO_HISTORY_FILE=/dev/null ALTER_ZERO_SKILLS_DIR=$SMOKE_SKILLS ALTER_ZERO_AGENTS_DIR=$SMOKE_AGENTS ALTER_ZERO_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS $BIN"
launch "$S161" 100 40 "$APP_PL"
# The palette lists it.
type_text "$S161" "/plug"
sleep 0.4
palette="$(pane "$S161")"
dump "the palette filtered to /plugins" "$palette"
expect_has "$palette" -F "Browse, install and manage plugins" "/plugins is missing from the slash-command palette"
keys "$S161" Enter
empty="$(wait_pane 5 "$S161" -F "Add a marketplace to browse its plugins")"
dump "the page with nothing added" "$empty"
expect_has "$empty" -E "^  Plugins *$" "the page does not open on its title"
expect_has "$empty" -F " All   Installed 0   + Add" "the tab strip is not All / Installed / + Add"
expect_has "$empty" -F "No marketplaces yet" "an empty page does not say what to do"
# The `+ Add` tab: its line is the source; the suggestions sit under it.
keys "$S161" Left
add_tab="$(wait_pane 3 "$S161" -F "anthropics/claude-plugins-official")"
dump "the + Add tab" "$add_tab"
expect_has "$add_tab" -F "openai/plugins" "the + Add tab does not suggest Codex's catalog"
type_text "$S161" "$PL_MARKET"
sleep 0.3
keys "$S161" Enter
added="$(wait_pane 10 "$S161" -F "acme-tools added")"
dump "the marketplace added" "$added"
expect_has "$added" -F "Added the acme-tools marketplace" "adding the marketplace was not confirmed with a toast"
expect_has "$added" -F " acme-tools " "the new marketplace has no tab"
expect_has "$added" -E "^  → lint +\+ available +Lints every file the agent writes" "the lint row is not listed as available under the selection"
expect_has "$added" -E "portable +\+ available" "the Agent Plugins plugin is not listed"
expect_has "$added" -F "ctrl+r remove · " "a folder marketplace's tab does not offer removal"
# The detail page: what it would install, and the warning.
keys "$S161" Enter
detail="$(wait_pane 3 "$S161" -F "Install plugin")"
dump "lint's detail page" "$detail"
for expect in "lint · available · acme-tools" "Claude Code plugin" "lint:fix" "lint:explain" \
	"lint:reviewer" "Stop (1)" "Plugins can run code on your computer"; do
	expect_has "$detail" -F "$expect" "the detail page is missing '$expect'"
done
expect_has "$detail" -E "❯ 1\. Back to plugins" "the detail page does not open on Back"
# Install: the review opens over the page for the plugin's hook.
keys "$S161" 2
review="$(wait_pane 10 "$S161" -F "Trust selected and continue")"
dump "the review an install brought" "$review"
expect_has "$review" -F "Plugin lint" "the review does not say whose hook it is"
expect_has "$review" -F "stop-check.sh" "the review does not show the hook's command"
expect_lacks "$review" -F '${CLAUDE_PLUGIN_ROOT}' "the hook's placeholder was not expanded"
keys "$S161" Enter
installed="$(wait_pane 5 "$S161" -F "lint · enabled · acme-tools")"
dump "the detail page after installing" "$installed"
expect_has "$installed" -F "2. Disable plugin" "an installed plugin's page does not offer Disable"
expect_has "$installed" -F "3. Uninstall plugin" "an installed plugin's page does not offer Uninstall"
# Back on the list, Space switches it off and on.
keys "$S161" Escape
sleep 0.3
keys "$S161" Space
off="$(wait_pane 3 "$S161" -F "Disabled lint")"
dump "after Space" "$off"
expect_has "$off" -E "lint +◯ disabled" "Space did not switch lint off"
keys "$S161" Space
on="$(wait_pane 3 "$S161" -F "Enabled lint")"
expect_has "$on" -E "lint +✔ enabled" "Space did not switch lint back on"
keys "$S161" Escape
closed="$(wait_pane 3 "$S161" -F "dummy_model_name")"
expect_lacks "$closed" -F "space on/off" "Esc did not close the page"
tmux kill-session -t "$S161" 2>/dev/null
note "plugins.json and trust.json on disk"
cat "$PL_CFG/plugins.json" 2>/dev/null || echo "(no plugins.json)"
grep -qF '"lint@acme-tools"' "$PL_CFG/plugins.json" 2>/dev/null ||
	fail "the install was not recorded in plugins.json"
grep -qF '"enabled": true' "$PL_CFG/plugins.json" 2>/dev/null ||
	fail "the plugin was not left on"
grep -qF "stop-check.sh" "$PL_CFG/trust.json" 2>/dev/null ||
	fail "trusting the plugin's hook was not recorded in trust.json"
# A second process loads it at startup: /skills lists its skill and command.
launch "$S161" 100 40 "$APP_PL"
type_text "$S161" "/skills"
sleep 0.4
keys "$S161" Enter
skills="$(wait_pane 5 "$S161" -F "lint:fix")"
dump "/skills in a second process" "$skills"
expect_has "$skills" -F "lint:explain" "the plugin's command is not a skill in the next session"
tmux kill-session -t "$S161" 2>/dev/null
rm -rf "$PL_CFG" "$PL_MARKET"
