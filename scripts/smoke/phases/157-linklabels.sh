#!/usr/bin/env bash
# Phase 157 — a web link shows its label alone, opening the whole URL, where the terminal opens links

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# LINK LABELS (docs/links.md *Labels*). `[link](https://github.com/…)` in the
# dummy's markdown tour used to read `link (https://github.com/…)` on every
# terminal. Where the terminal is known to open OSC 8 links the label alone is
# the link — underlined in the link colour, the WHOLE URL riding its hyperlink
# — and the URL never reaches the text. Elsewhere the URL stays in the text so
# a label never hides the only usable address: a tmux pane (every phase runs
# in one) relays or drops the escape whatever terminal holds it, so there the
# default keeps `label (url)`; `ALTER_ZERO_HYPERLINKS=1` vouches for the
# terminal and shows the label alone anyway; `=0` writes no escape at all and
# keeps the URL. The escape renders as nothing, so the hyperlink is read off
# the RAW byte stream (pipe-pane), the label and the URL off the pane.
S157="${S}_labels"
S157D="${S}_labelsdefault"
S157O="${S}_labelsoff"
RAW157="$SMOKE_TMP/labels.raw"
RAW157O="$SMOKE_TMP/labelsoff.raw"
TOUR_PROMPT="stream some markdown to me"
URL157="https://github.com/linuztx/alter-zero"
FAST="ALTER_ZERO_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS ALTER_ZERO_CHUNK_DELAY_MS=1"
# 120 columns: the tour's inline-styles line keeps `link`, and in the
# fallback `link (url)`, on one row.
launch "$S157" 120 60 "env $CFG_ENV_NOHIST $FAST ALTER_ZERO_HYPERLINKS=1 $BIN"
launch "$S157D" 120 60 "env $CFG_ENV_NOHIST $FAST $BIN"
launch "$S157O" 120 60 "env $CFG_ENV_NOHIST $FAST ALTER_ZERO_HYPERLINKS=0 $BIN"
tmux pipe-pane -t "$S157" -o "cat >> $RAW157"
tmux pipe-pane -t "$S157O" -o "cat >> $RAW157O"
submit "$S157" "$TOUR_PROMPT"
submit "$S157D" "$TOUR_PROMPT"
submit "$S157O" "$TOUR_PROMPT"

labels_pane="$(wait_pane 40 "$S157" -S -300 -- -F "Two commands away")" ||
	fail "the forced tour never settled"
note "forced: the label alone (the tour's inline-styles line)"
printf '%s\n' "$labels_pane" | grep -A1 -F "Prose with"
expect_has "$labels_pane" -F "a link and a bare URL" "the link's label is not standing alone"
expect_lacks "$labels_pane" -F "$URL157" "the hidden URL reached the text"
# The raw stream: the label — and only the label — sits inside an OSC 8
# hyperlink to the whole URL. Every CSI sequence is stripped first: the run
# opens with a cursor move and its dress (underline, link colour) changes
# inside it, while the OSC 8 frame itself is no CSI and stays.
labels_plain="$(sed -E $'s/\x1b\\[[0-9;:?]*[A-Za-z]//g' "$RAW157")"
if ! grep -aqE $']8;id=az[0-9]+;https://github\\.com/linuztx/alter-zero\x1b\\\\link\x1b]8;;\x1b\\\\' <<<"$labels_plain"; then
	fail "no OSC 8 hyperlink to the whole URL wraps exactly the label"
fi
if grep -aqE $']8;id=az[0-9]+;https://github\\.com/linuztx/alter-zero\x1b\\\\[^\x1b]*https' <<<"$labels_plain"; then
	fail "a hyperlink to the hidden URL wraps URL text"
fi
# The label is underlined — the link dress, not just a hidden target.
if ! grep -aqE $'\x1b\\[4m[^\x1b]*(\x1b\\[[0-9;:]*m)*link' "$RAW157"; then
	fail "the label is not underlined"
fi
# An SGR 58 underline colour (`ESC [ … 58 ; … m`) — matched as an SGR, since
# this 60-row pane also moves the cursor to row 58 (`ESC [ 58 ; 1 H`).
if grep -aqE $'\x1b\\[([0-9;:]*;)?58[;:][0-9;:]*m' "$RAW157"; then
	fail "the link-id carrier leaked as an SGR 58 underline colour"
fi

default_pane="$(wait_pane 40 "$S157D" -S -300 -- -F "Two commands away")" ||
	fail "the default tour never settled"
note "default in a tmux pane: the URL stays in the text"
printf '%s\n' "$default_pane" | grep -A1 -F "Prose with"
expect_has "$default_pane" -F "a link ($URL157) and a bare URL" "a pane hid the URL behind its label"

off_pane="$(wait_pane 40 "$S157O" -S -300 -- -F "Two commands away")" ||
	fail "the gate-off tour never settled"
note "gate off: the URL in the text, no escape written"
expect_has "$off_pane" -F "a link ($URL157) and a bare URL" "turning links off hid the URL"
if grep -aqF "]8;" "$RAW157O"; then
	fail "ALTER_ZERO_HYPERLINKS=0 still emitted OSC 8"
fi

tmux kill-session -t "$S157" 2>/dev/null
tmux kill-session -t "$S157D" 2>/dev/null
tmux kill-session -t "$S157O" 2>/dev/null
smoke_finish
