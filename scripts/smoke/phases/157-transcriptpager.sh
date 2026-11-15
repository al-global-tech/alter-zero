#!/usr/bin/env bash
# Phase 157 — the Ctrl+O pager says where you are: a pinned cell header, ←/→, a counted rule

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# The Ctrl+O transcript's way-finding (docs/transcript-pager.md) — the Ctrl+D
# view's three aids, for the transcript. A transcript is a few dozen cells
# over thousands of rows of output, and deep in a command's output nothing
# on screen used to say which command printed it: you scrolled up to find
# the `● Bash(…)` header and back down to where you were.
#
# A handcrafted rollout (the Phase 48 shape) carries two `bash` calls taller
# than the pane — one with a command wider than it — and a real `!seq 1 50`
# adds a shell cell on top, so all three pinning shapes are on one page:
#   (a) the pager opens tail-following inside the `!` cell: its dark
#       `! seq 1 50` header is pinned over the output, the bottom rule counts
#       the page, and the hint row teaches the step;
#   (b) ← opens that cell's own header, then the cell before it, entry by
#       entry — and scrolled into the wide command's output its header pins
#       in ONE row, cut with `…)`, the wrapped rest of it off screen;
#   (c) → walks forward from the top, and paging into the first call's
#       output pins `● Bash(seq 1 60)` with the output carrying on under it;
#   (d) `q` returns to the intact composer, and a backtrack preview's hint
#       row stops promising the entry step, since ←/→ step the highlight
#       there.
S157="${S}_pager"
PG_DIR="$(work_dir pager)"
PG_SESSIONS="$(mktemp -d "$SMOKE_TMP/pager-sessions.XXXXXX")"
mkdir -p "$PG_SESSIONS/2026/07/23"
python3 - "$PG_SESSIONS/2026/07/23/rollout-2026-07-23T10-00-00-15715715.jsonl" "$PG_DIR" <<'PY'
import json, sys

path, cwd = sys.argv[1], sys.argv[2]
stamp = "2026-07-23T10:00:00.000Z"
wide = ("for n in $(seq 1 30); do printf 'row %s\\n' \"$n\"; done "
        "# a deliberately long command line, wider than the pane, to wrap its header")


def record(kind, payload):
    return json.dumps({"timestamp": stamp, "type": kind, "payload": payload})


def message(role, text):
    return record("message", {"role": role, "text": text, "timestamp": "10:00 AM"})


def bash(command, output):
    return record("tool", {
        "name": "Bash", "args": command, "ok": True,
        "output": "Exit code: 0\n" + output,
        "timestamp": "10:00 AM", "shell": False, "truncated": False,
    })


lines = [
    record("session_meta", {
        "id": "smoke-157", "timestamp": stamp, "cwd": cwd,
        "model": "dummy_model_name", "originator": "alter-zero", "version": "0.1.0",
    }),
    message("user", "count to sixty"),
    message("assistant", "Counting with seq."),
    bash("seq 1 60", "\n".join(str(n) for n in range(1, 61))),
    message("assistant", "Counted to sixty."),
    bash(wide, "\n".join(f"row {n}" for n in range(1, 31))),
    message("assistant", "Both commands ran."),
]
with open(path, "w") as out:
    out.write("\n".join(lines) + "\n")
PY
PG_APP="env $CFG_ENV_NOHIST ALTER_ZERO_SESSIONS_DIR=$PG_SESSIONS ALTER_ZERO_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS $BIN_ABS --continue"

# pg_row SESSION N — pane row N (1-based), trailing blanks trimmed. Row 1 is
# the pager's title, so row 2 is the body's top row: where a header pins.
pg_row() {
	pane "$1" | sed -n "${2}p" | sed 's/[[:space:]]*$//'
}
# pg_top SECS SESSION [grep opts] PATTERN — wait until the body's top row
# matches; print the pane either way.
pg_top_matches() {
	pg_row "$1" 2 | grep -q "${@:2}"
}
pg_top() {
	local secs="$1" session="$2"
	shift 2
	poll "$secs" pg_top_matches "$session" "$@"
	local status=$?
	pane "$session"
	return "$status"
}

launch -c "$PG_DIR" -w "Both commands ran" "$S157" 80 24 "$PG_APP"
wait_for 5 "$S157" -F "dummy_model_name" || fail "the resumed session never reached its composer"
submit "$S157" "!seq 1 50"
wait_settled 15 "$S157" -E '^[[:space:]]+50[[:space:]]*$' >/dev/null ||
	fail "the !seq 1 50 cell never settled"

# ---- (a) opening inside the shell cell: its header pinned, the page counted ----
keys "$S157" C-o
wait_for 5 "$S157" -F "T R A N S C R I P T" || fail "Ctrl+O did not open the transcript"
opened="$(pg_top 5 "$S157" -E '^! seq 1 50$')" ||
	fail "the pager opened inside the !seq cell without pinning its '! seq 1 50' header on the top row"
