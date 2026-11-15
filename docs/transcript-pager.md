# The Ctrl+O transcript pager: finding your way

## The problem

The Ctrl+O view shows every tool call's **complete** output, which is its
whole point — and what made it hard to read. A `cargo test` run, a `git log`,
a file the agent wrote: each is hundreds of rows under a one-row
`● Bash(cargo test --workspace)` header. Scroll into one and the header is
gone. Twenty rows later nothing on screen says which command printed what you
are reading, so you scroll up to find it and back down to where you were —
and with a parallel batch of five commands you do that five times.

The Ctrl+D context view had the same problem (a context window is a few
dozen messages over thousands of rows) and solved it with three aids, all fed
by one map of where its entries start (`docs/context.md` *Finding your way*).
The transcript now carries the same three, by the same rules.

```
/ T R A N S C R I P T / / / / / / / / / / / / / / / / / / / / / / / / / / / / /
● Bash(for n in $(seq 1 30); do printf 'row %s\n' "$n"; done # a deliberately…)
     row 8                      ↑ the cell the window opens inside, pinned:
     row 9                        the command, in one row, while its output
     row 10                       scrolls under it
     …
─ 4 messages · 2 tool calls ────────────────────────────────────────────── 58% ─
 ↑/↓ to scroll   ←/→ prev/next entry   pgup/pgdn to page   home/end to jump
 q/ctrl+o to quit   esc to edit prev
```

## The three aids

- **The cell the window opens inside is pinned** over the body's top row
  while its own header is scrolled off: deep in a command's output the top
  row still says which command printed it. The pinned row is the cell's
  header **in one row** (below), so it costs exactly one row whatever the
  command's length.
- **←/→ step between entries**, opening the previous or next one at the top
  of the body. ← from inside a cell opens that cell's own header first — the
  whole command, over as many rows as it wraps to — the way a paragraph
  motion does; past the last entry → is the end, where the tail-follow
  re-engages. Every cell is a stop: a prompt, a reply, a tool call, a `!`
  command, a thought, an agent's cell, a notice.
