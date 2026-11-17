# Input latency under load

Date: 2026-11-17

## The question

The composer is the one part of the screen that must never wait: a key
typed while a reply streams has to appear as fast as one typed at rest. The
report was to check exactly that — the textarea's latency while the TUI is
busy — stress it, and fix what makes it slow.

What can make it slow follows from the loop's shape (`docs/async-rewrite.md`).
One thread reads the keys **and** applies every streamed event **and** draws
every frame, so a key's echo waits for

1. whatever that thread is already doing — applying a reply event, a draw, the
   loop-bottom bookkeeping (`Session::after_iteration`);
2. the next frame slot: frames are coalesced and held at least
   `frame::MIN_FRAME_INTERVAL` (8.3 ms, 120 fps) apart, so a key arriving
   just after a frame waits up to that long;
3. the draw itself — building the live region and writing the cells that
   changed.

The first and third grow with anything a frame does in proportion to what
has **accumulated**: the conversation, a reply, a command's output, a
thought. At rest none of that moves, so latency at rest says nothing; the
question can only be answered under load, and after the load has run for a
while.

## The harness — `scripts/input_latency.py`

A standard-library Python script that measures the real binary end to end:

- It starts the app on a **raw pty** of its own size (120×40 by default) and
  answers the startup cursor query itself (`term::query` waits on it), so
  nothing sits between the app's writes and the measurement — no tmux, no
  terminal emulator.
- It types **unique marker characters** into the composer one at a time,
  50 ms apart — Cyrillic and Armenian letters no demo reply prints — and
  times each from the write to the moment its bytes first appear in what
  the app paints. A marker that never appears is counted as lost.
- It reports the median, p90, p99, worst and mean echo, and the CPU the app
  used during the typing window (`/proc/{pid}/stat`).
- The **load** is chosen with `--load`: `idle`; `dummy`, the offline
  backend's markdown tour (`docs/slow-stream.md`); or one of five shapes
  served by a **stand-in provider** on the loopback — an OpenAI-compatible
  SSE server inside the script, configured through a stand-alone
  `ALTER_ZERO_PROVIDERS_FILE`, so the real backend path (the request, the
  SSE parse, the agent thread) streams it:
  - `text` — a long markdown reply with prose, code fences and tables;
  - `think` — reasoning deltas, one long paragraph of thought;
  - `longline` — a reply that is one huge line of prose;
  - `bash` — a `bash` call (`--command`, `seq 1 5000000` by default) run by
    the real executor in a pty of its own, then a short answer;
  - `write` — a `write` call whose content streams in (`docs/write-streaming.md`).

  `--tps` sets the stand-in's pace in pieces a second (four characters a
  piece; 1000 by default, a fast hosted model) and `--lead` how long the load
  runs before typing starts — the costs that grow with what has accumulated
  only show after a while.
- `--overlay` measures the Ctrl+O transcript instead of the composer (below),
  and `--recall HISTORY` starts from an input-history file's newest entry
  recalled into the composer with ↑, the way a long message sent earlier
  comes back to be edited.
- `--perf FILE` records a `perf` profile of the typing window
  (`perf report -i FILE --no-children --sort pid,sym` splits it by thread).
- The environment is the smoke suite's (`scripts/smoke/lib.sh`): a throwaway
  config home, sessions and skills dirs, telemetry and the update check off,
  `master` permission mode so nothing asks.

It is a probe, not a gate: wall-clock latency on a shared CI runner measures
the runner. What it finds is pinned by unit tests that count the work a frame
does, with a generous wall-clock gate beside them.

```bash
cargo build && scripts/input_latency.py --load think --lead 20
cargo build --release && scripts/input_latency.py --bin target/release/alter-zero --load bash \
  --command "yes 'a line long enough to wrap at eighty columns, printed as fast as it can' | head -n 3000000" --lead 3
```

## What it found

A release build on a 4-core VM, 120×40, 100 keys 50 ms apart; the stand-in
loads at 1000 pieces a second. Milliseconds from a key's write to its echo.

| Load | Median | p90 | p99 | Worst | CPU |
| --- | ---: | ---: | ---: | ---: | ---: |
| idle | 1.7 | 2.0 | 3.3 | 3.7 | 1% |
| `dummy` — the markdown tour, 10 ms a piece | 4.4 | 7.5 | 8.7 | 18.7 | 3% |
| `text` — 20 s into a long reply | 5.1 | 7.6 | 8.4 | 8.7 | 20% |
| `write` — 3 s into a streamed write | 4.8 | 8.7 | 10.0 | 11.2 | 24% |
| `longline` — 20 s into one huge line | 8.0 | 11.2 | 12.9 | 13.0 | 53% |
| `think` — 20 s into one long paragraph | **23.8** | 33.8 | 55.5 | **60.6** | 103% |
| `bash` — a command flooding long lines | **124.1** | 168.5 | 227.5 | **244.8** | 203% |

Streaming a reply — the case the report was about — holds: the echo stays
inside a frame and a half, and what it waits on is the frame slot (row 2).
A long conversation behind it changes nothing, nor does a long draft in the
composer (on the debug build, a 400-turn rollout resumed with `--resume`
measured the same as a fresh session, and a 4,000-character draft added half
a millisecond at rest). The textarea re-wraps the whole draft on an edit, so
the one draft that costs is a long message recalled to be edited: a
143 KB message brought back with ↑ adds about 1.3 ms to each key (release
build), which is left alone.

Two loads do not hold, and they have one shape: **work per frame in
proportion to what has accumulated**, on the thread that echoes keys. Both
get worse the longer they run.