dump "the pager, opened tail-following inside the ! cell" "$opened"
expect_has "$opened" -E '^[[:space:]]+50[[:space:]]*$' "the pinned page lost the cell's last output row"
expect_lacks "$opened" -E '⎿[[:space:]]+1[[:space:]]*$' "the cell's first output row is on screen — the top row is the real header, not a pin"
expect_has "$opened" -F "─ 4 messages · 2 tool calls ─" "the bottom rule does not count the page's messages and tool calls"
expect_has "$opened" -F "─ 100% ─" "the count pushed the scroll percentage off the bottom rule"
expect_has "$opened" -F "←/→ prev/next entry" "the hint row does not teach the entry step"

# ---- (b) ← entry by entry; a wide command pins in one row ----
keys "$S157" Left
own="$(pg_top 5 "$S157" -E '^! seq 1 50$')" || fail "← did not open the cell's own header"
dump "← : the ! cell's own header on top" "$own"
expect_eq "$(pg_row "$S157" 3)" "  ⎿  1" "← from inside a cell must land on that cell's header, its first output row under it"
keys "$S157" Left
prev="$(pg_top 5 "$S157" -F "● Both commands ran.")" || fail "a second ← did not open the entry before the ! cell"
dump "← again: the reply before it" "$prev"
keys "$S157" Left
wide="$(pg_top 5 "$S157" -E '^● Bash\(for n in')" || fail "a third ← did not open the wide bash cell"
dump "← again: the wide command's cell, its whole header" "$wide"
expect_has "$wide" -F "to wrap its header)" "the transcript does not show the whole wrapped command"
for _ in 1 2 3 4 5 6 7 8; do keys "$S157" Down; done
pinned="$(pg_top 5 "$S157" -E '^● Bash\(for n in .*…\)$')" ||
	fail "scrolled into the wide command's output, its header did not pin in one row closed by '…)'"
dump "eight rows into the wide command's output" "$pinned"
expect_lacks "$pinned" -F "to wrap its header" "the wrapped header is still on screen — what is on top is not a pin"
expect_eq "$(pg_row "$S157" 3)" "     row 8" "the wide command's output does not carry on under its pinned header"
pin_cols="$(pg_row "$S157" 2 | python3 -c 'import sys; print(len(sys.stdin.read().rstrip("\n")))')"
[ "${pin_cols:-999}" -le 80 ] || fail "the pinned header overflowed the 80-column pane ($pin_cols columns)"

# ---- (c) → from the top; paging into the first call pins it ----
keys "$S157" Home
wait_for 5 "$S157" -E '^─.* 0% ─$' || fail "Home did not reach the top of the transcript"
keys "$S157" Right
first="$(pg_top 5 "$S157" -F "❯ count to sixty")" || fail "→ from the top did not open the first entry"
dump "→ : the first entry" "$first"
keys "$S157" Right
pg_top 5 "$S157" -F "● Counting with seq." >/dev/null || fail "a second → did not open the reply"
keys "$S157" Right
call="$(pg_top 5 "$S157" -E '^● Bash\(seq 1 60\)$')" || fail "a third → did not open the first bash cell"
dump "→ twice more: the first call's header" "$call"
expect_eq "$(pg_row "$S157" 3)" "  ⎿  1" "the first call's output does not start under its header"
keys "$S157" PageDown PageDown
paged="$(wait_pane 5 "$S157" -E '^[[:space:]]+21[[:space:]]*$')" || fail "PageDown did not scroll into the first call's output"
dump "two pages into the first call's output" "$paged"
expect_eq "$(pg_row "$S157" 2)" "● Bash(seq 1 60)" "deep in the first call's output its header is not pinned on the top row"
expect_eq "$(pg_row "$S157" 3)" "     21" "the output does not carry on under the pinned header"
expect_lacks "$paged" -E '⎿[[:space:]]+1[[:space:]]*$' "the call's first output row is on screen — nothing was scrolled off to pin over"

# ---- (d) back to the composer; a preview drops the entry-step hint ----
keys "$S157" q
back="$(wait_pane 5 "$S157" -F "dummy_model_name")" || fail "q did not return to the inline view"
dump "back on the inline view" "$back"
expect_has "$back" -E '^[[:space:]]+50[[:space:]]*$' "the inline view lost the shell cell's output"
keys "$S157" Escape
wait_for 5 "$S157" -F "esc again to edit previous message" || fail "Esc did not prime the backtrack"
keys "$S157" Escape
preview="$(wait_pane 5 "$S157" -F "enter to edit message")" || fail "Esc Esc did not open the backtrack preview"
dump "the backtrack preview" "$preview"
expect_lacks "$preview" -F "prev/next entry" "the preview's hint row still promises the entry step — ←/→ step the highlight there"
expect_has "$preview" -F "to scroll" "the preview lost its scroll hints"
keys "$S157" q
wait_for 5 "$S157" -F "dummy_model_name" || fail "q did not cancel the backtrack preview"
tmux kill-session -t "$S157" 2>/dev/null