- **The bottom rule counts the page**: `9 messages · 14 tool calls` set into
  its left end, the scroll percentage keeping its place — left out whole when
  the rule cannot hold both (`transcript::labeled_separator`, the Ctrl+D
  rule's own builder).

Inside an **agent session view** the pager shows that agent's transcript, and
it gets all three plus the Ctrl+D view's title rule: `T R A N S C R I P T ·
explore agent · Fetch the weather` (`transcript::pager_title`, which both
views now title their page through). Nothing else on the page tells the
lead's transcript from an agent's.

The transcript's **rows are untouched**. The pin is painted over the window's
top row at render time and nowhere else, so `/export` (which writes the
page's rows, `docs/export.md`), the scroll clamp and every existing row
assertion see exactly what they saw before.

## What an entry is

An **entry** is a cell a reader moves between. The walk that renders the
transcript's rows also says where each one is, so the two cannot disagree:
`transcript_item_block` returns a `Block` — the item's rows plus the
`EntryDraft`s inside them — and the live tail and an agent's page are
assembled from the same blocks.

| transcript item | entry | what it pins |
| --- | --- | --- |
| user prompt, assistant reply | yes | nothing — a message has no header apart from its text |
| backend tool call, task call | yes | `● Name(args)` in one row (`tool::tool_header_pin`) |
| `!` shell command | yes — the dark `! command` header **and** the headerless output under it are one entry | the `! command` line |
| each agent of a group | yes, one per agent | its `● Agent(description) · id` row |
| thought | yes | `Thought for 3s · 228 tokens` (`● Thinking…` while it runs) |
| `/compact` marker, hook-run cell | yes | its first row |
| background / agent notice, error, system notice | yes | nothing — it is all headline |
| turn summary, the banner, the pending backlog | no | — |

A message pins nothing on purpose. In the Ctrl+D view an entry's header is
metadata the text does not contain (its role, its place, its size), so
pinning it adds something; a transcript message has no such row, and pinning
its first line would repeat content at the cost of a row of it. The same goes
for a notice, whose rows are one wrapped headline.

Pictures a cell shows under itself (`docs/images.md`) are rows of that entry:
scrolled into a read image, the top row still says `● Read(shot.png)`.

### The header in one row

`tool_header_lines` renders a call's header whole in the transcript — a long
command wraps over as many rows as it takes. The pin is `tool_header_pin`:

- when the header fits one row it **is** that row, span for span — the same
  bullet (at rest, in the call's status colour, so a failed command pins
  red), the same name, the same arguments: a file tool's path by the
  session's display rule and linked to the file, an MCP call's capitalized
  server and pretty arguments, a commit's message in place of its heredoc.
  Both builders read the name and arguments from one `header_parts`, so they
  cannot name a call differently;
- otherwise it is the arguments' **first line**, cut at the width and closed
  by `…)` — the collapsed header's form. A multi-line script pins its first
  statement (`● Bash(set -e…)`);
- a resolved `AskUserQuestion` cell pins its outcome headline, which is its
  header (`docs/ask.md`).

A cell whose first row is its header (an agent, a thought, a hook run) pins
that row, clamped to the width. No pin is ever wider than the terminal.

### When it pins

`EntryMap::pinned(scroll, rows)` is the Ctrl+D view's `pinned_header` rule,
over entries whose headers can run to several rows:

- the window's top row is inside an entry, past its first row;
- at least one more row of that entry is left under the pin — on the entry's
  last row the pin would cover the only row of it on screen, and on the
  blank under it the next cell is one row down, where a pin would stack one
  header on another;
- the body has at least `PAGER_PIN_MIN_ROWS` (3) rows, the constant both
  views share; fewer, and the pin would cost the text it names;
- the entry has a header to pin.

With a header taller than one row, the pin appears as soon as its first row
scrolls off, covering a continuation row of the command: the top row always
names the cell, and ← brings the whole header back.

## The map

`EntryMap` holds, per entry, the row it opens on (`starts`, ascending — what
←/→ step between), the row it ends on, and its pin. The pins live in a
`CachedLines` of their own, the transcript rows' compact storage
(`docs/tool-view-performance.md`), so the map of a long session costs about
its headers' text — retaining a `Line` of owned spans per entry would have
cost several times that, in a cache that stays resident with the overlay
closed (`docs/memory.md`).

`TranscriptCache` builds it the way it builds rows:

- **the frozen prefix is mapped once**, as each committed item is rendered;
- **the live tail is mapped per refresh**: the cache keeps an `EntryMark` of
  where the map stood at the end of the frozen prefix and rewinds to it
  before mapping the new tail.

One case crosses that seam. A running `!` command's header is a committed
history item while its output is the live tail, and the two are one entry —
so the tail **carries on** the last frozen entry (an `EntryDraft` that
`continues`), and the mark remembers that entry's frozen end so a rewind
gives it back. When the cell settles, the output is committed as the item
after the header and extends the same entry for good.

`TranscriptPage` is the page as a value — its rows and its map — for the
agent view's fresh build (`agent_transcript_page`) and for a from-scratch
build of the main one (`transcript_page`, a fresh cache refreshed once, so
the cached and from-scratch pages share one code path). `render_tool_view`
takes a page; the cache paints its own compact rows through the same window
painter, so both pin and count alike.

## The keys

The key records only the direction (`App::tool_jump`, an `EntryJump` — the
Ctrl+D view's type): where the neighbouring entry starts is a fact about the
page as built — its width, its wrapping — so the draw resolves it against
the rows it is about to paint (`App::resolve_tool_jump`, before
`settle_tool_scroll`). Both pagers land a step by one rule
(`app::views::step_to_entry`): the window's top row is the scroll offset, or
the page's end while it tail-follows, so a transcript that grew under the
overlay is stepped from its new bottom.

In a **backtrack preview** ←/→ already mean "the previous / next user
message" (`docs/backtrack.md`), and they keep that meaning: the preview's key
arms take them first, the hint row above the preview's own drops
`←/→ prev/next entry`, and beginning a preview drops a step still waiting
for its draw, which would otherwise move the page out from under the
highlight. A close drops a pending step too.

## What guards it

- `app::tests::views` — the step: queued by ←/→, resolved against the entry
  rows, measured from the end while tail-following, clamped at both edges,
  never queued in a preview, never surviving a close.
- `ui::tests::tool` — `tool_header_pin`: equal to the header row when it fits
  one, cut with `…)` at the width, a script's first line, the commit message,
  the bullet's status colour, the ask headline, never past the width.
- `ui::tests::transcript` — the entry map for every item kind; the pin on,
  before and after a cell's edges; a body too short to pin; the `!` cell as
  one entry, running and settled; the live tail; the counted rule; the hint
  row in and out of a preview; the agent view's title and pins; and
  `the_cached_entry_map_and_pins_match_a_fresh_build_through_a_session`,
  which paints the cache and a from-scratch page at every scroll offset
  through a whole session — a reply streaming, a call running and resolving,
  a `!` command running and settling, a backtrack highlight, a resume.
- `scripts/smoke.sh` Phase 157 — the real binary on a resumed session with
  two tall `bash` cells and a live `!seq 1 50`: the pin on open, ←/→ entry
  by entry, a wide command pinned in one row, the counted rule, the hints,
  and the return to an intact composer.