- **A command flooding output.** The running command's cell measured every
  line the command had printed, on every build — several builds a frame — to
  show its last four rows and count the ones above them. A profile of the
  typing window puts the loop thread's time almost entirely in
  `WrapMode::rows` and the grapheme iterator under it. The second busy core is
  the pty monitor thread folding the flood, which the loop never waits on.
  Fixed by counting each line once, as it settles — `docs/tool-streaming.md`
  *A flood costs what it adds*.
- **A model thinking in one long paragraph.** The live thinking block wrapped
  the newest paragraph whole on every build, to keep three rows of it.
  The profile: `live_reasoning_lines` → `WrapMode::scan_hanging`.
  Fixed by keeping the rows a later delta cannot change —
  `docs/thinking-stream.md` *A long thought costs what it adds*.

### Keys skip the frame floor

With those costs gone, what a stream still added to a key's echo was the
frame slot (item 2 above). Frames are held at least `MIN_FRAME_INTERVAL`
apart so a stream's events — a reply's chunks, a command's output, the
status line's 32 ms animation — coalesce into one draw a slot, and a key that
landed just after a frame waited for the next one: a median of 4.4 ms
streaming the dummy's tour against 1.7 ms at rest, the difference spread
evenly over a slot (p90 7.5, p99 8.7).

A key is not one of many events to coalesce: a person types a few dozen a
second at most. So a key's and a paste's frame request is an **input**
request (`FrameRequester::schedule_input_frame`), which
`FrameRateLimiter::deadline` lets through when asked, while every other
request still waits for its slot. The frame a key draws counts as the last
one, so the stream's next frame is held a slot past it, and typing adds at
most its own rate to the frame rate. The paste-burst's relaxed frames are
untouched, so a fast run of characters still coalesces.

On the debug build a key typed while the dummy's tour streams now echoes in a
**median of 1.6 ms and a worst of 4.3 ms**, and during a long reply at 1000
pieces a second in **1.2 ms and 2.1 ms** — as fast as at rest.
`an_input_request_skips_the_frame_floor` pins the rule.

### Under the Ctrl+O transcript

`--overlay` measures the pager instead of the composer: it opens Ctrl+O once
the load has run, then presses **Home** and times it until a word only the
first message carries paints, presses **End** to follow the load again, and
repeats. The same release build, same loads:

| Load | Median | p90 | p99 | Worst | CPU |
| --- | ---: | ---: | ---: | ---: | ---: |
| `text` — 20 s into a long reply | **120.9** | 146.6 | 153.7 | **153.7** | 109% |
| `think` — 20 s into one long paragraph | 8.2 | 10.8 | 11.5 | 11.5 | 59% |
| `bash` — a command flooding long lines | 2.4 | 4.3 | 8.7 | 8.7 | 111% |

A long reply streaming under the pager re-rendered the whole reply — every
line through the markdown renderer and the highlighter — on each refresh.
Fixed by keeping the reply's final rows between refreshes —
`docs/tool-view-performance.md` *A streaming reply under the pager*.

## After

The same survey on a release build of the fixes, same machine, same loads
(before → after; milliseconds, then CPU):

| Load | Median | p99 | Worst | CPU |
| --- | ---: | ---: | ---: | ---: |
| idle | 1.7 → 1.5 | 3.3 → 2.3 | 3.7 → 4.8 | 1% → 0% |
| `dummy` — the markdown tour | 4.4 → 1.5 | 8.7 → 2.0 | 18.7 → 2.0 | 3% → 3% |
| `text` — 20 s into a long reply | 5.1 → 1.1 | 8.4 → 1.8 | 8.7 → 1.8 | 20% → 17% |
| `write` — a streamed write | 4.8 → 2.1 | 10.0 → 4.2 | 11.2 → 4.5 | 24% → 20% |
| `longline` — one huge line | 8.0 → 4.2 | 12.9 → 7.2 | 13.0 → 7.3 | 53% → 49% |
| `think` — one long paragraph | **23.8 → 1.4** | 55.5 → 2.1 | 60.6 → 2.3 | 103% → 14% |
| `bash` — a flooding command | **124.1 → 2.4** | 227.5 → 3.8 | 244.8 → 5.4 | 203% → 112% |
| Ctrl+O on `text` | **120.9 → 1.8** | 153.7 → 2.5 | 153.7 → 2.5 | 109% → 18% |
| Ctrl+O on `think` | 8.2 → 4.2 | 11.5 → 8.8 | 11.5 → 8.8 | 59% → 49% |
| Ctrl+O on `bash` | 2.4 → 2.4 | 8.7 → 11.2 | 8.7 → 11.2 | 111% → 111% |

A key now echoes in about the same time whatever is streaming, and the
loads that grew with what they had accumulated no longer grow. The CPU left
under the flood is the pty monitor thread's, below.

## What is left, and why

- **One huge line of prose** (`longline`) costs its length per frame while
  it streams: the strip's preview renders the whole trailing line, since an
  emphasis marker arriving later restyles text already wrapped. That is a
  known linear bound, pinned by
  `the_strip_redraw_stays_inside_a_frame_on_a_huge_prose_line` rather than
  engineered away (`docs/long-lines.md`); twenty seconds of it kept the echo
  inside 13 ms.
- **An open thought under Ctrl+O** is wrapped whole per refresh
  (`reasoning_live_full_lines`), 8 ms at the median and half a core at a
  thousand pieces a second; the pager has no row budget, so all of it is
  shown, and it is not the first cell of the tail, where the reply's kept
  rows live.
- **The pty monitor thread** keeps a core busy folding a command that floods
  output, off the loop, which never waits on it.
- **A long draft** re-wraps on every edit — 1.3 ms a key for a 143 KB
  message recalled with ↑.

