# The banner mascot's motion

The startup banner's mascot (`docs/header.md`, `docs/mascot.md`) is alive
while there is nothing else to look at: from launch until the conversation
holds its first cell it hops, dances, twirls, peeks out to one side, waves,
taps its feet, winks, squints, glances about, dozes off and starts awake —
a ripple of light or a rainbow crossing it now and then — a different thing
every few seconds, and the moment you start typing it notices you. Left
alone for three minutes it falls asleep, and a key wakes it. The moment a
message is sent it settles into its resting art for good, because from then
on it is scrollback.

```
 ▙▄▙▄▟▄▟        ▙▙▙▄▟▟▟       ▐▄▟▄▄▙▄▌        ▗ ▗  ▖ ▖       ▖ ▖ ▗ ▗
▝▜▄███▄▛▘      ▝▜▄███▄▛▘      ▀▙███▙█▀        ▟▛▜██▛▜▙      ▗███████▖
  ▘▘ ▝▝          ▘▘ ▝▝         ▝▝  ▘▘          ▜▜▀▀▛▛        ▝▛▛▀▜▜▘
   rest        frill flared    peeking       dance step     glad bounce
```

## A pose is a body with eyes

`app::MascotPose` is what a mascot looks like at one instant, and it has two
layers:

- a **body** — one frame of art, the resting art's shape exactly: its row
  count, never wider than its widest row, single-width glyphs only. That is
  what lets a pose be drawn *in the resting art's place* — the metadata
  column beside it never moves (`ui::header`), and the tests hold every
  still of every gesture and trick to it;
- the **eyes** laid over it, each in one of six states.

**Eyes are holes** — half a cell of background punched in a solid face — so
an eye's states are the block glyphs that reshape the hole, and they are the
same for every mascot whose eye sits in the same half of its cell:

