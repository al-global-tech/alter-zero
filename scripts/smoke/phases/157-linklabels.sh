#!/usr/bin/env bash
# Phase 157 — a MARKDOWN LINK shows its LABEL, and the label opens the whole target

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# A MARKDOWN LINK SHOWS ITS LABEL (docs/links.md *A link shows its label*).
# The markdown tour's `[link](https://github.com/linuztx/alter-zero)` used to
# read `link (https://github.com/linuztx/alter-zero)`, and where the row was
# too short the address wrapped onto a row of its own under a label that
# already opened it. In a terminal known to open hyperlinks the label alone
# shows, and the raw byte stream (pipe-pane, read before tmux interprets it)
# brackets the label's cells with an OSC 8 open for the WHOLE target.
#
# Where a click may open nothing the target stays written out, so a label
# never hides the only usable address. tmux is such a place by default — it
# drops OSC 8 unless its `hyperlinks` feature is on — which is what this
# suite's panes are; so the label-only runs tell the app it runs in WezTerm
# (TERM_PROGRAM, with tmux's own TMUX and TERM taken away), and the others
# leave the pane as it is. Four runs:
#   1. "WezTerm": the label alone, linked to the whole target;
#   2. "WezTerm" with ALTER_ZERO_HYPERLINKS=0: no hyperlinks at all, so the
#      target is written out, and no escape is emitted;
#   3. plain tmux: the target written out, label and target both linked;
#   4. tmux with ALTER_ZERO_HYPERLINKS=1 (a tmux passing hyperlinks): the
#      label alone again.
S157="${S}_linklabel"
LINK157="https://github.com/linuztx/alter-zero"
PROMPT157="stream some markdown to me"
WEZTERM157="-u TMUX TERM=xterm-256color TERM_PROGRAM=WezTerm"

# run157 ENV_PREFIX RAWFILE — the tour in a fresh session under ENV_PREFIX,
# the raw stream teed into RAWFILE; prints the settled pane (with history).
run157() {
	local prefix="$1" raw="$2"
	tmux kill-session -t "$S157" 2>/dev/null
	launch "$S157" 100 60 "env $prefix $CFG_ENV_NOHIST ALTER_ZERO_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS ALTER_ZERO_CHUNK_DELAY_MS=2 $BIN" || return 1
	tmux pipe-pane -t "$S157" -o "cat >> $raw"
	submit "$S157" "$PROMPT157"
	wait_summaries 90 "$S157" 1 -S -400
}

# runs157 RAWFILE — the text each OSC 8 open for the tour's link wraps: the
# first run of printed characters after the open, past any cursor or style
# escapes (Phase 113's reading).
runs157() {
	tr -d '\n' <"$1" |
		grep -aoE $']8;id=az[0-9]+;https://github\\.com/linuztx/alter-zero\x1b\\\\(\x1b\\[[0-9;?]*[A-Za-z])*[^\x1b]+' |
		sed -E $'s/.*\x1b\\\\//; s/\x1b\\[[0-9;?]*[A-Za-z]//g'
}

# 1. A terminal that opens hyperlinks: the label alone.
RAW1="$SMOKE_TMP/labels-1.raw"
pane1="$(run157 "$WEZTERM157" "$RAW1")" || fail "the markdown tour never settled (WezTerm)"
note "a terminal that opens hyperlinks — the label alone"
printf '%s\n' "$pane1" | grep -F "Prose with" | head -2
expect_has "$pane1" -F "a link and a bare URL" "the link's label is not followed straight by the prose"
expect_lacks "$pane1" -F "($LINK157)" "the target is still written out after the label"
runs1="$(runs157 "$RAW1")"
printf '%s\n' "$runs1" | sort | uniq -c | head -4
expect_has "$runs1" -xF "link" "no OSC 8 open for the whole target wraps the label"
# An underline colour SGR (58;2;r;g;b or 58;5;n) — not `ESC[58;1H`, which in
# this 60-row pane is a cursor move to row 58.
if grep -aqE $'\x1b\\[58;[25];[0-9;]*m' "$RAW1"; then
	fail "the link-id carrier leaked as an SGR 58 underline colour"
fi

# 2. The same terminal with hyperlinks turned off: the target written out,
# and no escape anywhere.
RAW2="$SMOKE_TMP/labels-2.raw"
pane2="$(run157 "$WEZTERM157 ALTER_ZERO_HYPERLINKS=0" "$RAW2")" || fail "the markdown tour never settled (hyperlinks off)"
note "hyperlinks off — the target written out"
printf '%s\n' "$pane2" | grep -F "Prose with" | head -2
expect_has "$pane2" -F "a link ($LINK157)" "with hyperlinks off the target is not written out after the label"
if grep -aqF "]8;" "$RAW2"; then
	fail "ALTER_ZERO_HYPERLINKS=0 still emitted OSC 8"
fi

# 3. Plain tmux: the target written out, both names linked.
RAW3="$SMOKE_TMP/labels-3.raw"
pane3="$(run157 "" "$RAW3")" || fail "the markdown tour never settled (tmux)"
note "under tmux — the target written out, both linked"
printf '%s\n' "$pane3" | grep -F "Prose with" | head -2
expect_has "$pane3" -F "a link ($LINK157)" "under tmux the target is not written out after the label"
runs3="$(runs157 "$RAW3")"
printf '%s\n' "$runs3" | sort | uniq -c | head -4
expect_has "$runs3" -xF "link" "the label lost its hyperlink under tmux"
expect_has "$runs3" -xF "$LINK157" "the written target lost its hyperlink under tmux"

# 4. A tmux said to pass hyperlinks through: the label alone.
RAW4="$SMOKE_TMP/labels-4.raw"
pane4="$(run157 "ALTER_ZERO_HYPERLINKS=1" "$RAW4")" || fail "the markdown tour never settled (forced)"
note "ALTER_ZERO_HYPERLINKS=1 under tmux — the label alone"
printf '%s\n' "$pane4" | grep -F "Prose with" | head -2
expect_has "$pane4" -F "a link and a bare URL" "ALTER_ZERO_HYPERLINKS=1 did not show the label alone"
expect_lacks "$pane4" -F "($LINK157)" "ALTER_ZERO_HYPERLINKS=1 still wrote the target out"
expect_has "$(runs157 "$RAW4")" -xF "link" "the forced label is not the hyperlink"

tmux kill-session -t "$S157" 2>/dev/null