| state  | upper-half eye (`▄`: crest, bloom, twin, the gem's facet) | lower-half eye (`▀`: sprout, skiter) |
| ------ | --------------------------------------------------------- | ------------------------------------ |
| open   | `▄`                                                       | `▀`                                  |
| lidded | `▆`                                                       | — (no glyph: it closes in one cut)   |
| shut   | `█`                                                       | `█`                                  |
| left   | `▟`                                                       | `▜`                                  |
| right  | `▙`                                                       | `▛`                                  |
| wide   | `▂`                                                       | `▔`                                  |

That is why **one** choreography of blinks, winks, glances and squints
serves all six mascots (`Mascot::look_stills`, `Eye::glyph`), and each
mascot's own tables hold only what its body does. There is no looking up or
down: an eye is enclosed by the half of its own cell it does not fill, and a
hole moved to the other half opens onto the gap between the feet (or the
sky) and stops being an eye — the frames were drawn, looked at, and thrown
away. A lower-half eye has no lid, so the sprout and the skitterer neither
squint nor look puzzled.

A frame that moves the **whole creature** is the resting art's half cells,
each moved one over: every glyph in the catalog is a quadrant block, so a
half-cell shift folds back into quadrant blocks exactly. One choreography of
these serves every mascot too (`Mascot::whole_body_stills`), drawn in each
one's own `Body` — the poses its art has room for:

| pose         | what it is                                       | used by        |
| ------------ | ------------------------------------------------ | -------------- |
| `low_shut`   | half a row lower, the eyes squeezed shut         | `HappyHop`     |
| `leant`      | half a column to each side                       | `Wiggle`       |
| `peeking`    | leant, and looking the same way                  | `Peek`         |
| `dipped`     | half a row lower and half a column to each side  | `Dance`        |
| `foot_up`    | the outer foot on each side lifted (not a shift) | `Tap`          |
| `turned`     | squeezed toward its middle: three-quarters on, nearly side-on (not a shift) | `Twirl` |

A **twirl** is the flip a paper puppet makes: the art squeezed toward its
middle — its spikes, ears, eyes and feet all kept, closer together — to
two-thirds its width, to a third, and edge-on, where every mascot is the
same one-cell sliver (`EDGE_ON`); then back the way it went. Its top and its
feet stay where they stand, and its eyes stay on its face until it is
edge-on.

The bloom fills its block from edge to edge, so it has no room to lean; the
sprout stands on the block's floor, so it has no room to drop — it neither
hops nor bounces (it once sprang *up*, cutting off its own leaf's tip; that
frame is gone). The gem has no eyes to shut or look with and no feet, and
its flourish is already a spin, so it has no second twirl. The
tests decode every whole-body still to half cells and find the shift that
makes it the resting art again (`shift_of`), so a hand-typed frame cannot
drift from it.

Light moves no glyph. A **glint** is a band of the theme's brightest ink
three cells wide — full under its centre, half as strong a column off — that
**leans a column a row**, like a `/`, and crosses the art one column a still.
The lean is what makes it read as light glancing off the mascot rather than a
bar wiping across it. It lights ink only, never a blank cell, and its stills
run from the first position that lights a glyph to the last, so no still is
a frame drawn for nothing. A **glow** lights every glyph alike — swelling to
60% and fading the way it came, or flashing to full strength, which is how
the gem catches the light. `MascotPose::light(col, row)` is both — the
stronger of the two — and how a lit glyph is coloured is the renderer's:
lifted off the banner gradient toward `shimmer_highlight()`, the status
verb's own crest, so under the `ansi` theme, whose colours the terminal
owns, a cell steps to the highlight whole instead of mixing (a glow shows
there as one flash at its peak). A **ripple** is a ring of the same light
about the block's middle, a column further out a still — full on the ring,
half a column off it, the glint's own steps — and as round on screen as
cells allow: a row counts for two columns, a cell being twice as tall as it
is wide.

A **rainbow band** is the one light that is colour: the glint's leaning
sweep, nine columns wide, washing each glyph under it in a hue instead of
lifting it toward white. `MascotPose::hue(col, row)` says where along the
spectrum a glyph is and how strongly it shows (whole across the band, half
on its outermost column), and the renderer maps that onto
`mascot_prism_color` — the **active theme's own six hues** in the order a
rainbow has them: its error red, warning amber and success green, the two
ends of the banner gradient, and the thinking purple. So the rainbow follows
`/theme` like everything else, centred on the block the whole mascot wears
the spectrum for an instant, and under `ansi` it steps through the
terminal's own six colours instead of mixing. A rotating beam and a glitter
of random cells were drawn too, and thrown away: at nine cells by three
they are noise.

**Sparks** are the one exception to block glyphs: the gem's twinkles draw
`·`, `✢` and `✶` — the `sparkle` spinner's own glyphs (`docs/spinner.md`),
single-width — and only in a corner the stone leaves bare. No other mascot
sparkles.

## What a mascot does

`app::Gesture` names the moves. The first ten are **looks** — the eyes and
nothing else (a doze alone sags the body as it nods off) — and the rest are
**moves** of the body or of the light on it. A sided gesture carries its
`Side`; every mascot is the same either side of its middle, so the other
side is the same stills in a mirror (`Gesture::mirrored`).

| gesture          | what it is                                                          |
| ---------------- | ------------------------------------------------------------------- |
| `Blink`          | the eyes close and open — through a lid where the glyphs allow one   |
| `Wink(side)`     | one eye closes and is held shut a moment                             |
| `Glance(side)`   | the eyes look one way, then the other                                |
| `Look(side)`     | the eyes turn one way and stay there: something has its interest     |
| `Dart(side)`     | the eyes flick from side to side, twice                              |
| `Cross`          | the eyes cross                                                       |
| `Widen`          | the eyes go wide                                                     |
| `Squint`         | the eyes narrow and stay narrowed                                    |
| `Huh(side)`      | a puzzled look: one eye wide, the other narrowed                     |
| `Doze`           | it sags, sleeps a second, and starts awake wide-eyed                 |
| `Signature`      | the move the mascot's description names                              |
| `Flourish(side)` | a second move of the mascot's own                                    |
| `Hop`            | the whole mascot bobs half a cell and back                           |
| `HappyHop`       | three quick bounces with its eyes squeezed shut                      |
| `Wiggle(side)`   | the whole mascot leans one way, then the other, twice                |
| `Peek(side)`     | it looks one way, leans out after its eyes, and comes back           |
| `Dance(side)`    | it dips to one side, stands, dips to the other, and again            |
| `Twirl`          | it turns about on the spot: narrower, edge-on, and round again       |
| `Wave(side)`     | a hello with an arm — or both, or the claws                          |
| `Cheer`          | a hop with the arms thrown up at the top of it                       |
| `Patter`         | the feet patter on the spot, two at a time                           |
| `Tap(side)`      | the outer foot on one side taps, then the other's, and again         |
| `Glow`           | the whole mascot swells with light and fades (colour only)           |
| `Ripple`         | a ring of light spreads from its middle to its edges (colour only)   |
| `Prism(side)`    | a slanted band of every hue the theme has crosses it (colour only)   |
| `Glint(side)`    | a slanted band of light crosses the art (colour only)                |

Every mascot has a signature and a flourish of its own, and the light. Not
every one has a body for the rest: `Mascot::stills(gesture)` answers with no
stills for a move its body cannot make, and no act of a mascot asks for one:

| mascot   | signature                             | flourish                          | hop            | bounce · wiggle · peek · dance · tap · twirl | wave       | cheer         | dozing           |
| -------- | ------------------------------------- | --------------------------------- | -------------- | -------------------------------------------- | ---------- | ------------- | ---------------- |
| `crest`  | ruffles its frill and flares it wide  | a ripple along the frill and back | down           | all six                                      | one arm    | both arms up  | frill half down  |
| `bloom`  | swells                                | its head wobbles                  | down           | bounce, tap, twirl                           | flaps both | both arms up  | head to one side |
| `sprout` | its leaf sways                        | unfurls two leaves                | —              | wiggle, peek, twirl                          | one arm    | arms, rooted  | leaf bent        |
| `twin`   | flicks one ear down, then the other   | splays both ears                  | down           | all six                                      | —          | ears splayed  | one ear flat     |
| `skiter` | its legs skitter side to side         | scuttles half a cell each way     | down           | bounce, peek, dance, twirl                   | both claws | claws up      | as it stands     |
| `gem`    | catches the light: two flashes        | spins, edge-on and back           | floats, slowly | wiggle, dance                                | —          | —             | —                |

The gem has no eyes; its one centre facet stands in for one. Its `Blink` is
the facet closing, its `Glance` the facet sliding half a cell at a time to a
whole cell each way and back — the gem turning in the light — its `Dart` the
facet narrowing from side to side, its `Widen` the facet opening, its
`Squint` the facet lidded, and it neither winks, crosses, looks puzzled nor
dozes. Its signature is the one that moves no glyph: what a cut gem does is
catch the light.

## Tricks

A move only one body makes is a **trick** (`Trick`): its frames as written,
and the same move the other way round — its mirror image, or the same frames
for a move with no side. An act plays one with `Beat::Trick`, and it is
flipped with the rest of the act. Every trick is one mascot's own (no two
share one, and each is in its mascot's acts):

| mascot   | tricks                                                                                       |
| -------- | -------------------------------------------------------------------------------------------- |
| `crest`  | **duck** — the frill flat a moment, then popped up flared                                    |
| `bloom`  | **seesaw** — one arm down as the other goes up · **shy** — both arms tucked in · **flutter** |
| `sprout` | **leaf** — a leaf opens at the stem's tip · **grow** — a bud, then a leaf                    |
| `twin`   | **ear wiggle** — out and in · **ear sway** — both one way, then the other · **droop**        |
| `skiter` | **leg wave** — one leg lifted at a time, down the row · **stretch** — tucked, then splayed   |
| `gem`    | **twinkle** up, down or both · **sparkle round** all four corners · **rock** · **pulse**      |

## Acts

What the schedule plays is not a gesture but an **act**: a gesture, a trick,
or a short phrase of them with rests between (`Beat::Do`, `Beat::Trick`,
`Beat::Rest`). A phrase is what makes a move read as a creature rather than
a clip — it waves and then winks, it starts awake and blinks the sleep out
of its eyes.

Each mascot has two lists of acts (`Mascot::moves`, `Mascot::looks`):

- its **moves** — `Signature` · `Flourish` · its tricks · `Hop, Hop` ·
  `HappyHop` · `Cheer, Blink` · `Wave, Wink` (or `Wave, Blink` where both
  arms wave) · `Patter` · `Tap` · `Wiggle` · `Peek` · `Dance` ·
  `Twirl, Cross, Blink` (round it goes, and its eyes cross — dizzy — until
  it blinks them straight) · `Glow` · `Ripple` · `Prism` · `Glint`, less
  whatever its body cannot make — fourteen to eighteen each;
- its **looks** — `Blink` · `Glance` · `Look` · `Wink` · `Dart` ·
  `Cross, Blink` · `Widen, Blink` · `Squint` · `Huh` ·
  `Doze, Blink, Blink` — eight for the lidless sprout and skitterer, and six
  for the gem (`Blink` · `Glance` · `Dart` · `Widen` · `Squint` · its
  facet's pulse).

**A blink is punctuation.** Exactly one look is a bare blink; the rest of a
mascot's blinking closes some other act. The first version of this feature
played a blink in two bars out of three, and what it looked like was a
mascot that only ever blinks; `a_bare_blink_is_a_small_share_of_what_a_mascot_does`
holds a blink-only bar to one in eight.

**A doze comes late.** It is the last of its looks and the **late** one
(`Mascot::late`): the first deal of looks leaves it out, so a mascot never
nods off within a minute of saying hello — it dozes once it has idled a
while, and from then on as often as anything else.

## When it moves

Motion is a pure function of **how long the banner has been up** and a
per-session seed: `app::mascot_motion(mascot, seed, elapsed)` answers with
the pose to draw and how long it holds. No state advances; the same inputs
give the same pose, which is what makes it testable and what lets the
`/mascot` picker run a second, independent clock through the same function.

Time is cut into **bars** of `MOTION_BAR` (4.0 s). Each bar plays one act,
starting somewhere in the bar's middle and over well before the bar is:

- **Bar 0 is the greeting**: 0.7 s after the banner appears, a glint crosses
  the mascot, it makes its signature move, and it blinks. About two seconds
  of motion at launch, the same on every seed, then calm.
- **Every later bar** plays the next act, **a move and a look by turns** —
  a move first — so no stretch of an idle banner is all eyes, and no bar
  plays what the one before it did.
- Each kind is **dealt like a deck** (`dealt`): every cycle through a list
  is a fresh shuffle that plays each act once, so a mascot goes through
  everything it can do before any of it comes round again — half a minute
  of idling is seven different acts. No act plays twice in a row, even
  across the join between two cycles: a cycle never opens on the act the
  last one closed on — the first act it may open on is brought forward
  instead. The first cycle joins onto the **greeting** the same way: the
  signature leads the moves and the glint closes them, the bare blink leads
  the looks, and the first cycle opens on none of the three (`greeted`), so
  what follows the greeting is always something it has not just shown. The
  first cycle of looks also leaves out the late doze (above).
- A sided gesture or trick is played **either way round**, on a coin flipped
  for the bar: which eye winks, which way it glances first, which way it
  dances.
- The act **starts** 0.7–2.0 s into its bar, hashed from the seed and the
  bar's index — never a metronome — or sooner for a long act, which is
  scattered over what it leaves of the bar: the bar's last 0.7 s are always
  at rest, so consecutive acts begin 2.7–5.3 s apart and never run together.

A bar begins and ends at rest, and a pose's `holds` runs to the **next pose
that differs**, across a bar boundary if need be. So the boundary can sleep
exactly that long: an idle banner costs one frame per pose change and
nothing at all between acts — no 32 ms chain, no bytes on the wire, the
cursor left alone. (The status line's chain is the wrong tool here: every
frame hides and re-seats the cursor, which is fine under a streaming turn
and a visible shimmer on an idle screen — `docs/copilot.md` learned that on
the device page.)

`elapsed` counts from an **epoch latched on the first frame** after the
banner appears (`App::set_pulse`), not from process start — the checkpoint
snapshot can hold the first frame for seconds, and the greeting must not
have played to nobody. `/clear` clears the epoch, so the fresh banner greets
again, and so does choosing a mascot in the `/mascot` picker: the new one
says hello in the banner straight away.

## When it notices you

The first frame that finds text in a composer the last frame found empty is
the moment the mascot **notices** you (`App::latch_mascot_clocks`): it drops
whatever it was doing and reacts — its eyes go wide, then it is glad: a
happy hop (the sprout, with no room to hop, throws its arms up; the gem
sparkles in all four corners), about a second in all (`Mascot::notice`).
Then it rests until the next bar boundary and takes its schedule up again
there, the bars in between unplayed, so its next act still starts in a
bar's middle rather than on the reaction's heels.

`app::mascot_motion_attended(mascot, seed, elapsed, attention)` is that
timeline, as pure as the other — `MascotAttention { noticed, stirred,
patience }` being what the mascot knows of the user: before `noticed` its
schedule is untouched, holds stay exact across both joins, and from the bar
it resumes on it is on its schedule again (`mascot_motion` is the same
function with nobody at the keyboard). It notices once per beginning —
typing on is not noticing again, and neither is emptying the composer and
typing while it is still reacting — but a composer emptied and filled again
later is a fresh start, and gets a fresh look; and any touch at all notices
when it finds the mascot asleep (below).

## When it sleeps

A mascot nobody rouses stays awake `MOTION_SLEEP_AFTER` — three minutes —
and then, at the next bar boundary, it **falls asleep**: it nods off (a lid
drooping, or for the lidless a sag) and from then on only breathes, two
poses by turns with its eyes shut in both, 2.4 s out and 1.6 s in
(`Mascot::slumber`):

| mascot   | breath out                  | breath in            |
| -------- | --------------------------- | -------------------- |
| `crest`  | its frill half down         | its frill up         |
| `bloom`  | its head as it rests        | its head swollen     |
| `sprout` | its leaf drooped            | its leaf up          |
| `twin`   | its ears half folded        | its ears up          |
| `skiter` | sunk onto its legs          | standing             |
| `gem`    | dark                        | a faint glow         |

What rouses it is its launch, the bar it resumes on after a notice, and
every **touch of the composer** — a character typed or deleted, the caret
moved (`MascotAttention::stirred`; `App::latch_mascot_clocks` tells a touch
from the composer's length and caret, so no copy of the draft is kept). So
it sleeps when *you* have gone quiet, never over someone still typing. A
touch while it sleeps **wakes** it: that is a notice like any other — its
eyes fly open, it is glad, and it is awake three minutes more.

Sleep is also the banner at its cheapest. Awake, an idle banner draws a
dozen frames in six seconds; asleep, three — a frame every couple of
seconds on a terminal left open all afternoon. `ALTER_ZERO_MASCOT_SLEEP_SECS`
sets the patience for a run (`app::mascot_patience`: whole seconds, `0` for
a mascot that never sleeps), which is how the smoke suite watches it drop
off and wake in seconds rather than minutes.

## When it does not

`App::banner_in_motion` is the one predicate:

- the **Mascot animation** setting is on (below);
- the conversation is **empty** — `history` holds no cell. Chrome committed
  under the banner (the telemetry and update cards, a startup notice) is not
  a cell, so a first launch still gets its greeting;
- the screen shows the main conversation — not an agent session view, whose
  transcript the banner merely tops.

A `--continue`/`--resume` launch therefore never animates, `/clear` starts
it again, and an interrupt that undoes the first message resumes it.

## Where it is painted

The banner is not in the live region. It is committed above it like any
other row (`docs/header.md`), and until the first cell lands it is still
**on the screen**, at a row the viewport can know. So the motion is painted
there, in place, by the one component that already owns every cell write:

- `InlineViewport::insert_banner` queues the banner like `insert_before`
  and remembers which queued rows are it; `reflow` is told how many rows at
  the head of its tail are the banner. When either is written, the viewport
  **seats** the banner: its top row, and the rows as committed (at rest).
- The seat is carried through every scroll (`scroll_up`, the one place the
  screen moves) and dropped the moment any of its rows leaves the top of the
  screen, on a resize (the emulator reflowed the screen; the purge rebuild
  that follows reseats it), and on the purge itself.
- `draw` takes the banner's rows for this frame — `ui::banner_motion_lines`,
  `None` when it is not in motion — and paints them over the seat **inside
  the frame's synchronized update**, diffed against what is on screen, so a
  blink writes two cells and an unchanged banner writes nothing.

Two rules keep scrollback honest:

1. **At rest while the screen moves.** `scroll_up` paints the resting art
   before it scrolls a posed banner, whatever the clock says, so a row that
   reaches the terminal's scrollback is never mid-blink; the frame then
   paints its pose back over the carried seat once its scrolls are done, all
   inside the one synchronized update — so a notice card committed under a
   dozing mascot does not wake it. The first cell's own frame hands the
   viewport no pose, which is how the banner settles before it becomes
   history.
2. **At rest on the way out.** `restore` settles the seat before it hands
   the terminal back, so quitting during a blink leaves the resting art.

Nothing else about the banner changes: it is still chrome outside
`history`, still re-emitted at rest atop every purge rebuild, and the
Ctrl+O transcript and `/export` still open with the resting art — they are
records, and a record does not blink.

## The `/mascot` picker

The picker's preview *is* the banner (`docs/mascot.md`), so it moves too —
and the moment a mascot is highlighted it plays its greeting from the top,
which makes the page a showcase: ↓ onto `skiter` and its legs skitter, stay
on it and it goes on through its moves and its looks. The preview's clock is
its own (`MascotPicker::shown_at`, latched on the first frame after the
highlight lands, cleared whenever the highlight moves), so it never depends
on how long the session has been running. Typing in its search field is not
typing in the composer: the preview never notices it, and one left on a
single mascot for the session's patience falls asleep like any other.

A page that ticks between keystrokes must not sign its flow on its rows
(`docs/view-flow.md`): the picker signs its selection and query instead,
the `/spinner` picker's rule, so a frame never churns a purge rebuild.

## The setting

**Mascot animation** in `/settings` (`docs/settings.md`), on by default and
saved per directory like its neighbours. Off, the banner and the picker's
preview are still. `ALTER_ZERO_MASCOT_ANIMATION` seeds it for a run, the
`ALTER_ZERO_TOOLS` grammar; the smoke suite exports it `0`, since a hundred
phases read the banner's art off the screen and a blink between two
captures is a failure that says nothing about the app.

## API

- `app::mascot_motion(mascot, seed, elapsed) -> MascotMotion { pose, holds }`
  — the timeline with nobody at the keyboard; `MOTION_BAR`,
  `MOTION_GREETING_DELAY`, `MOTION_ACT_EARLIEST`/`MOTION_ACT_LATEST` and
  `MOTION_SLEEP_AFTER` are its measures.
  `app::mascot_motion_attended(mascot, seed, elapsed, attention)` — the same
  timeline for a `MascotAttention { noticed, stirred, patience }`;
  `app::mascot_patience` reads the run's patience.
- `app::MascotPose` — one instant: `MascotPose::rest`, `rows()` (the body
  with its eyes, as the rows to draw), `light(col, row)` (how strongly the
  pose's light falls on a glyph), `hue(col, row)` (where along the rainbow a
  band puts it, and how strongly) and the light itself: `glint`, `glow`,
  `ripple` and `prism`.
- `app::Gesture`, `app::Side`, `Gesture::mirrored`, `Gesture::ALL`, and
  `Mascot::stills(gesture) -> Vec<Still { pose, hold }>` — the stills
  (`app/mascot_motion.rs`: the eyes' one choreography, the whole body's one
  choreography over each mascot's `Body`, and each mascot's own frames
  written against the catalog's own resting rows, so a frame can only
  differ in the rows it redraws).
- Inside `app`: `Beat`, `GREETING`, `Mascot::moves`/`looks` (the acts),
  `Mascot::notice`, `Mascot::late`, `Mascot::slumber`, `Trick` and
  `Mascot::trick_stills` (the tricks, each a named `const`), `Kind` and
  `dealt(seed, kind, turn, count, late)` (which act a turn plays).
- `App::seed_mascot_motion`, `App::set_mascot_patience`,
  `App::banner_in_motion`, `App::banner_motion`,
  `App::mascot_preview_motion`; the clocks, the notice and every touch of
  the composer are latched in `App::set_pulse`.
- `ui::theme::mascot_prism_color(place)` — the rainbow, in the active
  theme's hues.
- `ui::banner_motion_lines(app, width)` — the banner in its current pose, or
  `None` when nothing moves (the narrow badge tier has no art to move);
  `ui::mascot_motion_due(app, width, banner_on_screen)` — how long until
  anything the motion draws changes, `None` under an overlay;
  `ui::header::banner_lines`, the one builder behind the committed banner,
  the moving one and the picker's preview.
- `InlineViewport::insert_banner`, `banner_on_screen`, the `banner` argument
  of `draw`, the `banner_rows` argument of `reflow`; the seat itself is
  `term.rs`'s private `BannerSeat`.

## Adding a move

A new look for every mascot is a list of eye states in
`Mascot::look_stills`; a new move of the whole body for every mascot is a
choreography in `Mascot::whole_body_stills` over a pose each `Body` either
has or leaves `None`; a move for one mascot is a table of frames beside its
others and an arm in `Mascot::body_frames`, or a `Trick`; a new light is a
field on `MascotPose` that `light` (white) or `hue` (colour) reads, swept by
`Mascot::sweep_stills` if it crosses the block. Any of them
becomes something the mascot *does* by being listed in an act
(`CREST_MOVES`, `LOOKS`, …), and the tests then hold it to the rules without
being told about it: the art block's shape, no still that repeats its
neighbour, a sided move mirrored, a whole-body move an exact half-cell
shift, the act fitting its bar. Draw the frames on the half-cell grid and
**look at them rendered** before typing them in — every frame here was, and
a third of the candidates did not survive it (a mouth, eyes looking down, a
sparkle of loose cells, a sprout hopping clean out of its own leaf, twirl
frames squeezed by rule rather than by hand, which lost the crest its frill
and every mascot its feet).

## Tests

- `app/tests/mascot_motion.rs` — the stills: every one keeps the art block's
  shape (a spark only in a cell the resting art leaves bare, and only on the
  gem) and none repeats its neighbour; a blink closes every eye and nothing
  else, through a lid where the glyphs allow one; a wink closes one; a glance
  looks one way then the other, left first when asked, and the gem's facet
  slides half a cell at a time; a look holds; a squint lids both eyes, a
  puzzled look one; darting eyes trade two looks; crossed eyes look at each
  other; wide eyes open the hole; a doze sags, sleeps a second and starts
  awake; every signature and every flourish is the mascot's own; every
  whole-body still is the resting art moved whole on the half-cell grid — a
  hop half a row down, a happy hop three bounces with the eyes shut, a wiggle,
  a peek that looks then leans, a dance's dips — and the skitterer's scuttle
  and the gem's rock with them; a twirl narrows about its own middle to one
  cell edge-on and comes back the way it went, as tall as it stands, its eyes
  on its face until it is edge-on, the same sliver for every mascot; a wave
  leaves the face alone; a cheer is a hop with the arms up, the sprout's its
  arms alone; pattering feet trade places, two a step, and a tap lifts the
  outer foot on each side in turn; every trick does what it is named for, is
  its mascot's own and is in its acts, and a sided one is mirrored; a sided
  gesture the other way is its mirror image; the glint's shape, the glow's
  swell, the gem's two flashes and its spin; a ripple starts in the very
  middle and reaches further every still, lighting ink only; a rainbow band
  tints every glyph whole as it passes and no still tints nothing, holds the
  spectrum in order across its width, leans like the glint, and from the right
  is the same sweep backwards; a mascot makes no move its body lacks (the room
  its art leaves, read off the art), and every one makes those its body has
  room for. The acts: plenty of each kind, none playing like another, one bare
  blink, every one fitting its bar, a look moving only the eyes and a move
  more, a twirl leaving it dizzy. The schedule: the greeting's order, the same
  on every seed; bars open and close at rest and acts are spaced 2.7–5.3 s
  apart and never keep time; a long act starts early enough to finish; a hold
  runs exactly to the next pose that differs, across a bar boundary; a deal
  plays every act once a cycle, never one twice in a row, afresh each cycle,
  never opens on what the greeting showed, and leaves the late act out of the
  first — so the doze waits more than half a minute, on the timeline too;
  moves and looks take turns and play what is dealt; a sided act plays both
  ways; a bare blink is a small share; half a minute shows seven different
  things. The notice: wide eyes then something glad, at once, then rest to the
  next bar and the schedule again, untouched before it, holds exact
  throughout. Sleep: left alone it nods off at the bar three minutes on and
  breathes, eyes shut, each mascot in its own way, in the art block's shape,
  holds exact across the join, a fraction of its waking frames; a touch of the
  composer keeps it awake three minutes more; typing wakes it with the notice
  and it sleeps again three minutes after; its patience can be set, and read
  from the environment. And the session: the epoch latch, `/clear`'s reset,
  the picker's own clock, the predicate's three conditions, typing noticed
  once as it begins and again only when it begins again, a new mascot
  greeting, the banner asleep when nobody types, woken by a key or a move of
  the caret but not by a key that leaves the composer alone, and kept awake by
  typing on.
- `ui/tests/header.rs` — the resting pose is the banner as committed; a pose
  swaps the art and nothing beside it; light lifts exactly the glyphs the pose
  lights — a glint's band, a glow's every glyph, a ripple's ring — and keeps
  to the terminal's colours under `ansi`; the rainbow runs through the theme's
  six hues, washes exactly the glyphs under the band, and under `ansi` wears
  only the terminal's own; `banner_motion_lines` is `None` once a cell lands,
  with the setting off, and in the badge tier; the committed banner and the
  transcript never move; when the next frame is due, and that a still banner
  asks for none.
- `ui/tests/mascot_view.rs` — the preview wears the highlighted mascot's
  motion, every mascot greets in it, the setting stills it, and the page holds
  its height through every pose.
- `term.rs` — the seat's bookkeeping, over a viewport that paints into
  nothing: seated only when wholly on screen, where the first frame wrote it;
  a pose painted over it and rest back without one; put at rest by a scroll
  and carried up; posed again in the same frame after a commit, a commit that
  scrolls, and a region that grows past the bottom; unseated by a scroll past
  the top, a resize, and a rebuild that outgrew the screen; reseated by a
  rebuild; settled on the way out.
- `scripts/smoke.sh` Phase 154 — a real terminal with the animation on: the
  art moves within the greeting; between acts not one frame is drawn; the bar
  after the greeting plays a move and the bar after that moves the eyes; a
  long idle draws a handful of frames, never a chain; typing into the empty
  composer makes the mascot notice at once; with its patience shortened it
  falls asleep, eyes shut through both halves of its breath, drawing a quarter
  of its waking frames, and a key wakes it; choosing a mascot in `/mascot`
  greets with it in the banner; the first message leaves the banner at rest,
  colours and all, in the frame that commits it, and it never moves again on
  screen or in scrollback; `/clear` greets again; a quit mid-glint leaves the
  resting art; the `/mascot` preview moves; and the env seed and the
  `/settings` row still it. Every other phase runs with the animation off.
