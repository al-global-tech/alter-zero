//! The banner mascot's **motion**: the stills each mascot can strike, the
//! acts that string them into a hop here and a wink there, the schedule that
//! deals those acts out, and the session state that decides whether the
//! banner moves at all. See `docs/mascot-motion.md`.
//!
//! Everything is a pure function of time. [`mascot_motion`] takes how long
//! the banner has been up and answers with the pose to draw and how long it
//! holds — no state advances, so the boundary can sleep for exactly that
//! hold (an idle banner costs one frame per pose change, nothing between
//! acts) and the `/mascot` picker can run a second clock through the same
//! function for its preview. [`mascot_motion_attended`] is that timeline
//! for a mascot with the user at the keyboard: it notices typing begin, and
//! left alone long enough it falls asleep until a key wakes it.
//!
//! A pose is drawn **in the resting art's place**: every still keeps the art
//! block's shape (the rest's row count, never wider than its widest row,
//! single-width block glyphs), which is why the metadata column beside the
//! mascot never moves. A pose is a **body** — a frame of art — with the
//! **eyes** laid over it. Eyes are holes, half a cell of background punched
//! in a solid face, so an eye's states are the block glyphs that reshape the
//! hole (`▄` open, `▆` half-lidded, `█` shut, `▟`/`▙` looking left/right,
//! `▂` wide): one choreography of blinks, winks and glances serves every
//! mascot, and each mascot's own tables hold only what its body does. A move
//! of the whole body — a bounce, a lean, a dance step — is the resting art
//! with every half cell moved together, which the quadrant glyphs draw
//! exactly; a move only one body makes is a [`Trick`].

use super::*;

/// One mascot's art block: one `&str` per row, drawn verbatim.
type Art = &'static [&'static str];

/// One bar of the schedule, in milliseconds — see [`MOTION_BAR`].
const BAR_MS: u64 = 4_000;

/// How far into bar 0 the greeting starts, in milliseconds.
const GREETING_MS: u64 = 700;

/// The earliest and latest an ordinary bar's act starts, in milliseconds.
const ACT_EARLIEST_MS: u64 = 700;
const ACT_LATEST_MS: u64 = 2_000;

/// How much of a bar's end is always at rest, in milliseconds: every act is
/// over by then, so the next bar's can never run into it.
const ACT_CLEAR_MS: u64 = 700;

/// The schedule's unit: each bar plays one act — a gesture, or a short run
/// of them — starting somewhere in its middle and over well before it ends,
/// so two acts never run into each other and never keep time.
pub const MOTION_BAR: Duration = Duration::from_millis(BAR_MS);

/// How long a banner that has just appeared rests before its mascot greets:
/// long enough to be seen at rest first, short enough to read as a reaction
/// to the launch.
pub const MOTION_GREETING_DELAY: Duration = Duration::from_millis(GREETING_MS);

/// How long a mascot stays awake with nobody rousing it — launching, typing
/// and moving the caret all do. Then it nods off at the next bar and sleeps,
/// a slow breath at a time, until the composer is touched again
/// ([`mascot_motion_attended`]).
pub const MOTION_SLEEP_AFTER: Duration = Duration::from_millis(SLEEP_AFTER_MS);

/// The earliest an ordinary bar's act starts, measured from the bar's start.
pub const MOTION_ACT_EARLIEST: Duration = Duration::from_millis(ACT_EARLIEST_MS);

/// The latest an ordinary bar's act starts — with [`MOTION_ACT_EARLIEST`],
/// what spaces consecutive acts 2.7–5.3 s apart. A long act starts sooner
/// than this, early enough to be over before its bar's closing rest.
pub const MOTION_ACT_LATEST: Duration = Duration::from_millis(ACT_LATEST_MS);

/// How far either side of its centre a glint lights a glyph on one row, in
/// display columns: fully under the centre, half as much a column off, not
/// at all two off — a band three cells wide.
const GLINT_HALF_WIDTH: f32 = 2.0;

/// How long each still of a glint holds, in milliseconds — one column a
/// still, so the band crosses the nine-column block in about half a second.
const GLINT_STEP_MS: u64 = 40;

/// How far either side of a ripple's ring its light reaches, in columns:
/// full on the ring, half as much a column off it, not at all two off.
const RIPPLE_HALF_WIDTH: f32 = 2.0;

/// How long each still of a ripple holds, in milliseconds — the ring a
/// column further out a still, at the block's edge in a third of a second.
const RIPPLE_STEP_MS: u64 = 55;

/// How far either side of its centre a rainbow band colours a glyph, in
/// columns: nine columns across in all, so that centred on the block the
/// whole mascot wears it, one end of the spectrum to the other.
const PRISM_HALF_WIDTH: f32 = 4.5;

/// How far in from the band's edge its colour comes up to full, in columns:
/// whole across the band, half on its outermost column.
const PRISM_FADE: f32 = 1.0;

/// How long each still of a rainbow band holds, in milliseconds — one
/// column a still, the glint's pace.
const PRISM_STEP_MS: u64 = 40;

/// Which way a sided gesture goes, as the screen has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// The other side.
    const fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// An eye looking this way.
    const fn look(self) -> Eye {
        match self {
            Self::Left => Eye::Left,
            Self::Right => Eye::Right,
        }
    }
}

/// The moves a mascot makes, each drawn in its own anatomy
/// ([`Mascot::stills`]). The first ten are **looks** — the eyes and
/// nothing else; the rest are **moves** of the body or of the light on it.
/// Every mascot has a signature and a flourish of its own, and the light;
/// not every one has a body for the rest — the gem has a single facet for
/// an eye and no limbs, the twin has ears where the others have arms, the
/// sprout stands on the block's floor with no room to hop, and the bloom
/// fills it from side to side with no room to lean. What one body alone
/// does is a `Trick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// The eyes close and open — the gem's centre facet, which is its eye.
    Blink,
    /// One eye closes, the one on this side, and is held shut a moment.
    Wink(Side),
    /// The eyes look this way, then the other — the gem's facet sliding
    /// half a cell at a time, the gem turning in the light.
    Glance(Side),
    /// The eyes turn this way and stay there a moment: something over there
    /// has caught its interest.
    Look(Side),
    /// The eyes flick from side to side, twice, this way first.
    Dart(Side),
    /// The eyes cross: each looks at the other.
    Cross,
    /// The eyes go wide — the gem's facet opening.
    Widen,
    /// The eyes narrow and stay narrowed: a mascot not convinced.
    Squint,
    /// A puzzled look: the eye on this side goes wide, the other narrows.
    Huh(Side),
    /// It nods off — the frill half down, the head to one side, the leaf
    /// bent, an ear flat — sleeps a second, and starts awake wide-eyed.
    Doze,
    /// The move the mascot's description names: the crest ruffles and flares
    /// its frill, the bloom swells, the sprout's leaf sways, the twin flicks
    /// one ear and then the other, the skitterer's legs skitter, the gem
    /// catches the light — two flashes of it, colour only.
    Signature,
    /// A second move of the mascot's own, this way first: a ripple runs along
    /// the crest's frill and back, the bloom's head wobbles, the sprout
    /// unfurls two leaves, the twin's ears splay, the skitterer scuttles half
    /// a cell each way, the gem spins edge-on and back.
    Flourish(Side),
    /// The whole mascot bobs half a cell and back — the gem floats, slowly.
    Hop,
    /// Three quick bounces with its eyes squeezed shut: glad.
    HappyHop,
    /// The whole mascot leans half a cell this way, then the other, twice.
    Wiggle(Side),
    /// It looks this way, leans out after its eyes, and comes back.
    Peek(Side),
    /// A dance: it dips half a cell to this side, stands, dips to the other,
    /// and again.
    Dance(Side),
    /// The whole mascot turns about on the spot: narrower, edge-on, and
    /// round to face front again. The gem has none: its flourish is that.
    Twirl,
    /// A hello: the crest and the sprout wave the arm on this side, the
    /// bloom flaps both, the skitterer raises its claws.
    Wave(Side),
    /// A hop with the arms thrown up at the top of it — the twin's ears, the
    /// skitterer's claws. The sprout, with no room to hop, throws its arms
    /// up three times where it stands.
    Cheer,
    /// The feet patter on the spot, two at a time.
    Patter,
    /// The outer foot on this side taps, then the other's, and again.
    Tap(Side),
    /// The whole mascot swells with light and fades: colour only.
    Glow,
    /// A ring of light spreads from the mascot's middle to its edges:
    /// colour only.
    Ripple,
    /// A slanted band of every hue the theme has crosses the resting art,
    /// entering from this side — a rainbow: colour only.
    Prism(Side),
    /// A slanted band of light crosses the resting art, entering from this
    /// side: colour only.
    Glint(Side),
}

impl Gesture {
    /// Every gesture, each sided one both ways.
    pub const ALL: [Self; 39] = [
        Self::Blink,
        Self::Wink(Side::Left),
        Self::Wink(Side::Right),
        Self::Glance(Side::Left),
        Self::Glance(Side::Right),
        Self::Look(Side::Left),
        Self::Look(Side::Right),
        Self::Dart(Side::Left),
        Self::Dart(Side::Right),
        Self::Cross,
        Self::Widen,
        Self::Squint,
        Self::Huh(Side::Left),
        Self::Huh(Side::Right),
        Self::Doze,
        Self::Signature,
        Self::Flourish(Side::Left),
        Self::Flourish(Side::Right),
        Self::Hop,
        Self::HappyHop,
        Self::Wiggle(Side::Left),
        Self::Wiggle(Side::Right),
        Self::Peek(Side::Left),
        Self::Peek(Side::Right),
        Self::Dance(Side::Left),
        Self::Dance(Side::Right),
        Self::Twirl,
        Self::Wave(Side::Left),
        Self::Wave(Side::Right),
        Self::Cheer,
        Self::Patter,
        Self::Tap(Side::Left),
        Self::Tap(Side::Right),
        Self::Glow,
        Self::Ripple,
        Self::Prism(Side::Left),
        Self::Prism(Side::Right),
        Self::Glint(Side::Left),
        Self::Glint(Side::Right),
    ];

    /// This gesture the other way round — a sided one on its other side,
    /// any other unchanged. Every mascot is the same either side of its
    /// middle, so this is the gesture seen in a mirror.
    #[must_use]
    pub const fn mirrored(self) -> Self {
        match self {
            Self::Wink(side) => Self::Wink(side.other()),
            Self::Glance(side) => Self::Glance(side.other()),
            Self::Look(side) => Self::Look(side.other()),
            Self::Dart(side) => Self::Dart(side.other()),
            Self::Huh(side) => Self::Huh(side.other()),
            Self::Flourish(side) => Self::Flourish(side.other()),
            Self::Wiggle(side) => Self::Wiggle(side.other()),
            Self::Peek(side) => Self::Peek(side.other()),
            Self::Dance(side) => Self::Dance(side.other()),
            Self::Wave(side) => Self::Wave(side.other()),
            Self::Tap(side) => Self::Tap(side.other()),
            Self::Prism(side) => Self::Prism(side.other()),
            Self::Glint(side) => Self::Glint(side.other()),
            other => other,
        }
    }
}

/// What one eye is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Eye {
    Open,
    /// Half-lidded — only an eye in its cell's upper half has the glyph.
    Lid,
    Shut,
    Left,
    Right,
    Wide,
}

impl Eye {
    /// Both eyes doing this.
    const fn both(self) -> [Self; 2] {
        [self, self]
    }

    /// The glyph of an eye in this state whose open hole is drawn `open`: a
    /// hole in the cell's upper half (`▄`) or its lower half (`▀`). Any
    /// other glyph is not an eye and is left as it is, as is a state the
    /// block elements have no glyph for (a lower-half eye has no lid).
    const fn glyph(self, open: char) -> char {
        match (open, self) {
            ('▄' | '▀', Self::Shut) => '█',
            ('▄', Self::Lid) => '▆',
            ('▄', Self::Left) => '▟',
            ('▄', Self::Right) => '▙',
            ('▄', Self::Wide) => '▂',
            ('▀', Self::Left) => '▜',
            ('▀', Self::Right) => '▛',
            ('▀', Self::Wide) => '▔',
            _ => open,
        }
    }
}

/// What a mascot looks like at one instant: a frame of its art with its
/// eyes laid over it, drawn in the resting art's place ([`rows`](Self::rows)),
/// and the light on it — a passing glint, a glow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MascotPose {
    /// Whose pose this is — whose eyes the pose's are.
    mascot: Mascot,
    /// The body: the resting art's row count, none wider than its widest.
    art: Art,
    /// What each eye is doing, left then right, over the body's own eye
    /// cells — the gem's one facet is the first.
    eyes: [Eye; 2],
    /// The centre of a passing glint, in display columns across the art
    /// block (off either edge while it enters or leaves); `None` when no
    /// band of light is on the mascot.
    pub glint: Option<i8>,
    /// How strongly the whole mascot glows, in percent: 0 not at all, 100
    /// the light's full strength.
    pub glow: u8,
    /// The radius of a ring of light spreading from the block's middle, in
    /// columns; `None` when no ripple is on the mascot.
    pub ripple: Option<u8>,
    /// The centre of a passing rainbow band, in display columns across the
    /// art block (off either edge while it enters or leaves); `None` when
    /// none is on the mascot. It is colour, not light: [`hue`](Self::hue).
    pub prism: Option<i8>,
}

impl MascotPose {
    /// `mascot` at rest: its catalog art, eyes open, no light on it — what
    /// the banner is committed as, and what every act returns to.
    #[must_use]
    pub const fn rest(mascot: Mascot) -> Self {
        Self::drawn(mascot, mascot.art(), Eye::Open.both())
    }

    /// `mascot` with its body drawn as `art` and its eyes doing `eyes`.
    const fn drawn(mascot: Mascot, art: Art, eyes: [Eye; 2]) -> Self {
        Self {
            mascot,
            art,
            eyes,
            glint: None,
            glow: 0,
            ripple: None,
            prism: None,
        }
    }

    /// The art rows to draw: the body with each eye in its state — the
    /// resting art's row count, none wider than its widest row.
    #[must_use]
    pub fn rows(&self) -> Vec<String> {
        let eyes = self.mascot.eye_cells();
        self.art
            .iter()
            .enumerate()
            .map(|(row, glyphs)| {
                // The art is single-width, so a row's nth char is its nth
                // column.
                glyphs
                    .chars()
                    .enumerate()
                    .map(|(col, glyph)| {
                        eyes.iter()
                            .position(|&cell| cell == (row, col))
                            .map_or(glyph, |eye| self.eyes[eye].glyph(glyph))
                    })
                    .collect()
            })
            .collect()
    }

    /// How strongly the pose's light falls on the glyph at display column
    /// `col` of art row `row`: 0 (not at all) to 1 (full strength). Zero
    /// for a blank cell — light shows on ink — and with no light on the
    /// mascot. How a lit glyph is coloured is the renderer's (`ui::header`).
    ///
    /// A **glow** lights every glyph alike. A **glint** is a band three
    /// cells wide on a row that **leans a column a row**, like a `/`:
    /// further right above the block's middle row, further left below it.
    /// That lean is what makes it read as light glancing off the mascot
    /// rather than a bar wiping across it. A **ripple** is a ring about the
    /// block's middle, as round on screen as cells allow — a row counts for
    /// two columns, a cell being twice as tall as it is wide. Where more
    /// than one falls, the strongest shows.
    #[must_use]
    pub fn light(&self, col: usize, row: usize) -> f32 {
        if !self.inked(col, row) {
            return 0.0;
        }
        let mut light = f32::from(self.glow) / 100.0;
        if let Some(centre) = self.glint {
            let distance = (col as f32 + self.lean(row) - f32::from(centre)).abs();
            light = light.max(1.0 - distance / GLINT_HALF_WIDTH);
        }
        if let Some(radius) = self.ripple {
            let across = col as f32 - self.mascot.art_width().saturating_sub(1) as f32 / 2.0;
            let down = self.lean(row) * 2.0;
            // Whole columns from the middle, so the ring's strength comes in
            // the glint's own steps: full, half, none.
            let ring = (across * across + down * down).sqrt().round();
            light = light.max(1.0 - (ring - f32::from(radius)).abs() / RIPPLE_HALF_WIDTH);
        }
        light
    }

    /// The hue a passing rainbow band gives the glyph at display column
    /// `col` of art row `row`: where along the spectrum it is, 0 (one end)
    /// to 1 (the other), and how strongly it shows, 0 to 1 — `None` for a
    /// glyph the band is not on, for a blank cell, and with no band on the
    /// mascot. Which colours the spectrum runs through is the renderer's
    /// (`ui::header`): the active theme's own hues.
    ///
    /// The band leans like the glint, runs the whole spectrum from its left
    /// edge to its right, and is whole across its width but for its
    /// outermost column, which shows at half strength.
    #[must_use]
    pub fn hue(&self, col: usize, row: usize) -> Option<(f32, f32)> {
        let centre = self.prism?;
        if !self.inked(col, row) {
            return None;
        }
        let offset = col as f32 + self.lean(row) - f32::from(centre);
        if offset.abs() >= PRISM_HALF_WIDTH {
            return None;
        }
        let place = (offset + PRISM_HALF_WIDTH) / (2.0 * PRISM_HALF_WIDTH);
        let strength = ((PRISM_HALF_WIDTH - offset.abs()) / PRISM_FADE).min(1.0);
        Some((place, strength))
    }

    /// Whether the body holds ink at display column `col` of art row `row`.
    /// An eye is ink in every state, so the body's own glyphs say.
    fn inked(&self, col: usize, row: usize) -> bool {
        self.art
            .get(row)
            .and_then(|glyphs| glyphs.chars().nth(col))
            .is_some_and(|glyph| glyph != ' ')
    }

    /// How many rows below the block's middle row `row` is — negative above
    /// it: what a leaning band is shifted by, a column a row.
    fn lean(&self, row: usize) -> f32 {
        row as f32 - self.art.len().saturating_sub(1) as f32 / 2.0
    }

    /// Whether any glyph of the art satisfies `shows`, asked by display
    /// column and art row.
    fn any_glyph(&self, shows: impl Fn(usize, usize) -> bool) -> bool {
        self.art
            .iter()
            .enumerate()
            .any(|(row, glyphs)| (0..glyphs.chars().count()).any(|col| shows(col, row)))
    }

    /// Whether the pose's light falls on any glyph of the art at all.
    fn is_lit(&self) -> bool {
        self.any_glyph(|col, row| self.light(col, row) > 0.0)
    }

    /// Whether a rainbow band colours any glyph of the art at all.
    fn is_tinted(&self) -> bool {
        self.any_glyph(|col, row| self.hue(col, row).is_some())
    }
}

/// One still of a gesture: a pose and how long it is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Still {
    /// What is drawn.
    pub pose: MascotPose,
    /// For how long.
    pub hold: Duration,
}

/// Where a mascot's motion stands at one moment ([`mascot_motion`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MascotMotion {
    /// The pose to draw now.
    pub pose: MascotPose,
    /// How long until the pose next **differs** — never zero. A redraw
    /// before then would paint the same cells.
    pub holds: Duration,
}

/// One drawn still of a body gesture: the art and its hold in milliseconds.
type Frame = (Art, u64);

// --- The eyes' timing, shared by every mascot. ---

/// An upper-half eye's blink: the lid up, shut, and down again.
const LID_MS: u64 = 45;
const SHUT_MS: u64 = 95;
/// A lower-half eye has no lid glyph, so its blink is the one cut.
const CUT_MS: u64 = 120;
/// A wink is meant: the eye is held shut far longer than a blink holds it.
const WINK_MS: u64 = 240;
const WINK_CUT_MS: u64 = 300;
/// A glance: each look held long enough to read, centre passed through.
const LOOK_MS: u64 = 460;
const CENTRE_MS: u64 = 80;
/// A look that stays: held long enough to read as interest.
const GAZE_MS: u64 = 640;
/// Darting eyes: quick enough to read as a flick, slow enough to be seen.
const DART_MS: u64 = 170;
/// Crossed, wide, narrowed and puzzled eyes are faces pulled, held to be
/// seen.
const CROSS_MS: u64 = 560;
const WIDE_MS: u64 = 420;
const SQUINT_MS: u64 = 760;
const HUH_MS: u64 = 680;
/// A doze: the nod (lidded) or the sag (no lid to droop), the sleep — a
/// little longer where nothing led into it — and the wide-eyed start.
const NOD_MS: u64 = 420;
const SAG_MS: u64 = 320;
const SLEEP_MS: u64 = 1_100;
const SOUND_SLEEP_MS: u64 = 1_300;
const START_MS: u64 = 260;

// --- The whole body's timing, shared by every mascot. ---

/// A hop's one still: down and straight back.
const HOP_MS: u64 = 100;
/// A step of pattering feet.
const STEP_MS: u64 = 70;
/// A happy hop: each bounce down, and the moment upright between them.
const BOUNCE_MS: u64 = 110;
const UPRIGHT_MS: u64 = 90;
/// A wiggle's lean to each side.
const SWAY_MS: u64 = 80;
/// A peek: the look that leads it, and the lean out after the eyes.
const PEEK_LOOK_MS: u64 = 140;
const PEEK_MS: u64 = 480;
/// A dance: a step to one side, and the beat upright between steps.
const DANCE_STEP_MS: u64 = 150;
const DANCE_BEAT_MS: u64 = 70;
/// A foot tapped, and the beat between two taps.
const TAP_MS: u64 = 110;
const TAP_BEAT_MS: u64 = 80;
/// A twirl: three-quarters on, nearly side-on, and edge-on — the pace the
/// gem spins at.
const TURN_MS: u64 = 90;
const SIDE_ON_MS: u64 = 80;
const EDGE_ON_MS: u64 = 70;

// --- Sleep. ---

/// How long a mascot nobody has roused stays awake, in milliseconds — see
/// [`MOTION_SLEEP_AFTER`].
const SLEEP_AFTER_MS: u64 = 180_000;
/// A sleeping mascot's breath: out, sagged, and in, risen — four seconds a
/// breath, so an idle banner draws a frame every couple of seconds.
const BREATH_OUT_MS: u64 = 2_400;
const BREATH_IN_MS: u64 = 1_600;
/// How strongly a sleeping gem glows on its breath in, in percent.
const SLEEP_GLOW: u8 = 20;

// --- The bodies. Each mascot's resting rows come from the catalog
// (`Mascot::art`), so a frame can only ever differ from rest in the rows it
// redraws. A frame that moves the whole creature half a cell — a hop, a
// lean, a dance step — redraws every row: it is the resting art's half
// cells, each moved one over (`a_whole_body_move_moves_every_half_cell`). ---

const CREST: Art = Mascot::Crest.art();
const BLOOM: Art = Mascot::Bloom.art();
const SPROUT: Art = Mascot::Sprout.art();
const TWIN: Art = Mascot::Twin.art();
const SKITER: Art = Mascot::Skiter.art();
const GEM: Art = Mascot::Gem.art();

/// The crest's frill: flat, half up — the two middle spikes — ruffled, every
/// spike leaning the other way, and flared out wide.
const CREST_FLAT: Art = &[" ▄▄▄▄▄▄▄", CREST[1], CREST[2]];
const CREST_HALF: Art = &[" ▄▄▙▄▟▄▄", CREST[1], CREST[2]];
const CREST_RUFFLED: Art = &[" ▟▄▟▄▙▄▙", CREST[1], CREST[2]];
const CREST_FLARED: Art = &[" ▙▙▙▄▟▟▟", CREST[1], CREST[2]];
/// Its signature: the frill ruffles, flares out wide, and settles.
const CREST_FLARE: &[Frame] = &[
    (CREST_RUFFLED, 70),
    (CREST_FLARED, 460),
    (CREST_RUFFLED, 70),
];
/// The frill with one spike down — the first, the second, the third, the
/// fourth.
const CREST_DIP_1: Art = &[" ▄▄▙▄▟▄▟", CREST[1], CREST[2]];
const CREST_DIP_2: Art = &[" ▙▄▄▄▟▄▟", CREST[1], CREST[2]];
const CREST_DIP_3: Art = &[" ▙▄▙▄▄▄▟", CREST[1], CREST[2]];
const CREST_DIP_4: Art = &[" ▙▄▙▄▟▄▄", CREST[1], CREST[2]];
/// Its flourish: a ripple runs along the frill a spike at a time, and back.
const CREST_RIPPLE_LEFT: &[Frame] = &[
    (CREST_DIP_1, 70),
    (CREST_DIP_2, 70),
    (CREST_DIP_3, 70),
    (CREST_DIP_4, 70),
    (CREST_DIP_3, 70),
    (CREST_DIP_2, 70),
    (CREST_DIP_1, 70),
];
const CREST_RIPPLE_RIGHT: &[Frame] = &[
    (CREST_DIP_4, 70),
    (CREST_DIP_3, 70),
    (CREST_DIP_2, 70),
    (CREST_DIP_1, 70),
    (CREST_DIP_2, 70),
    (CREST_DIP_3, 70),
    (CREST_DIP_4, 70),
];
const CREST_LOW: Art = &[" ▖ ▖ ▗ ▗", "▗█▀███▀█▖", " ▝▛▛▀▜▜▘"];
const CREST_HOP: &[Frame] = &[(CREST_LOW, HOP_MS)];
/// An arm leaves the body's side for the head's: half up, then high.
const CREST_RIGHT_UP: Art = &[" ▙▄▙▄▟▄▟▖", "▝▜▄███▄▛", CREST[2]];
const CREST_RIGHT_HIGH: Art = &[" ▙▄▙▄▟▄▟▘", "▝▜▄███▄▛", CREST[2]];
const CREST_LEFT_UP: Art = &["▗▙▄▙▄▟▄▟", " ▜▄███▄▛▘", CREST[2]];
const CREST_LEFT_HIGH: Art = &["▝▙▄▙▄▟▄▟", " ▜▄███▄▛▘", CREST[2]];
const CREST_BOTH_UP: Art = &["▗▙▄▙▄▟▄▟▖", " ▜▄███▄▛", CREST[2]];
const CREST_BOTH_HIGH: Art = &["▝▙▄▙▄▟▄▟▘", " ▜▄███▄▛", CREST[2]];
const CREST_WAVE_RIGHT: &[Frame] = &[
    (CREST_RIGHT_UP, 70),
    (CREST_RIGHT_HIGH, 120),
    (CREST_RIGHT_UP, 80),
    (CREST_RIGHT_HIGH, 120),
    (CREST_RIGHT_UP, 70),
];
const CREST_WAVE_LEFT: &[Frame] = &[
    (CREST_LEFT_UP, 70),
    (CREST_LEFT_HIGH, 120),
    (CREST_LEFT_UP, 80),
    (CREST_LEFT_HIGH, 120),
    (CREST_LEFT_UP, 70),
];
const CREST_CHEER: &[Frame] = &[
    (CREST_LOW, 90),
    (CREST_BOTH_HIGH, 160),
    (CREST_LOW, 90),
    (CREST_BOTH_HIGH, 160),
    (CREST_BOTH_UP, 70),
];
const CREST_STEP: Art = &[CREST[0], CREST[1], "  ▘  ▝"];
const CREST_OTHER_STEP: Art = &[CREST[0], CREST[1], "   ▘  ▝"];
const CREST_PATTER: &[Frame] = &[
    (CREST_STEP, STEP_MS),
    (CREST_OTHER_STEP, STEP_MS),
    (CREST_STEP, STEP_MS),
    (CREST_OTHER_STEP, STEP_MS),
    (CREST_STEP, STEP_MS),
    (CREST_OTHER_STEP, STEP_MS),
];
const CREST_LOW_SHUT: Art = &[" ▖ ▖ ▗ ▗", "▗███████▖", " ▝▛▛▀▜▜▘"];
const CREST_LEANT_LEFT: Art = &["▐▄▟▄▄▙▄▌", "▀▙▟██▙▟▀", " ▝▝  ▘▘"];
const CREST_LEANT_RIGHT: Art = &[" ▐▄▟▄▄▙▄▌", " ▀▙▟██▙▟▀", "  ▝▝  ▘▘"];
const CREST_PEEKING_LEFT: Art = &["▐▄▟▄▄▙▄▌", "▀▙███▙█▀", " ▝▝  ▘▘"];
const CREST_PEEKING_RIGHT: Art = &[" ▐▄▟▄▄▙▄▌", " ▀█▟███▟▀", "  ▝▝  ▘▘"];
const CREST_DIPPED_LEFT: Art = &["▗ ▗  ▖ ▖", "▟▛▜██▛▜▙", " ▜▜▀▀▛▛"];
const CREST_DIPPED_RIGHT: Art = &[" ▗ ▗  ▖ ▖", " ▟▛▜██▛▜▙", "  ▜▜▀▀▛▛"];
const CREST_BODY: Body = Body {
    low_shut: Some(CREST_LOW_SHUT),
    leant: Some([CREST_LEANT_LEFT, CREST_LEANT_RIGHT]),
    peeking: Some([CREST_PEEKING_LEFT, CREST_PEEKING_RIGHT]),
    dipped: Some([CREST_DIPPED_LEFT, CREST_DIPPED_RIGHT]),
    turned: Some([
        &["  ▙▟▄▙▟", " ▝▜▟█▙▛▘", "  ▝▝ ▘▘"],
        &["   ▟▄▙", "   ▚█▞", "   ▝ ▘"],
    ]),
    foot_up: Some([
        &[CREST[0], CREST[1], "   ▘ ▝▝"],
        &[CREST[0], CREST[1], "  ▘▘ ▝"],
    ]),
};
/// It ducks its frill flat, keeps its head down a moment, and pops the frill
/// back up flared.
pub(super) const CREST_DUCK: Trick = Trick::both(&[
    (CREST_FLAT, 340),
    (CREST_RUFFLED, 60),
    (CREST_FLARED, 260),
    (CREST_RUFFLED, 60),
]);

/// The head, a little swollen.
const BLOOM_SWELLING: Art = &["▗▄█████▄▖", BLOOM[1], BLOOM[2]];
/// The head swells to the block's full width and eases back.
const BLOOM_SWELL: &[Frame] = &[
    (BLOOM_SWELLING, 80),
    (&["▄███████▄", BLOOM[1], BLOOM[2]], 220),
    (BLOOM_SWELLING, 80),
];
/// The crown of the head, half a cell to one side.
const BLOOM_TILT_LEFT: Art = &[" ▟████▙▄", BLOOM[1], BLOOM[2]];
const BLOOM_TILT_RIGHT: Art = &[" ▄▟████▙", BLOOM[1], BLOOM[2]];
const BLOOM_WOBBLE_LEFT: &[Frame] = &[
    (BLOOM_TILT_LEFT, 150),
    (BLOOM, 60),
    (BLOOM_TILT_RIGHT, 150),
    (BLOOM, 60),
    (BLOOM_TILT_LEFT, 150),
];
const BLOOM_WOBBLE_RIGHT: &[Frame] = &[
    (BLOOM_TILT_RIGHT, 150),
    (BLOOM, 60),
    (BLOOM_TILT_LEFT, 150),
    (BLOOM, 60),
    (BLOOM_TILT_RIGHT, 150),
];
const BLOOM_LOW: Art = &["  ▄▄▄▄▄", "▄█▀███▀█▄", " ▜▜▀▀▀▛▛"];
const BLOOM_HOP: &[Frame] = &[(BLOOM_LOW, HOP_MS)];
/// Its two arms, up at the head and down at the hem.
const BLOOM_ARMS_UP: Art = &["▄▄█████▄▄", " █▄███▄█", BLOOM[2]];
const BLOOM_ARMS_DOWN: Art = &[BLOOM[0], "▄█▄███▄█▄", BLOOM[2]];
const BLOOM_FLAP: &[Frame] = &[
    (BLOOM_ARMS_UP, 80),
    (BLOOM, 50),
    (BLOOM_ARMS_DOWN, 80),
    (BLOOM, 50),
    (BLOOM_ARMS_UP, 80),
    (BLOOM, 50),
    (BLOOM_ARMS_DOWN, 80),
];
const BLOOM_CHEER: &[Frame] = &[
    (BLOOM_LOW, 90),
    (BLOOM_ARMS_UP, 160),
    (BLOOM_LOW, 90),
    (BLOOM_ARMS_UP, 160),
];
const BLOOM_STEP: Art = &[BLOOM[0], BLOOM[1], " ▝    ▘"];
const BLOOM_OTHER_STEP: Art = &[BLOOM[0], BLOOM[1], "  ▝    ▘"];
const BLOOM_PATTER: &[Frame] = &[
    (BLOOM_STEP, STEP_MS),
    (BLOOM_OTHER_STEP, STEP_MS),
    (BLOOM_STEP, STEP_MS),
    (BLOOM_OTHER_STEP, STEP_MS),
    (BLOOM_STEP, STEP_MS),
    (BLOOM_OTHER_STEP, STEP_MS),
];
/// The bloom fills its block from side to side: it bounces, and taps, but
/// has no room to lean.
const BLOOM_BODY: Body = Body {
    low_shut: Some(&["  ▄▄▄▄▄", "▄███████▄", " ▜▜▀▀▀▛▛"]),
    turned: Some([
        &["  ▟███▙", " ▝█▟█▙█▘", "  ▘▘ ▝▝"],
        &["   ▟█▙", "   ▙█▟", "   ▝ ▘"],
    ]),
    foot_up: Some([
        &[BLOOM[0], BLOOM[1], "  ▝   ▘▘"],
        &[BLOOM[0], BLOOM[1], " ▝▝   ▘"],
    ]),
    ..Body::NONE
};
/// One arm dropped to the hem while the other stays up.
const BLOOM_LEFT_DOWN: Art = &[BLOOM[0], "▄█▄███▄█▀", BLOOM[2]];
const BLOOM_RIGHT_DOWN: Art = &[BLOOM[0], "▀█▄███▄█▄", BLOOM[2]];
/// Its arms seesaw: one down as the other goes up, and back, twice.
pub(super) const BLOOM_SEESAW: Trick = Trick {
    left: &[
        (BLOOM_LEFT_DOWN, 150),
        (BLOOM_RIGHT_DOWN, 150),
        (BLOOM_LEFT_DOWN, 150),
        (BLOOM_RIGHT_DOWN, 150),
    ],
    right: &[
        (BLOOM_RIGHT_DOWN, 150),
        (BLOOM_LEFT_DOWN, 150),
        (BLOOM_RIGHT_DOWN, 150),
        (BLOOM_LEFT_DOWN, 150),
    ],
};
/// Both arms tucked in to its sides.
const BLOOM_TUCKED: Art = &[BLOOM[0], " █▄███▄█", BLOOM[2]];
/// It tucks both arms in, shyly, and holds them there.
pub(super) const BLOOM_SHY: Trick = Trick::both(&[(BLOOM_TUCKED, 560)]);
/// Its arms flutter at its sides, three quick beats.
pub(super) const BLOOM_FLUTTER: Trick = Trick::both(&[
    (BLOOM_ARMS_DOWN, 110),
    (BLOOM, 110),
    (BLOOM_ARMS_DOWN, 110),
    (BLOOM, 110),
    (BLOOM_ARMS_DOWN, 110),
]);

/// The leaf's tip, leaning.
const SPROUT_LEAN_LEFT: Art = &["   ▝▙", SPROUT[1], SPROUT[2]];
const SPROUT_LEAN_RIGHT: Art = &["    ▟▘", SPROUT[1], SPROUT[2]];
/// The leaf's tip leans left, stands, and leans right.
const SPROUT_SWAY: &[Frame] = &[
    (SPROUT_LEAN_LEFT, 140),
    (SPROUT, 80),
    (SPROUT_LEAN_RIGHT, 140),
];
/// Two leaves open from the tip, are held spread, and fold away again.
const SPROUT_UNFURL: &[Frame] = &[
    (&["   ▝█▘", SPROUT[1], SPROUT[2]], 90),
    (&["   ▀█▀", SPROUT[1], SPROUT[2]], 90),
    (&["  ▝▀█▀▘", SPROUT[1], SPROUT[2]], 520),
    (&["   ▀█▀", SPROUT[1], SPROUT[2]], 90),
    (&["   ▝█▘", SPROUT[1], SPROUT[2]], 90),
];
/// An arm lifted from the waist to the shoulder, and both.
const SPROUT_RIGHT_UP: Art = &[SPROUT[0], "▗▟▀███▀▛▘", SPROUT[2]];
const SPROUT_LEFT_UP: Art = &[SPROUT[0], "▝▜▀███▀▙▖", SPROUT[2]];
const SPROUT_ARMS_UP: Art = &[SPROUT[0], "▝▜▀███▀▛▘", SPROUT[2]];
const SPROUT_WAVE_RIGHT: &[Frame] = &[
    (SPROUT_RIGHT_UP, 140),
    (SPROUT, 90),
    (SPROUT_RIGHT_UP, 140),
    (SPROUT, 90),
    (SPROUT_RIGHT_UP, 140),
];
const SPROUT_WAVE_LEFT: &[Frame] = &[
    (SPROUT_LEFT_UP, 140),
    (SPROUT, 90),
    (SPROUT_LEFT_UP, 140),
    (SPROUT, 90),
    (SPROUT_LEFT_UP, 140),
];
/// Rooted, it cheers with its arms alone.
const SPROUT_CHEER: &[Frame] = &[
    (SPROUT_ARMS_UP, 150),
    (SPROUT, 90),
    (SPROUT_ARMS_UP, 150),
    (SPROUT, 90),
    (SPROUT_ARMS_UP, 150),
];
const SPROUT_STEP: Art = &[SPROUT[0], SPROUT[1], " ▝▛▀▀▜▀▘"];
const SPROUT_OTHER_STEP: Art = &[SPROUT[0], SPROUT[1], " ▝▀▛▀▀▜▘"];
const SPROUT_PATTER: &[Frame] = &[
    (SPROUT_STEP, STEP_MS),
    (SPROUT_OTHER_STEP, STEP_MS),
    (SPROUT_STEP, STEP_MS),
    (SPROUT_OTHER_STEP, STEP_MS),
    (SPROUT_STEP, STEP_MS),
    (SPROUT_OTHER_STEP, STEP_MS),
];
/// The sprout stands on the block's floor: it leans, and peeks, but has no
/// room to bounce.
const SPROUT_BODY: Body = Body {
    leant: Some([
        &["   ▐▌", "▄▛▜██▛▜▄", " ▜▜▀▀▛▛"],
        &["    ▐▌", " ▄▛▜██▛▜▄", "  ▜▜▀▀▛▛"],
    ]),
    peeking: Some([
        &["   ▐▌", "▄▛███▛█▄", " ▜▜▀▀▛▛"],
        &["    ▐▌", " ▄█▜███▜▄", "  ▜▜▀▀▛▛"],
    ]),
    turned: Some([
        &["    █", " ▗▟▜█▛▙▖", "  ▐▜▀▛▌"],
        &["    █", "   ▞█▚", "   ▐▀▌"],
    ]),
    ..Body::NONE
};
/// A leaf open at the stem's tip, to one side.
const SPROUT_LEAF_RIGHT: Art = &["    █▀", SPROUT[1], SPROUT[2]];
const SPROUT_LEAF_LEFT: Art = &["   ▀█", SPROUT[1], SPROUT[2]];
/// A leaf opens at the tip, is held open, and folds away.
pub(super) const SPROUT_LEAF: Trick = Trick {
    left: &[
        (SPROUT_LEAN_RIGHT, 90),
        (SPROUT_LEAF_RIGHT, 520),
        (SPROUT_LEAN_RIGHT, 90),
    ],
    right: &[
        (SPROUT_LEAN_LEFT, 90),
        (SPROUT_LEAF_LEFT, 520),
        (SPROUT_LEAN_LEFT, 90),
    ],
};
/// The stem with its top half gone: a bud.
const SPROUT_BUD: Art = &["    ▄", SPROUT[1], SPROUT[2]];
/// It shrinks to a bud, grows back, and puts out a leaf.
pub(super) const SPROUT_GROW: Trick = Trick {
    left: &[
        (SPROUT_BUD, 320),
        (SPROUT, 140),
        (SPROUT_LEAN_RIGHT, 90),
        (SPROUT_LEAF_RIGHT, 420),
        (SPROUT_LEAN_RIGHT, 90),
    ],
    right: &[
        (SPROUT_BUD, 320),
        (SPROUT, 140),
        (SPROUT_LEAN_LEFT, 90),
        (SPROUT_LEAF_LEFT, 420),
        (SPROUT_LEAN_LEFT, 90),
    ],
};

/// One of the twin's ears half down and flat, each side.
const TWIN_LEFT_HALF: Art = &[" █▄▄▄▄██", TWIN[1], TWIN[2]];
const TWIN_LEFT_FLAT: Art = &[" ▄▄▄▄▄██", TWIN[1], TWIN[2]];
const TWIN_RIGHT_HALF: Art = &[" ██▄▄▄▄█", TWIN[1], TWIN[2]];
const TWIN_RIGHT_FLAT: Art = &[" ██▄▄▄▄▄", TWIN[1], TWIN[2]];
/// Its signature: one ear flicks down and up, then the other.
const TWIN_FLICK: &[Frame] = &[
    (TWIN_LEFT_HALF, 60),
    (TWIN_LEFT_FLAT, 110),
    (TWIN_LEFT_HALF, 60),
    (TWIN, 100),
    (TWIN_RIGHT_HALF, 60),
    (TWIN_RIGHT_FLAT, 110),
    (TWIN_RIGHT_HALF, 60),
];
/// Both ears splayed to the block's corners.
const TWIN_SPLAYED: Art = &["▐█▄▄▄▄▄█▌", TWIN[1], TWIN[2]];
const TWIN_SPLAY: &[Frame] = &[(TWIN_SPLAYED, 90), (TWIN, 70), (TWIN_SPLAYED, 90)];
const TWIN_LOW: Art = &[" ▄▄   ▄▄", "▗█▀███▀█▖", " ▝▛▛▀▜▜▘"];
const TWIN_HOP: &[Frame] = &[(TWIN_LOW, HOP_MS)];
const TWIN_CHEER: &[Frame] = &[
    (TWIN_LOW, 90),
    (TWIN_SPLAYED, 160),
    (TWIN_LOW, 90),
    (TWIN_SPLAYED, 160),
];
const TWIN_STEP: Art = &[TWIN[0], TWIN[1], "  ▘  ▝"];
const TWIN_OTHER_STEP: Art = &[TWIN[0], TWIN[1], "   ▘  ▝"];
const TWIN_PATTER: &[Frame] = &[
    (TWIN_STEP, STEP_MS),
    (TWIN_OTHER_STEP, STEP_MS),
    (TWIN_STEP, STEP_MS),
    (TWIN_OTHER_STEP, STEP_MS),
    (TWIN_STEP, STEP_MS),
    (TWIN_OTHER_STEP, STEP_MS),
];
const TWIN_BODY: Body = Body {
    low_shut: Some(&[" ▄▄   ▄▄", "▗███████▖", " ▝▛▛▀▜▜▘"]),
    turned: Some([
        &["  █▙▄▟█", " ▝▜▟█▙▛▘", "  ▝▝ ▘▘"],
        &["   ▙▄▟", "   ▚█▞", "   ▝ ▘"],
    ]),
    leant: Some([
        &["▐█▙▄▄▟█▌", "▀▙▟██▙▟▀", " ▝▝  ▘▘"],
        &[" ▐█▙▄▄▟█▌", " ▀▙▟██▙▟▀", "  ▝▝  ▘▘"],
    ]),
    peeking: Some([
        &["▐█▙▄▄▟█▌", "▀▙███▙█▀", " ▝▝  ▘▘"],
        &[" ▐█▙▄▄▟█▌", " ▀█▟███▟▀", "  ▝▝  ▘▘"],
    ]),
    dipped: Some([
        &["▗▄▖  ▗▄▖", "▟▛▜██▛▜▙", " ▜▜▀▀▛▛"],
        &[" ▗▄▖  ▗▄▖", " ▟▛▜██▛▜▙", "  ▜▜▀▀▛▛"],
    ]),
    foot_up: Some([
        &[TWIN[0], TWIN[1], "   ▘ ▝▝"],
        &[TWIN[0], TWIN[1], "  ▘▘ ▝"],
    ]),
};
/// Both ears out past the head, and in at its crown.
const TWIN_EARS_OUT: Art = &["▝█▙▄▄▄▟█▘", TWIN[1], TWIN[2]];
const TWIN_EARS_IN: Art = &[" ▟█▙▄▟█▙", TWIN[1], TWIN[2]];
/// Its ears wiggle out and in, twice.
pub(super) const TWIN_EAR_WIGGLE: Trick = Trick::both(&[
    (TWIN_EARS_OUT, 110),
    (TWIN_EARS_IN, 110),
    (TWIN_EARS_OUT, 110),
    (TWIN_EARS_IN, 110),
]);
/// Both ears leaning one way.
const TWIN_EARS_LEFT: Art = &["▝█▙▄▄▟█▙", TWIN[1], TWIN[2]];
const TWIN_EARS_RIGHT: Art = &[" ▟█▙▄▄▟█▘", TWIN[1], TWIN[2]];
/// Its ears sway together, one way and, through upright, the other.
pub(super) const TWIN_EAR_SWAY: Trick = Trick {
    left: &[(TWIN_EARS_LEFT, 170), (TWIN, 80), (TWIN_EARS_RIGHT, 170)],
    right: &[(TWIN_EARS_RIGHT, 170), (TWIN, 80), (TWIN_EARS_LEFT, 170)],
};
/// Both ears half folded: what the twin sleeps in.
const TWIN_EARS_HALF: Art = &[" █▄▄▄▄▄█", TWIN[1], TWIN[2]];
/// Both ears flat, and pricked up straight.
const TWIN_EARS_FLAT: Art = &[" ▄▄▄▄▄▄▄", TWIN[1], TWIN[2]];
const TWIN_EARS_PRICKED: Art = &[" ▟▙▄▄▄▟▙", TWIN[1], TWIN[2]];
/// Its ears droop flat, a sulk held a moment, and prick up again.
pub(super) const TWIN_DROOP: Trick =
    Trick::both(&[(TWIN_EARS_FLAT, 380), (TWIN_EARS_PRICKED, 160)]);

/// The legs, all six a half cell over, one way and the other.
const SKITER_LEGS_RIGHT: Art = &[SKITER[0], SKITER[1], " ▝▝ ▘▝ ▘▘"];
const SKITER_LEGS_LEFT: Art = &[SKITER[0], SKITER[1], "▝▝ ▘▝ ▘▘"];
/// Its signature: the legs skitter from side to side, three times.
const SKITER_SKITTER: &[Frame] = &[
    (SKITER_LEGS_RIGHT, 75),
    (SKITER_LEGS_LEFT, 75),
    (SKITER_LEGS_RIGHT, 75),
    (SKITER_LEGS_LEFT, 75),
    (SKITER_LEGS_RIGHT, 75),
    (SKITER_LEGS_LEFT, 75),
];
/// The whole skitterer, half a cell to one side.
const SKITER_LEFT: Art = &["▄▛▜██▛▜▄", "▀██████▀", "▝▝ ▘▝ ▘▘"];
const SKITER_RIGHT: Art = &[" ▄▛▜██▛▜▄", " ▀██████▀", " ▝▝ ▘▝ ▘▘"];
const SKITER_SCUTTLE_LEFT: &[Frame] = &[
    (SKITER_LEFT, 100),
    (SKITER, 60),
    (SKITER_RIGHT, 100),
    (SKITER, 60),
    (SKITER_LEFT, 100),
];
const SKITER_SCUTTLE_RIGHT: &[Frame] = &[
    (SKITER_RIGHT, 100),
    (SKITER, 60),
    (SKITER_LEFT, 100),
    (SKITER, 60),
    (SKITER_RIGHT, 100),
];
const SKITER_LOW: Art = &[" ▗▄▄▄▄▄▖", "▐█▄███▄█▌", " ▞▛▜▀▛▜▚"];
const SKITER_HOP: &[Frame] = &[(SKITER_LOW, HOP_MS)];
/// Both claws raised from the body's sides to its shoulders.
const SKITER_CLAWS_UP: Art = &["▐▟▀███▀▙▌", " ▜█████▛", SKITER[2]];
const SKITER_CLAWS: &[Frame] = &[(SKITER_CLAWS_UP, 130), (SKITER, 80), (SKITER_CLAWS_UP, 130)];
const SKITER_CHEER: &[Frame] = &[
    (SKITER_LOW, 90),
    (SKITER_CLAWS_UP, 160),
    (SKITER_LOW, 90),
    (SKITER_CLAWS_UP, 160),
];
/// Its legs are its signature, so it has no feet to tap.
/// Sunk onto its legs with its eyes shut: a bounce's low, and its sleep.
const SKITER_LOW_SHUT: Art = &[" ▗▄▄▄▄▄▖", "▐███████▌", " ▞▛▜▀▛▜▚"];
const SKITER_BODY: Body = Body {
    low_shut: Some(SKITER_LOW_SHUT),
    leant: Some([SKITER_LEFT, SKITER_RIGHT]),
    turned: Some([
        &[" ▗▟▜█▛▙▖", " ▝▜███▛▘", " ▝▝▝ ▘▘▘"],
        &["   ▞█▚", "   ▜█▛", "   ▝ ▘"],
    ]),
    peeking: Some([
        &["▄▛███▛█▄", "▀██████▀", "▝▝ ▘▝ ▘▘"],
        &[" ▄█▜███▜▄", " ▀██████▀", " ▝▝ ▘▝ ▘▘"],
    ]),
    dipped: Some([
        &[" ▄▄▄▄▄▄", "█▙▟██▙▟█", "▗▜▀▛▜▀▛▖"],
        &["  ▄▄▄▄▄▄", " █▙▟██▙▟█", " ▗▜▀▛▜▀▛▖"],
    ]),
    ..Body::NONE
};
/// Its legs, one lifted — counted from the left.
const SKITER_LEG_1: Art = &[SKITER[0], SKITER[1], "  ▘▝ ▘▝▝"];
const SKITER_LEG_2: Art = &[SKITER[0], SKITER[1], " ▘ ▝ ▘▝▝"];
const SKITER_LEG_3: Art = &[SKITER[0], SKITER[1], " ▘▘  ▘▝▝"];
const SKITER_LEG_4: Art = &[SKITER[0], SKITER[1], " ▘▘▝  ▝▝"];
const SKITER_LEG_5: Art = &[SKITER[0], SKITER[1], " ▘▘▝ ▘ ▝"];
const SKITER_LEG_6: Art = &[SKITER[0], SKITER[1], " ▘▘▝ ▘▝"];
/// A wave runs down its legs, one lifted at a time, twice.
pub(super) const SKITER_LEG_WAVE: Trick = Trick {
    left: &[
        (SKITER_LEG_1, 55),
        (SKITER_LEG_2, 55),
        (SKITER_LEG_3, 55),
        (SKITER_LEG_4, 55),
        (SKITER_LEG_5, 55),
        (SKITER_LEG_6, 55),
        (SKITER_LEG_1, 55),
        (SKITER_LEG_2, 55),
        (SKITER_LEG_3, 55),
        (SKITER_LEG_4, 55),
        (SKITER_LEG_5, 55),
        (SKITER_LEG_6, 55),
    ],
    right: &[
        (SKITER_LEG_6, 55),
        (SKITER_LEG_5, 55),
        (SKITER_LEG_4, 55),
        (SKITER_LEG_3, 55),
        (SKITER_LEG_2, 55),
        (SKITER_LEG_1, 55),
        (SKITER_LEG_6, 55),
        (SKITER_LEG_5, 55),
        (SKITER_LEG_4, 55),
        (SKITER_LEG_3, 55),
        (SKITER_LEG_2, 55),
        (SKITER_LEG_1, 55),
    ],
};
/// Its legs tucked in under it, and splayed out wide.
const SKITER_TUCKED: Art = &[SKITER[0], SKITER[1], " ▝▝▝ ▘▘▘"];
const SKITER_SPLAYED: Art = &[SKITER[0], SKITER[1], "▝ ▘▝ ▘▝ ▘"];
/// It tucks its legs in, then stretches them out wide, and tucks them again.
pub(super) const SKITER_STRETCH: Trick = Trick::both(&[
    (SKITER_TUCKED, 140),
    (SKITER_SPLAYED, 380),
    (SKITER_TUCKED, 140),
]);

/// The gem's facet slid half a cell and a whole one, each way.
const GEM_HALF_LEFT: Art = &[GEM[0], "▝▀█▙▟██▀▘", GEM[2]];
const GEM_LEFT: Art = &[GEM[0], "▝▀█▄███▀▘", GEM[2]];
const GEM_HALF_RIGHT: Art = &[GEM[0], "▝▀██▙▟█▀▘", GEM[2]];
const GEM_RIGHT: Art = &[GEM[0], "▝▀███▄█▀▘", GEM[2]];
/// The gem turns in the light: its facet slides half a cell at a time one
/// way, back through centre, and the other.
const GEM_TURN: &[Frame] = &[
    (GEM_HALF_LEFT, 90),
    (GEM_LEFT, 150),
    (GEM_HALF_LEFT, 90),
    (GEM, 110),
    (GEM_HALF_RIGHT, 90),
    (GEM_RIGHT, 150),
    (GEM_HALF_RIGHT, 90),
];
/// The gem turning away: narrower, thin, and edge-on — its facet out of
/// sight from the moment it thins.
const GEM_NARROW: Art = &["  ▗▟█▙▖", " ▝▜█▄█▛▘", GEM[2]];
const GEM_THIN: Art = &["   ▗█▖", "   ▜█▛", "    ▀"];
const GEM_EDGE: Art = EDGE_ON;
/// Its flourish — it spins: round to edge-on and back the way it went.
const GEM_SPIN: &[Frame] = &[
    (GEM_NARROW, TURN_MS),
    (GEM_THIN, SIDE_ON_MS),
    (GEM_EDGE, EDGE_ON_MS),
    (GEM_THIN, SIDE_ON_MS),
    (GEM_NARROW, TURN_MS),
];
const GEM_LOW: Art = &["   ▗▄▖", "▗▄██▀██▄▖", "  ▀▜█▛▀"];
/// A gem does not hop; it hangs in the air, dips, and dips again.
const GEM_FLOAT: &[Frame] = &[(GEM_LOW, 280), (GEM, 240), (GEM_LOW, 280)];
/// The gem tipped on its point, half a cell each way.
const GEM_LEANT_LEFT: Art = &[" ▗▄██▄▖", "▀▜█▙▟█▛▀", "   ▀▀"];
const GEM_LEANT_RIGHT: Art = &["  ▗▄██▄▖", " ▀▜█▙▟█▛▀", "    ▀▀"];
/// The gem has no eyes to shut or look with and no feet: it rocks and
/// dances, but does not bounce, peek or tap — and its flourish is its spin,
/// so it has no second twirl.
const GEM_BODY: Body = Body {
    leant: Some([GEM_LEANT_LEFT, GEM_LEANT_RIGHT]),
    dipped: Some([
        &["   ▄▄", "▄▟█▛▜█▙▄", " ▝▀██▀▘"],
        &["    ▄▄", " ▄▟█▛▜█▙▄", "  ▝▀██▀▘"],
    ]),
    ..Body::NONE
};
/// It rocks on its point: over one way, upright, over the other.
pub(super) const GEM_ROCK: Trick = Trick {
    left: &[(GEM_LEANT_LEFT, 260), (GEM, 80), (GEM_LEANT_RIGHT, 260)],
    right: &[(GEM_LEANT_RIGHT, 260), (GEM, 80), (GEM_LEANT_LEFT, 260)],
};
/// Its facet opening tall, twice — a pulse of light in the stone.
const GEM_FACET_TALL: Art = &[GEM[0], "▝▀██▂██▀▘", GEM[2]];
pub(super) const GEM_PULSE: Trick =
    Trick::both(&[(GEM_FACET_TALL, 140), (GEM, 100), (GEM_FACET_TALL, 140)]);
/// A spark in each corner the stone leaves bare — top right, bottom right,
/// bottom left, top left — as a point, a glint and a star (the `sparkle`
/// spinner's own glyphs, `docs/spinner.md`).
const GEM_NE: [Art; 3] = [
    &["  ▄▟█▙▄ ·", GEM[1], GEM[2]],
    &["  ▄▟█▙▄ ✢", GEM[1], GEM[2]],
    &["  ▄▟█▙▄ ✶", GEM[1], GEM[2]],
];
const GEM_SE: [Art; 3] = [
    &[GEM[0], GEM[1], "   ▝▀▘ ·"],
    &[GEM[0], GEM[1], "   ▝▀▘ ✢"],
    &[GEM[0], GEM[1], "   ▝▀▘ ✶"],
];
const GEM_SW: [Art; 3] = [
    &[GEM[0], GEM[1], " · ▝▀▘"],
    &[GEM[0], GEM[1], " ✢ ▝▀▘"],
    &[GEM[0], GEM[1], " ✶ ▝▀▘"],
];
const GEM_NW: [Art; 3] = [
    &["· ▄▟█▙▄", GEM[1], GEM[2]],
    &["✢ ▄▟█▙▄", GEM[1], GEM[2]],
    &["✶ ▄▟█▙▄", GEM[1], GEM[2]],
];
/// A spark that grows to a star and fades, in one corner.
const fn twinkle(corner: [Art; 3]) -> [Frame; 5] {
    [
        (corner[0], 70),
        (corner[1], 70),
        (corner[2], 120),
        (corner[1], 70),
        (corner[0], 70),
    ]
}
/// A star that flashes up and down, quicker, in one corner.
const fn sparkle(corner: [Art; 3]) -> [Frame; 3] {
    [(corner[1], 60), (corner[2], 90), (corner[1], 60)]
}
/// A spark twinkles by its top corner.
pub(super) const GEM_TWINKLE_UP: Trick = Trick {
    left: &twinkle(GEM_NE),
    right: &twinkle(GEM_NW),
};
/// A spark twinkles by its point.
pub(super) const GEM_TWINKLE_DOWN: Trick = Trick {
    left: &twinkle(GEM_SW),
    right: &twinkle(GEM_SE),
};
/// A spark by its top corner, then one by the opposite corner below.
pub(super) const GEM_TWINKLE_BOTH: Trick = Trick {
    left: &concat_frames::<11>(&[&twinkle(GEM_NE), &[(GEM, 160)], &twinkle(GEM_SW)]),
    right: &concat_frames::<11>(&[&twinkle(GEM_NW), &[(GEM, 160)], &twinkle(GEM_SE)]),
};
/// A star flashes in every corner in turn, round the stone.
pub(super) const GEM_SPARKLE_ROUND: Trick = Trick {
    left: &concat_frames::<12>(&[
        &sparkle(GEM_NE),
        &sparkle(GEM_SE),
        &sparkle(GEM_SW),
        &sparkle(GEM_NW),
    ]),
    right: &concat_frames::<12>(&[
        &sparkle(GEM_NW),
        &sparkle(GEM_SW),
        &sparkle(GEM_SE),
        &sparkle(GEM_NE),
    ]),
};

/// `parts` laid end to end — `N` frames in all.
const fn concat_frames<const N: usize>(parts: &[&[Frame]]) -> [Frame; N] {
    let mut out: [Frame; N] = [(GEM, 0); N];
    let (mut part, mut at) = (0, 0);
    while part < parts.len() {
        let mut frame = 0;
        while frame < parts[part].len() {
            out[at] = parts[part][frame];
            at += 1;
            frame += 1;
        }
        part += 1;
    }
    assert!(at == N, "the parts make up N frames");
    out
}

// --- The light. Each step is a glow level in percent and its hold. ---

/// A glow swells over the whole mascot and fades the way it came.
const GLOW: &[(u8, u64)] = &[
    (15, 60),
    (30, 60),
    (45, 60),
    (60, 60),
    (45, 60),
    (30, 60),
    (15, 60),
];
/// The gem's signature: it catches the light — a flash to full strength,
/// dark, and a flash again.
const FLASH: &[(u8, u64)] = &[
    (50, 40),
    (100, 70),
    (50, 40),
    (0, 110),
    (50, 40),
    (100, 70),
    (50, 40),
];

/// What a body moved whole looks like: its resting art with every half cell
/// moved together, which the quadrant glyphs draw exactly — and its outer
/// feet, lifted. `None` where the art leaves no room for the move: the
/// sprout stands on the block's floor, the bloom fills it from side to side.
#[derive(Clone, Copy)]
struct Body {
    /// Half a row lower, its eyes squeezed shut: a happy bounce.
    low_shut: Option<Art>,
    /// Half a column to the left, and to the right: a wiggle.
    leant: Option<[Art; 2]>,
    /// Leant out and looking the same way, left and right: a peek.
    peeking: Option<[Art; 2]>,
    /// Half a row lower and half a column to the left, and to the right: a
    /// dance step.
    dipped: Option<[Art; 2]>,
    /// The outer foot on the left lifted, and on the right: a tap.
    foot_up: Option<[Art; 2]>,
    /// Turning about on the spot: three-quarters on — narrower, its eyes
    /// closer together — and nearly side-on. Not a shift but a squeeze
    /// toward its middle, its top and its feet where they stand; edge-on
    /// every mascot is the same sliver ([`EDGE_ON`]).
    turned: Option<[Art; 2]>,
}

impl Body {
    /// A body with room for none of it.
    const NONE: Self = Self {
        low_shut: None,
        leant: None,
        peeking: None,
        dipped: None,
        foot_up: None,
        turned: None,
    };
}

/// Any mascot edge-on: one cell wide, top to toe — there is nothing of it
/// left to tell it by.
const EDGE_ON: Art = &["    █", "    █", "    ▀"];

/// A move only one body makes, frame by frame: as written, and the same
/// move the other way round — for a move with no side, the same frames.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Trick {
    left: &'static [Frame],
    right: &'static [Frame],
}

impl Trick {
    /// A trick with no side: the same either way round.
    const fn both(frames: &'static [Frame]) -> Self {
        Self {
            left: frames,
            right: frames,
        }
    }

    /// Whether the other way round is another move — its mirror image.
    #[cfg(test)]
    pub(super) fn is_sided(&self) -> bool {
        self.left != self.right
    }
}

impl Mascot {
    /// Where this mascot's eyes are, as (art row, column), left then right —
    /// the cells its resting art punches a half-cell hole in. The gem has no
    /// eyes: its one centre facet stands in for one.
    const fn eye_cells(self) -> &'static [(usize, usize)] {
        match self {
            Self::Crest | Self::Bloom | Self::Sprout | Self::Twin => &[(1, 2), (1, 6)],
            Self::Skiter => &[(0, 2), (0, 6)],
            Self::Gem => &[(1, 4)],
        }
    }

    /// Whether this mascot has a pair of eyes — to wink one of, to cross.
    const fn has_two_eyes(self) -> bool {
        self.eye_cells().len() == 2
    }

    /// Whether its eyes can be half-lidded: an eye in its cell's upper half
    /// closes from below through `▆`; one in the lower half would close from
    /// above, and the block elements have no glyph for that.
    const fn has_lids(self) -> bool {
        !matches!(self, Self::Sprout | Self::Skiter)
    }

    /// The body it sleeps in ([`Gesture::Doze`]): the crest's frill half
    /// down, the bloom's head to one side, the sprout's leaf bent, one of
    /// the twin's ears flat. The skitterer sleeps as it stands.
    const fn asleep(self) -> Art {
        match self {
            Self::Crest => CREST_HALF,
            Self::Bloom => BLOOM_TILT_LEFT,
            Self::Sprout => SPROUT_LEAN_LEFT,
            Self::Twin => TWIN_LEFT_FLAT,
            Self::Skiter | Self::Gem => self.art(),
        }
    }

    /// How this mascot sleeps: the still it nods off through, and the two it
    /// breathes between — out, sagged, then in, risen. The crest's frill
    /// sinks and rises with its breath, the bloom's head swells, the
    /// sprout's leaf droops, the twin's ears half fold, the skitterer sinks
    /// onto its legs; a gem has no breath, and glows faintly instead. Its
    /// eyes are shut in both.
    fn slumber(self) -> [MascotPose; 3] {
        use Eye::{Lid, Open, Shut};
        let pose = |art: Art, eyes: Eye| MascotPose::drawn(self, art, eyes.both());
        match self {
            Self::Crest => [
                pose(CREST_HALF, Lid),
                pose(CREST_HALF, Shut),
                pose(CREST, Shut),
            ],
            Self::Bloom => [
                pose(BLOOM, Lid),
                pose(BLOOM, Shut),
                pose(BLOOM_SWELLING, Shut),
            ],
            // No lid to droop: its leaf sags first.
            Self::Sprout => [
                pose(SPROUT_LEAN_LEFT, Open),
                pose(SPROUT_LEAN_LEFT, Shut),
                pose(SPROUT, Shut),
            ],
            Self::Twin => [
                pose(TWIN_EARS_HALF, Lid),
                pose(TWIN_EARS_HALF, Shut),
                pose(TWIN, Shut),
            ],
            // Its eyes shut where it stands, and then it sinks — the low
            // art's eyes are drawn shut, half a cell from where they rest.
            Self::Skiter => [
                pose(SKITER, Shut),
                pose(SKITER_LOW_SHUT, Open),
                pose(SKITER, Shut),
            ],
            Self::Gem => [
                pose(GEM, Lid),
                pose(GEM, Shut),
                MascotPose {
                    glow: SLEEP_GLOW,
                    ..pose(GEM, Shut)
                },
            ],
        }
    }

    /// How long it takes to nod off, in milliseconds: a lid's droop, or —
    /// with no lid — the sag.
    const fn nod_ms(self) -> u64 {
        if self.has_lids() { NOD_MS } else { SAG_MS }
    }

    /// The stills of `gesture` as this mascot makes it, in order — none at
    /// all for a gesture its body has no way to make. A gesture starts from
    /// the resting art and the schedule returns to it after, so the stills
    /// hold only the moves themselves.
    #[must_use]
    pub fn stills(self, gesture: Gesture) -> Vec<Still> {
        match gesture {
            Gesture::Glint(side) => self.glint_stills(side),
            Gesture::Prism(side) => self.prism_stills(side),
            Gesture::Ripple => self.ripple_stills(),
            Gesture::Glow => self.light_stills(GLOW),
            // What a cut gem does is catch the light: its signature is that.
            Gesture::Signature if matches!(self, Self::Gem) => self.light_stills(FLASH),
            // The gem has no eyes to look about with: its facet slides.
            Gesture::Glance(side) if !self.has_two_eyes() => {
                self.body_stills(GEM_TURN, matches!(side, Side::Right))
            }
            Gesture::Blink
            | Gesture::Wink(_)
            | Gesture::Glance(_)
            | Gesture::Look(_)
            | Gesture::Dart(_)
            | Gesture::Cross
            | Gesture::Widen
            | Gesture::Squint
            | Gesture::Huh(_)
            | Gesture::Doze => self.look_stills(gesture),
            Gesture::HappyHop
            | Gesture::Wiggle(_)
            | Gesture::Peek(_)
            | Gesture::Dance(_)
            | Gesture::Twirl
            | Gesture::Tap(_) => self.whole_body_stills(gesture),
            Gesture::Signature
            | Gesture::Flourish(_)
            | Gesture::Hop
            | Gesture::Wave(_)
            | Gesture::Cheer
            | Gesture::Patter => self.body_stills(self.body_frames(gesture), false),
        }
    }

    /// The stills of `trick` as this mascot plays it — `flipped`, the other
    /// way round.
    pub(super) fn trick_stills(self, trick: &Trick, flipped: bool) -> Vec<Still> {
        self.body_stills(if flipped { trick.right } else { trick.left }, false)
    }

    /// The frames of a move of the body as this mascot makes it — none for a
    /// move this body cannot make.
    const fn body_frames(self, gesture: Gesture) -> &'static [Frame] {
        match (self, gesture) {
            (Self::Crest, Gesture::Signature) => CREST_FLARE,
            (Self::Crest, Gesture::Flourish(Side::Left)) => CREST_RIPPLE_LEFT,
            (Self::Crest, Gesture::Flourish(Side::Right)) => CREST_RIPPLE_RIGHT,
            (Self::Crest, Gesture::Hop) => CREST_HOP,
            (Self::Crest, Gesture::Wave(Side::Left)) => CREST_WAVE_LEFT,
            (Self::Crest, Gesture::Wave(Side::Right)) => CREST_WAVE_RIGHT,
            (Self::Crest, Gesture::Cheer) => CREST_CHEER,
            (Self::Crest, Gesture::Patter) => CREST_PATTER,
            (Self::Bloom, Gesture::Signature) => BLOOM_SWELL,
            (Self::Bloom, Gesture::Flourish(Side::Left)) => BLOOM_WOBBLE_LEFT,
            (Self::Bloom, Gesture::Flourish(Side::Right)) => BLOOM_WOBBLE_RIGHT,
            (Self::Bloom, Gesture::Hop) => BLOOM_HOP,
            (Self::Bloom, Gesture::Wave(_)) => BLOOM_FLAP,
            (Self::Bloom, Gesture::Cheer) => BLOOM_CHEER,
            (Self::Bloom, Gesture::Patter) => BLOOM_PATTER,
            (Self::Sprout, Gesture::Signature) => SPROUT_SWAY,
            (Self::Sprout, Gesture::Flourish(_)) => SPROUT_UNFURL,
            (Self::Sprout, Gesture::Wave(Side::Left)) => SPROUT_WAVE_LEFT,
            (Self::Sprout, Gesture::Wave(Side::Right)) => SPROUT_WAVE_RIGHT,
            (Self::Sprout, Gesture::Cheer) => SPROUT_CHEER,
            (Self::Sprout, Gesture::Patter) => SPROUT_PATTER,
            (Self::Twin, Gesture::Signature) => TWIN_FLICK,
            (Self::Twin, Gesture::Flourish(_)) => TWIN_SPLAY,
            (Self::Twin, Gesture::Hop) => TWIN_HOP,
            (Self::Twin, Gesture::Cheer) => TWIN_CHEER,
            (Self::Twin, Gesture::Patter) => TWIN_PATTER,
            (Self::Skiter, Gesture::Signature) => SKITER_SKITTER,
            (Self::Skiter, Gesture::Flourish(Side::Left)) => SKITER_SCUTTLE_LEFT,
            (Self::Skiter, Gesture::Flourish(Side::Right)) => SKITER_SCUTTLE_RIGHT,
            (Self::Skiter, Gesture::Hop) => SKITER_HOP,
            (Self::Skiter, Gesture::Wave(_)) => SKITER_CLAWS,
            (Self::Skiter, Gesture::Cheer) => SKITER_CHEER,
            (Self::Gem, Gesture::Flourish(_)) => GEM_SPIN,
            (Self::Gem, Gesture::Hop) => GEM_FLOAT,
            _ => &[],
        }
    }

    /// This mascot's body moved whole ([`Body`]).
    const fn body(self) -> Body {
        match self {
            Self::Crest => CREST_BODY,
            Self::Bloom => BLOOM_BODY,
            Self::Sprout => SPROUT_BODY,
            Self::Twin => TWIN_BODY,
            Self::Skiter => SKITER_BODY,
            Self::Gem => GEM_BODY,
        }
    }

    /// The stills of a move of the whole body — one choreography for every
    /// mascot, drawn in each one's own [`Body`]: a happy hop's three bounces,
    /// a wiggle's leans, a peek's look and lean, a dance's dips, a twirl's
    /// turn, a tap's feet. Nothing for a move its art leaves no room for.
    fn whole_body_stills(self, gesture: Gesture) -> Vec<Still> {
        let body = self.body();
        let rest = self.art();
        let open = Eye::Open.both();
        // A pair drawn left then right, as (this side's, the other's).
        let sides = |pair: [Art; 2], side: Side| match side {
            Side::Left => (pair[0], pair[1]),
            Side::Right => (pair[1], pair[0]),
        };
        // Two poses by turns, `beat` at rest between them: this, other,
        // this, other.
        let by_turns = |(this, other): (Art, Art), ms: u64, beat: Option<u64>| {
            let mut steps = Vec::new();
            for (index, art) in [this, other, this, other].into_iter().enumerate() {
                if index > 0
                    && let Some(beat) = beat
                {
                    steps.push((rest, open, beat));
                }
                steps.push((art, open, ms));
            }
            steps
        };
        let steps: Vec<(Art, [Eye; 2], u64)> = match gesture {
            Gesture::HappyHop => body.low_shut.map_or_else(Vec::new, |low| {
                vec![
                    (low, open, BOUNCE_MS),
                    (rest, open, UPRIGHT_MS),
                    (low, open, BOUNCE_MS),
                    (rest, open, UPRIGHT_MS),
                    (low, open, BOUNCE_MS),
                ]
            }),
            Gesture::Wiggle(side) => body
                .leant
                .map_or_else(Vec::new, |pair| by_turns(sides(pair, side), SWAY_MS, None)),
            Gesture::Peek(side) => body.peeking.map_or_else(Vec::new, |pair| {
                let look = side.look().both();
                vec![
                    (rest, look, PEEK_LOOK_MS),
                    (sides(pair, side).0, open, PEEK_MS),
                    (rest, look, PEEK_LOOK_MS),
                ]
            }),
            Gesture::Dance(side) => body.dipped.map_or_else(Vec::new, |pair| {
                by_turns(sides(pair, side), DANCE_STEP_MS, Some(DANCE_BEAT_MS))
            }),
            Gesture::Tap(side) => body.foot_up.map_or_else(Vec::new, |pair| {
                by_turns(sides(pair, side), TAP_MS, Some(TAP_BEAT_MS))
            }),
            // Round to edge-on and back the way it went.
            Gesture::Twirl => body.turned.map_or_else(Vec::new, |[narrow, thin]| {
                vec![
                    (narrow, open, TURN_MS),
                    (thin, open, SIDE_ON_MS),
                    (EDGE_ON, open, EDGE_ON_MS),
                    (thin, open, SIDE_ON_MS),
                    (narrow, open, TURN_MS),
                ]
            }),
            _ => Vec::new(),
        };
        steps
            .into_iter()
            .map(|(art, eyes, ms)| Still {
                pose: MascotPose::drawn(self, art, eyes),
                hold: Duration::from_millis(ms),
            })
            .collect()
    }

    /// `frames` as stills, eyes as the art draws them — `backwards`, last
    /// frame first.
    fn body_stills(self, frames: &[Frame], backwards: bool) -> Vec<Still> {
        let mut stills: Vec<Still> = frames
            .iter()
            .map(|&(art, ms)| Still {
                pose: MascotPose::drawn(self, art, Eye::Open.both()),
                hold: Duration::from_millis(ms),
            })
            .collect();
        if backwards {
            stills.reverse();
        }
        stills
    }

    /// The stills of a look: the eyes' states laid over the resting art —
    /// one choreography for every mascot, the glyphs each eye's own
    /// ([`Eye::glyph`]). A doze alone moves the body too, which sags while
    /// it sleeps. Nothing for a look that takes two eyes from a mascot with
    /// one.
    fn look_stills(self, gesture: Gesture) -> Vec<Still> {
        use Eye::{Lid, Open, Shut, Wide};
        let rest = self.art();
        let two = self.has_two_eyes();
        let steps: Vec<(Art, [Eye; 2], u64)> = match gesture {
            Gesture::Blink if self.has_lids() => vec![
                (rest, Lid.both(), LID_MS),
                (rest, Shut.both(), SHUT_MS),
                (rest, Lid.both(), LID_MS),
            ],
            Gesture::Blink => vec![(rest, Shut.both(), CUT_MS)],
            Gesture::Wink(side) if two => {
                let one = |eye: Eye| match side {
                    Side::Left => [eye, Open],
                    Side::Right => [Open, eye],
                };
                if self.has_lids() {
                    vec![
                        (rest, one(Lid), LID_MS),
                        (rest, one(Shut), WINK_MS),
                        (rest, one(Lid), LID_MS),
                    ]
                } else {
                    vec![(rest, one(Shut), WINK_CUT_MS)]
                }
            }
            Gesture::Glance(side) if two => vec![
                (rest, side.look().both(), LOOK_MS),
                (rest, Open.both(), CENTRE_MS),
                (rest, side.other().look().both(), LOOK_MS),
            ],
            Gesture::Look(side) if two => vec![(rest, side.look().both(), GAZE_MS)],
            Gesture::Dart(side) => vec![
                (rest, side.look().both(), DART_MS),
                (rest, side.other().look().both(), DART_MS),
                (rest, side.look().both(), DART_MS),
                (rest, side.other().look().both(), DART_MS),
            ],
            Gesture::Cross if two => vec![(rest, [Eye::Right, Eye::Left], CROSS_MS)],
            Gesture::Widen => vec![(rest, Wide.both(), WIDE_MS)],
            Gesture::Squint if self.has_lids() => vec![(rest, Lid.both(), SQUINT_MS)],
            Gesture::Huh(side) if two && self.has_lids() => {
                let eyes = match side {
                    Side::Left => [Wide, Lid],
                    Side::Right => [Lid, Wide],
                };
                vec![(rest, eyes, HUH_MS)]
            }
            Gesture::Doze if two => {
                let asleep = self.asleep();
                if self.has_lids() {
                    vec![
                        (asleep, Lid.both(), NOD_MS),
                        (asleep, Shut.both(), SLEEP_MS),
                        (rest, Wide.both(), START_MS),
                    ]
                } else if asleep == rest {
                    vec![
                        (rest, Shut.both(), SOUND_SLEEP_MS),
                        (rest, Wide.both(), START_MS),
                    ]
                } else {
                    vec![
                        (asleep, Open.both(), SAG_MS),
                        (asleep, Shut.both(), SLEEP_MS),
                        (rest, Wide.both(), START_MS),
                    ]
                }
            }
            _ => Vec::new(),
        };
        steps
            .into_iter()
            .map(|(art, eyes, ms)| Still {
                pose: MascotPose::drawn(self, art, eyes),
                hold: Duration::from_millis(ms),
            })
            .collect()
    }

    /// A glint's stills over the resting art: the band's centre stepping one
    /// column a still across every position that lights a glyph
    /// ([`MascotPose::light`]) — from the first to light one to the last, so
    /// no still is a frame drawn for nothing. It enters from `side`: from
    /// the left it travels right, from the right the same sweep backwards.
    fn glint_stills(self, side: Side) -> Vec<Still> {
        let lit = |centre: i8| MascotPose {
            glint: Some(centre),
            ..MascotPose::rest(self)
        };
        self.sweep_stills(side, lit, MascotPose::is_lit, GLINT_STEP_MS)
    }

    /// A rainbow band's stills over the resting art: the glint's sweep, a
    /// band of colour where that is one of light ([`MascotPose::hue`]) —
    /// every position that tints a glyph, a column a still.
    fn prism_stills(self, side: Side) -> Vec<Still> {
        let tinted = |centre: i8| MascotPose {
            prism: Some(centre),
            ..MascotPose::rest(self)
        };
        self.sweep_stills(side, tinted, MascotPose::is_tinted, PRISM_STEP_MS)
    }

    /// The stills of a band crossing the block: `band(centre)` for every
    /// centre at which it `shows`, a column a still held `ms` — entering
    /// from `side`.
    fn sweep_stills(
        self,
        side: Side,
        band: impl Fn(i8) -> MascotPose,
        shows: impl Fn(&MascotPose) -> bool,
        ms: u64,
    ) -> Vec<Still> {
        // A band reaches a few columns past either edge of the block (its
        // half width, plus the lean); twice the block either way is clear of
        // it for any art this small.
        let width = i8::try_from(self.art_width()).unwrap_or(i8::MAX / 4);
        let mut stills: Vec<Still> = (-width..=width.saturating_mul(2))
            .map(band)
            .filter(shows)
            .map(|pose| Still {
                pose,
                hold: Duration::from_millis(ms),
            })
            .collect();
        if matches!(side, Side::Right) {
            stills.reverse();
        }
        stills
    }

    /// A ripple's stills over the resting art: the ring a column further
    /// from the block's middle a still, from the middle itself until it has
    /// passed the last glyph.
    fn ripple_stills(self) -> Vec<Still> {
        (0..=u8::MAX)
            .map(|radius| MascotPose {
                ripple: Some(radius),
                ..MascotPose::rest(self)
            })
            .take_while(MascotPose::is_lit)
            .map(|pose| Still {
                pose,
                hold: Duration::from_millis(RIPPLE_STEP_MS),
            })
            .collect()
    }

    /// The resting art glowing through `levels` — each a strength in percent
    /// and its hold in milliseconds, 0 the mascot dark between two flashes.
    fn light_stills(self, levels: &[(u8, u64)]) -> Vec<Still> {
        levels
            .iter()
            .map(|&(glow, ms)| Still {
                pose: MascotPose {
                    glow,
                    ..MascotPose::rest(self)
                },
                hold: Duration::from_millis(ms),
            })
            .collect()
    }
}

/// One beat of an act: a gesture, a trick, or a rest of so many
/// milliseconds between two of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Beat {
    Do(Gesture),
    /// A move only this mascot's body makes ([`Trick`]), played the way
    /// round the rest of the act is.
    Trick(&'static Trick),
    Rest(u64),
}

/// One thing a mascot does in a bar: a gesture, or a short phrase of them.
/// A sided gesture is written one way round and played either
/// ([`Gesture::mirrored`]) on the flip of a coin.
type Act = &'static [Beat];

/// Bar 0's act: a glint crosses the mascot, it makes its signature move, and
/// it blinks — about two seconds of hello, the same at every launch.
pub(super) const GREETING: Act = &[
    Beat::Do(Gesture::Glint(Side::Left)),
    Beat::Rest(240),
    Beat::Do(Gesture::Signature),
    Beat::Rest(420),
    Beat::Do(Gesture::Blink),
];

const BLINK: Beat = Beat::Do(Gesture::Blink);
const HOP_TWICE: Act = &[
    Beat::Do(Gesture::Hop),
    Beat::Rest(110),
    Beat::Do(Gesture::Hop),
];
const HAPPY_HOP: Act = &[Beat::Do(Gesture::HappyHop)];
const CHEER: Act = &[Beat::Do(Gesture::Cheer), Beat::Rest(300), BLINK];
/// A wave from an arm, and a wink from the eye beside it.
const WAVE_AND_WINK: Act = &[
    Beat::Do(Gesture::Wave(Side::Right)),
    Beat::Rest(180),
    Beat::Do(Gesture::Wink(Side::Right)),
];
/// A wave of both arms has no side to wink on.
const WAVE: Act = &[Beat::Do(Gesture::Wave(Side::Right)), Beat::Rest(200), BLINK];
const SIGNATURE: Act = &[Beat::Do(Gesture::Signature)];
const FLOURISH: Act = &[Beat::Do(Gesture::Flourish(Side::Left))];
const PATTER: Act = &[Beat::Do(Gesture::Patter)];
const TAP: Act = &[Beat::Do(Gesture::Tap(Side::Left))];
const WIGGLE: Act = &[Beat::Do(Gesture::Wiggle(Side::Left))];
const PEEK: Act = &[Beat::Do(Gesture::Peek(Side::Left))];
const DANCE: Act = &[Beat::Do(Gesture::Dance(Side::Left))];
/// Round it goes — and its eyes cross, and it blinks them straight.
const TWIRL: Act = &[
    Beat::Do(Gesture::Twirl),
    Beat::Rest(160),
    Beat::Do(Gesture::Cross),
    Beat::Rest(220),
    BLINK,
];
const GLOW_ACT: Act = &[Beat::Do(Gesture::Glow)];
const RIPPLE: Act = &[Beat::Do(Gesture::Ripple)];
const PRISM: Act = &[Beat::Do(Gesture::Prism(Side::Left))];
const GLINT: Act = &[Beat::Do(Gesture::Glint(Side::Left))];

/// Started awake, it blinks the sleep out of its eyes — twice. The **late**
/// look ([`Mascot::late`]): it closes every list it is on.
const DOZE: Act = &[
    Beat::Do(Gesture::Doze),
    Beat::Rest(260),
    BLINK,
    Beat::Rest(150),
    BLINK,
];

/// The looks of a mascot with two eyes and lids: what its face does while
/// its body is still. Only the first is a bare blink — the rest of its
/// blinking is punctuation, the close of a pulled face, of a doze, of a
/// cheer.
const LOOKS: &[Act] = &[
    &[BLINK],
    &[Beat::Do(Gesture::Glance(Side::Left))],
    &[Beat::Do(Gesture::Look(Side::Left))],
    &[Beat::Do(Gesture::Wink(Side::Left))],
    &[Beat::Do(Gesture::Dart(Side::Left))],
    &[Beat::Do(Gesture::Cross), Beat::Rest(220), BLINK],
    &[Beat::Do(Gesture::Widen), Beat::Rest(180), BLINK],
    &[Beat::Do(Gesture::Squint)],
    &[Beat::Do(Gesture::Huh(Side::Left))],
    DOZE,
];

/// The looks of a mascot whose eyes have no lid to narrow.
const LIDLESS_LOOKS: &[Act] = &[
    &[BLINK],
    &[Beat::Do(Gesture::Glance(Side::Left))],
    &[Beat::Do(Gesture::Look(Side::Left))],
    &[Beat::Do(Gesture::Wink(Side::Left))],
    &[Beat::Do(Gesture::Dart(Side::Left))],
    &[Beat::Do(Gesture::Cross), Beat::Rest(220), BLINK],
    &[Beat::Do(Gesture::Widen), Beat::Rest(180), BLINK],
    DOZE,
];

/// The gem's looks: all its one facet can do.
const GEM_LOOKS: &[Act] = &[
    &[BLINK],
    &[Beat::Do(Gesture::Glance(Side::Left))],
    &[Beat::Do(Gesture::Dart(Side::Left))],
    &[Beat::Do(Gesture::Widen)],
    &[Beat::Do(Gesture::Squint)],
    &[Beat::Trick(&GEM_PULSE)],
];

const CREST_MOVES: &[Act] = &[
    SIGNATURE,
    FLOURISH,
    HOP_TWICE,
    HAPPY_HOP,
    CHEER,
    WAVE_AND_WINK,
    PATTER,
    TAP,
    WIGGLE,
    PEEK,
    DANCE,
    TWIRL,
    &[Beat::Trick(&CREST_DUCK)],
    GLOW_ACT,
    RIPPLE,
    PRISM,
    GLINT,
];
const BLOOM_MOVES: &[Act] = &[
    SIGNATURE,
    FLOURISH,
    HOP_TWICE,
    HAPPY_HOP,
    CHEER,
    WAVE,
    PATTER,
    TAP,
    &[Beat::Trick(&BLOOM_SEESAW)],
    &[Beat::Trick(&BLOOM_SHY), Beat::Rest(200), BLINK],
    &[Beat::Trick(&BLOOM_FLUTTER)],
    TWIRL,
    GLOW_ACT,
    RIPPLE,
    PRISM,
    GLINT,
];
const SPROUT_MOVES: &[Act] = &[
    SIGNATURE,
    FLOURISH,
    &[Beat::Trick(&SPROUT_LEAF)],
    &[Beat::Trick(&SPROUT_GROW)],
    CHEER,
    WAVE_AND_WINK,
    PATTER,
    WIGGLE,
    PEEK,
    TWIRL,
    GLOW_ACT,
    RIPPLE,
    PRISM,
    GLINT,
];
const TWIN_MOVES: &[Act] = &[
    SIGNATURE,
    FLOURISH,
    &[Beat::Trick(&TWIN_EAR_WIGGLE)],
    &[Beat::Trick(&TWIN_EAR_SWAY)],
    &[Beat::Trick(&TWIN_DROOP)],
    HOP_TWICE,
    HAPPY_HOP,
    CHEER,
    PATTER,
    TAP,
    WIGGLE,
    PEEK,
    DANCE,
    TWIRL,
    GLOW_ACT,
    RIPPLE,
    PRISM,
    GLINT,
];
const SKITER_MOVES: &[Act] = &[
    SIGNATURE,
    FLOURISH,
    &[Beat::Trick(&SKITER_LEG_WAVE)],
    &[Beat::Trick(&SKITER_STRETCH)],
    HOP_TWICE,
    HAPPY_HOP,
    CHEER,
    WAVE,
    PEEK,
    DANCE,
    TWIRL,
    GLOW_ACT,
    RIPPLE,
    PRISM,
    GLINT,
];
const GEM_MOVES: &[Act] = &[
    SIGNATURE,
    FLOURISH,
    &[Beat::Do(Gesture::Hop)],
    &[Beat::Trick(&GEM_TWINKLE_UP)],
    &[Beat::Trick(&GEM_TWINKLE_DOWN)],
    &[Beat::Trick(&GEM_TWINKLE_BOTH)],
    &[Beat::Trick(&GEM_SPARKLE_ROUND)],
    &[Beat::Trick(&GEM_ROCK)],
    WIGGLE,
    DANCE,
    GLOW_ACT,
    RIPPLE,
    PRISM,
    GLINT,
];

/// How a mascot notices the user: its eyes go wide, and it is glad — a
/// happy hop.
const NOTICE: Act = &[
    Beat::Do(Gesture::Widen),
    Beat::Rest(80),
    Beat::Do(Gesture::HappyHop),
];
/// The sprout has no room to hop: it throws its arms up.
const SPROUT_NOTICE: Act = &[
    Beat::Do(Gesture::Widen),
    Beat::Rest(80),
    Beat::Do(Gesture::Cheer),
];
/// The gem, with nothing to hop on, sparkles all round.
const GEM_NOTICE: Act = &[
    Beat::Do(Gesture::Widen),
    Beat::Rest(80),
    Beat::Trick(&GEM_SPARKLE_ROUND),
];

impl Mascot {
    /// What this mascot's body does between looks: its signature, its
    /// flourish, its tricks, and whatever else it has the room and the limbs
    /// for — and the light on it. Every act here moves more than the eyes.
    /// The signature leads the list and the glint closes it: the two the
    /// greeting has just shown, which the first deal does not open on
    /// ([`greeted`]).
    pub(super) const fn moves(self) -> &'static [Act] {
        match self {
            Self::Crest => CREST_MOVES,
            Self::Bloom => BLOOM_MOVES,
            Self::Sprout => SPROUT_MOVES,
            Self::Twin => TWIN_MOVES,
            Self::Skiter => SKITER_MOVES,
            Self::Gem => GEM_MOVES,
        }
    }

    /// What this mascot's eyes do between moves. The bare blink leads the
    /// list: it is what the greeting has just closed on ([`greeted`]).
    pub(super) const fn looks(self) -> &'static [Act] {
        if !self.has_two_eyes() {
            GEM_LOOKS
        } else if self.has_lids() {
            LOOKS
        } else {
            LIDLESS_LOOKS
        }
    }

    /// Which of its acts of `kind` sits out the first deal ([`dealt`]): the
    /// doze — a mascot does not nod off the moment it has said hello, only
    /// once it has idled a while. `None` for a kind with no such act.
    pub(super) fn late(self, kind: Kind) -> Option<usize> {
        match kind {
            Kind::Move => None,
            Kind::Look => self
                .looks()
                .iter()
                .position(|act| act.contains(&Beat::Do(Gesture::Doze))),
        }
    }

    /// What this mascot does the moment it notices the user — the moment an
    /// empty composer takes its first character, or a key wakes it: eyes
    /// wide, then glad ([`mascot_motion_attended`]).
    pub(super) const fn notice(self) -> Act {
        match self {
            Self::Sprout => SPROUT_NOTICE,
            Self::Gem => GEM_NOTICE,
            _ => NOTICE,
        }
    }
}

/// The two kinds of act the schedule alternates between
/// ([`Mascot::moves`], [`Mascot::looks`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Move,
    Look,
}

/// A well-mixed 64 bits for bar `bar` of the schedule `seed` names
/// (splitmix64's finaliser over the pair) — what scatters the acts' starts
/// and deals their order, with no state to carry from one bar to the next.
const fn mix(seed: u64, bar: u64) -> u64 {
    let mut z = seed ^ bar.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The order cycle `cycle` deals `count` acts of `kind` in: a shuffle
/// (Fisher–Yates) drawn from the seed, the kind and the cycle alone.
fn shuffled(seed: u64, kind: Kind, cycle: u64, count: usize) -> Vec<usize> {
    // Moves and looks are dealt from two decks; a salt keeps one seed from
    // shuffling both alike.
    let salt = match kind {
        Kind::Move => 0x6D6F_7665,
        Kind::Look => 0x6C6F_6F6B,
    };
    let key = mix(seed ^ salt, cycle);
    let mut order: Vec<usize> = (0..count).collect();
    for slot in (1..count).rev() {
        let pick = (mix(key, slot as u64) % (slot as u64 + 1)) as usize;
        order.swap(slot, pick);
    }
    order
}

/// The acts of `kind` the greeting has just shown, as places in a list of
/// `count`: it crossed the mascot with a glint, made the signature, and
/// closed on a blink. The signature leads every mascot's moves and the glint
/// closes them; the bare blink leads its looks.
const fn greeted(kind: Kind, count: usize) -> [usize; 2] {
    match kind {
        Kind::Move => [0, count.saturating_sub(1)],
        Kind::Look => [0, 0],
    }
}

/// `order` opening on its first act that is not `barred` — brought forward
/// in exchange for the act that led.
fn opening(mut order: Vec<usize>, barred: &[usize]) -> Vec<usize> {
    if let Some(open) = order.iter().position(|act| !barred.contains(act)) {
        order.swap(0, open);
    }
    order
}

/// Which of `count` acts of `kind` the schedule `seed` names plays on its
/// `turn`th turn of that kind, counted from the greeting.
///
/// The acts are dealt like a deck: every cycle of `count` turns is a fresh
/// shuffle that plays each act once, so a mascot goes through everything it
/// can do before any of it comes round again, and no act plays twice in a
/// row — within a cycle because each is dealt once, and across the join
/// between two because a cycle never opens on the act the last one closed
/// on: the first act it may open on is brought forward instead.
///
/// The first cycle has a join too, onto the **greeting**, and opens on
/// nothing the greeting has just shown ([`greeted`]) — so what follows the
/// greeting is always something new. And it leaves out the `late` act, if
/// there is one, which is in the deck from the second cycle on: the first
/// is `count - 1` turns long.
pub(super) fn dealt(seed: u64, kind: Kind, turn: u64, count: usize, late: Option<usize>) -> usize {
    let turns = (count as u64).max(1);
    let first_turns = if late.is_some() {
        turns.saturating_sub(1).max(1)
    } else {
        turns
    };
    let first = || {
        let mut order = shuffled(seed, kind, 0, count);
        order.retain(|&act| Some(act) != late);
        opening(order, &greeted(kind, count))
    };
    let (cycle, slot) = if turn < first_turns {
        (0, turn as usize)
    } else {
        let after = turn - first_turns;
        (1 + after / turns, (after % turns) as usize)
    };
    let order = match cycle {
        0 => first(),
        _ => {
            // Bringing an act forward moves one of a cycle's first two
            // (three, in the first), so from the second cycle on its last
            // act is its shuffle's own; the first cycle is dealt whole.
            let last = match cycle {
                1 => first(),
                _ => shuffled(seed, kind, cycle - 1, count),
            }
            .pop();
            opening(shuffled(seed, kind, cycle, count), last.as_slice())
        }
    };
    order.get(slot).copied().unwrap_or(0)
}

/// What bar `bar` plays, and whether its sided gestures are flipped. Bar 0
/// is the greeting; after it the bars take turns, a move then a look, each
/// the next act off its deck ([`dealt`]).
fn act_of(mascot: Mascot, seed: u64, bar: u64) -> (Act, bool) {
    if bar == 0 {
        return (GREETING, false);
    }
    let (kind, turn) = if bar % 2 == 1 {
        (Kind::Move, (bar - 1) / 2)
    } else {
        (Kind::Look, bar / 2 - 1)
    };
    let acts = match kind {
        Kind::Move => mascot.moves(),
        Kind::Look => mascot.looks(),
    };
    let act = acts[dealt(seed, kind, turn, acts.len(), mascot.late(kind))];
    // A high bit of the bar's own hash; its low bits scatter the start.
    (act, (mix(seed, bar) >> 47) & 1 == 1)
}

/// `act` as the poses it goes through and how long each is held, in
/// milliseconds — `flipped`, every sided gesture and trick the other way.
fn steps(mascot: Mascot, act: Act, flipped: bool) -> Vec<(MascotPose, u64)> {
    let rest = MascotPose::rest(mascot);
    let held = |stills: Vec<Still>| {
        stills.into_iter().map(|still| {
            let ms = u64::try_from(still.hold.as_millis()).unwrap_or(u64::MAX);
            (still.pose, ms)
        })
    };
    let mut steps = Vec::new();
    for beat in act {
        match *beat {
            Beat::Rest(ms) => steps.push((rest, ms)),
            Beat::Do(gesture) => {
                let gesture = if flipped { gesture.mirrored() } else { gesture };
                steps.extend(held(mascot.stills(gesture)));
            }
            Beat::Trick(trick) => steps.extend(held(mascot.trick_stills(trick, flipped))),
        }
    }
    steps
}

/// Lay a span ending on `end` drawing `pose` after `spans` — folded into the
/// last one when that draws the same.
fn lay(spans: &mut Vec<(u64, MascotPose)>, end: u64, pose: MascotPose) {
    match spans.last_mut() {
        Some((last_end, last)) if *last == pose => *last_end = end,
        _ => spans.push((end, pose)),
    }
}

/// Bar `bar` as spans — each the millisecond it ends on (within the bar) and
/// its pose — covering the whole bar, equal neighbours folded into one. It
/// opens and closes at rest.
fn bar_spans(mascot: Mascot, seed: u64, bar: u64) -> Vec<(u64, MascotPose)> {
    let rest = MascotPose::rest(mascot);
    let (act, flipped) = act_of(mascot, seed, bar);
    let steps = steps(mascot, act, flipped);
    let length: u64 = steps.iter().map(|&(_, ms)| ms).sum();
    let start = if bar == 0 {
        GREETING_MS
    } else {
        // Scattered over what the act leaves of its bar: a long one cannot
        // start as late as a blink can and still be over in time.
        let latest = ACT_LATEST_MS
            .min((BAR_MS - ACT_CLEAR_MS).saturating_sub(length))
            .max(ACT_EARLIEST_MS);
        ACT_EARLIEST_MS + mix(seed, bar) % (latest - ACT_EARLIEST_MS + 1)
    };
    debug_assert!(
        start + length <= BAR_MS - ACT_CLEAR_MS,
        "an act outruns its bar"
    );
    let mut spans: Vec<(u64, MascotPose)> = Vec::with_capacity(steps.len() + 2);
    let mut at = start;
    lay(&mut spans, at, rest);
    for (pose, ms) in steps {
        at += ms;
        lay(&mut spans, at, pose);
    }
    lay(&mut spans, BAR_MS, rest);
    spans
}

/// Where `mascot`'s motion stands `elapsed` after its banner appeared, on
/// the schedule `seed` names, with nobody at the keyboard: the pose to draw
/// and how long it holds (`docs/mascot-motion.md`).
///
/// Time is cut into bars of [`MOTION_BAR`]. Bar 0 plays the greeting
/// [`MOTION_GREETING_DELAY`] in; every later bar starts one act between
/// [`MOTION_ACT_EARLIEST`] and [`MOTION_ACT_LATEST`] in — a move and a look
/// by turns, each kind dealt in a freshly shuffled order every time the
/// mascot has been through all of it, the start and the side of a sided
/// gesture hashed from the seed and the bar's index. A bar opens and closes
/// at rest, and the hold of a closing rest runs on through the next bar's
/// opening one — so hopping by [`MascotMotion::holds`] always lands on a
/// pose that differs, and a resting mascot asks for nothing until its next
/// act. Left alone for [`MOTION_SLEEP_AFTER`] it falls asleep
/// ([`mascot_motion_attended`]).
#[must_use]
pub fn mascot_motion(mascot: Mascot, seed: u64, elapsed: Duration) -> MascotMotion {
    mascot_motion_attended(mascot, seed, elapsed, MascotAttention::default())
}

/// What the banner's mascot knows of the user — each moment measured, like
/// every time here, from the banner's first frame — and how long it will
/// wait for them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MascotAttention {
    /// When it last **noticed** the user: the moment typing began, or the
    /// moment a key woke it. It reacted then.
    pub noticed: Option<Duration>,
    /// When the user last touched the composer — typed, deleted, moved the
    /// caret. It stays awake its [`patience`](Self::patience) past that.
    pub stirred: Option<Duration>,
    /// How long it stays awake untouched — [`MOTION_SLEEP_AFTER`] for
    /// `None`; [`Duration::MAX`] is a mascot that never sleeps
    /// ([`mascot_patience`]).
    pub patience: Option<Duration>,
}

impl MascotAttention {
    /// Its patience in milliseconds.
    fn patience_ms(self) -> u64 {
        self.patience.map_or(SLEEP_AFTER_MS, millis)
    }
}

/// The patience a run asks of the mascot through
/// `ALTER_ZERO_MASCOT_SLEEP_SECS` — whole seconds, `0` for a mascot that
/// never sleeps — or `None`, the default, for a variable unset or unreadable
/// ([`MascotAttention::patience`]). The smoke suite sets a few seconds, so a
/// phase can watch it drop off and wake without waiting three minutes.
#[must_use]
pub fn mascot_patience(value: Option<&str>) -> Option<Duration> {
    match value?.trim().parse::<u64>().ok()? {
        0 => Some(Duration::MAX),
        seconds => Some(Duration::from_secs(seconds)),
    }
}

/// [`mascot_motion`] for a mascot with the user at the keyboard.
///
/// **Noticing.** Until [`noticed`](MascotAttention::noticed) its schedule is
/// untouched. At that moment it drops whatever it was doing — its sleep
/// included — and reacts (`Mascot::notice`: eyes wide, then glad); then it
/// rests until the next bar boundary and takes its schedule up again there,
/// the bars in between unplayed, so its next act still starts somewhere in
/// a bar's middle, never straight on the heels of the reaction.
///
/// **Sleeping.** Roused by its launch, by the bar it resumes on after a
/// notice, and by every touch of the composer
/// ([`stirred`](MascotAttention::stirred)), it stays awake its
/// [`patience`](MascotAttention::patience) past the latest of them. At the next bar boundary
/// it nods off, and from then on it only breathes — two poses by turns, a
/// frame every couple of seconds — until it is noticed again.
///
/// Holds stay exact across every join.
#[must_use]
pub fn mascot_motion_attended(
    mascot: Mascot,
    seed: u64,
    elapsed: Duration,
    attention: MascotAttention,
) -> MascotMotion {
    let at = millis(elapsed);
    match moment(mascot, at, attention) {
        Moment::Scheduled { roused, until } => {
            let motion = timeline(mascot, seed, at, sleep_bar(roused, attention));
            let Some(until) = until else {
                return motion;
            };
            // Before a notice: cut where the reaction begins — unless the
            // reaction opens on the very pose it is cut in.
            let left = until - at;
            if millis(motion.holds) <= left {
                return motion;
            }
            let holds = match notice_spans(mascot).first() {
                Some(&(first_end, first)) if first == motion.pose => left + first_end,
                _ => left,
            };
            MascotMotion {
                pose: motion.pose,
                holds: Duration::from_millis(holds),
            }
        }
        Moment::Reacting { into } => {
            let spans = notice_spans(mascot);
            let (end, pose) = spans
                .iter()
                .copied()
                .find(|&(end, _)| into < end)
                .unwrap_or((into + 1, MascotPose::rest(mascot)));
            // The notice ends on a move, so the rest after it differs.
            MascotMotion {
                pose,
                holds: Duration::from_millis(end - into),
            }
        }
        // At rest from the notice's end to the act of the bar it resumes
        // on — never a sleeping one: it has only just been roused.
        Moment::Settling { resume } => MascotMotion {
            pose: MascotPose::rest(mascot),
            holds: Duration::from_millis(
                resume - at + bar_spans(mascot, seed, resume / BAR_MS)[0].0,
            ),
        },
    }
}

/// Where a moment falls against what the mascot knows of the user.
enum Moment {
    /// On its schedule, last roused at `roused` (milliseconds) — and, for a
    /// moment before a notice, cut at `until`, where the reaction begins.
    Scheduled { roused: u64, until: Option<u64> },
    /// `into` milliseconds into its reaction to noticing the user.
    Reacting { into: u64 },
    /// Its reaction over, at rest until the bar boundary at `resume`.
    Settling { resume: u64 },
}

/// Where the moment `at` (milliseconds) falls for `mascot` under `attention`.
fn moment(mascot: Mascot, at: u64, attention: MascotAttention) -> Moment {
    let stirred = attention.stirred.map_or(0, millis);
    let Some(noticed) = attention.noticed.map(millis) else {
        return Moment::Scheduled {
            roused: stirred,
            until: None,
        };
    };
    if at < noticed {
        // A moment before the notice: only what roused it before then
        // counts.
        return Moment::Scheduled {
            roused: if stirred < noticed { stirred } else { 0 },
            until: Some(noticed),
        };
    }
    let end = noticed.saturating_add(notice_ms(mascot));
    if at < end {
        return Moment::Reacting { into: at - noticed };
    }
    let resume = end.div_ceil(BAR_MS).saturating_mul(BAR_MS);
    if at < resume {
        return Moment::Settling { resume };
    }
    Moment::Scheduled {
        roused: resume.max(stirred),
        until: None,
    }
}

/// The bar a mascot last roused at `roused` (milliseconds) falls asleep on:
/// the first to open its patience or more later.
fn sleep_bar(roused: u64, attention: MascotAttention) -> u64 {
    roused
        .saturating_add(attention.patience_ms())
        .div_ceil(BAR_MS)
}

/// Whether `mascot` is asleep `elapsed` after its banner appeared, under
/// `attention` — what a touch of the composer then wakes.
pub(super) fn mascot_asleep(mascot: Mascot, elapsed: Duration, attention: MascotAttention) -> bool {
    let at = millis(elapsed);
    match moment(mascot, at, attention) {
        Moment::Scheduled { roused, .. } => at / BAR_MS >= sleep_bar(roused, attention),
        Moment::Reacting { .. } | Moment::Settling { .. } => false,
    }
}

/// The schedule at `at` (milliseconds) for a mascot that falls asleep on
/// bar `asleep_on`: its bars, and from that one on, its sleep.
fn timeline(mascot: Mascot, seed: u64, at: u64, asleep_on: u64) -> MascotMotion {
    let (bar, into) = (at / BAR_MS, at % BAR_MS);
    if bar >= asleep_on {
        return asleep(mascot, at - asleep_on * BAR_MS);
    }
    let spans = bar_spans(mascot, seed, bar);
    let index = spans
        .iter()
        .position(|&(end, _)| into < end)
        .unwrap_or(spans.len() - 1);
    let (end, pose) = spans[index];
    let mut holds = end - into;
    if index + 1 == spans.len() && bar + 1 < asleep_on {
        // The bar's closing rest: it lasts through the next bar's opening —
        // or, before the bar it nods off on, exactly to that nod.
        holds += bar_spans(mascot, seed, bar + 1)[0].0;
    }
    MascotMotion {
        pose,
        holds: Duration::from_millis(holds),
    }
}

/// A sleeping mascot `since` milliseconds after it began to nod off: the
/// nod, then a breath out and a breath in by turns, for as long as it is
/// left alone ([`Mascot::slumber`]).
fn asleep(mascot: Mascot, since: u64) -> MascotMotion {
    let [nod, out, breath_in] = mascot.slumber();
    let nod_ms = mascot.nod_ms();
    let (pose, holds) = if since < nod_ms {
        (nod, nod_ms - since)
    } else {
        let into = (since - nod_ms) % (BREATH_OUT_MS + BREATH_IN_MS);
        if into < BREATH_OUT_MS {
            (out, BREATH_OUT_MS - into)
        } else {
            (breath_in, BREATH_OUT_MS + BREATH_IN_MS - into)
        }
    };
    MascotMotion {
        pose,
        holds: Duration::from_millis(holds),
    }
}

/// `duration` in whole milliseconds, saturating.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// `mascot`'s notice ([`Mascot::notice`]) as spans from the moment it
/// notices — each the millisecond it ends on and its pose.
fn notice_spans(mascot: Mascot) -> Vec<(u64, MascotPose)> {
    let mut spans = Vec::new();
    let mut at = 0;
    for (pose, ms) in steps(mascot, mascot.notice(), false) {
        at += ms;
        lay(&mut spans, at, pose);
    }
    spans
}

/// How long `mascot`'s notice takes, in milliseconds.
fn notice_ms(mascot: Mascot) -> u64 {
    notice_spans(mascot).last().map_or(0, |&(end, _)| end)
}

impl App {
    /// Seed the mascot's schedule — the boundary's entropy at bootstrap, so
    /// two sessions do not move in step. Unseeded (every unit test) it is
    /// schedule 0. The greeting is the same on every seed.
    pub const fn seed_mascot_motion(&mut self, seed: u64) {
        self.mascot_motion_seed = seed;
    }

    /// How long the session's mascot stays awake untouched — `None` for the
    /// default, [`MOTION_SLEEP_AFTER`]. The boundary sets it from the
    /// environment at bootstrap ([`mascot_patience`]).
    pub const fn set_mascot_patience(&mut self, patience: Option<Duration>) {
        self.mascot_patience = patience;
    }

    /// Whether the banner's mascot moves right now: the **Mascot animation**
    /// setting is on, the conversation holds no cell yet, and the screen is
    /// the main conversation's — an agent session view's banner only tops
    /// another conversation's transcript. Chrome committed under the banner
    /// (a notice card) is not a cell. See `docs/mascot-motion.md`.
    #[must_use]
    pub fn banner_in_motion(&self) -> bool {
        self.settings.mascot_animation && self.history.is_empty() && self.agent_view.is_none()
    }

    /// The banner mascot's motion at this frame — `None` when it does not
    /// move ([`banner_in_motion`](Self::banner_in_motion)), which is the
    /// resting art. Timed from the first frame the banner was up for, not
    /// from launch, and attended: it reacts from the moment it noticed the
    /// user, and sleeps once the composer has been left alone long enough
    /// ([`mascot_motion_attended`]).
    #[must_use]
    pub fn banner_motion(&self) -> Option<MascotMotion> {
        self.banner_in_motion().then(|| {
            mascot_motion_attended(
                self.mascot,
                self.mascot_motion_seed,
                self.since(self.banner_epoch),
                self.banner_attention(),
            )
        })
    }

    /// What the banner's mascot knows of the user, on the banner's own
    /// clock — nothing at all before its first frame.
    fn banner_attention(&self) -> MascotAttention {
        let Some(epoch) = self.banner_epoch else {
            return self.unattended();
        };
        let since_epoch = |at: Duration| at.saturating_sub(epoch);
        MascotAttention {
            noticed: self.banner_noticed.map(since_epoch),
            stirred: self.banner_stirred.map(since_epoch),
            patience: self.mascot_patience,
        }
    }

    /// The `/mascot` picker's highlighted mascot in motion — its preview
    /// plays the greeting from the moment the highlight lands on it, on a
    /// clock of its own. `None` with the picker closed, nothing highlighted,
    /// or the setting off.
    #[must_use]
    pub fn mascot_preview_motion(&self) -> Option<MascotMotion> {
        if !self.settings.mascot_animation {
            return None;
        }
        let shown_at = self.mascot_picker.as_ref()?.shown_at;
        let mascot = self.highlighted_mascot()?;
        Some(mascot_motion_attended(
            mascot,
            self.mascot_motion_seed,
            self.since(shown_at),
            self.unattended(),
        ))
    }

    /// A mascot nobody has touched, with the session's patience: the
    /// picker's preview, and the banner before its first frame.
    fn unattended(&self) -> MascotAttention {
        MascotAttention {
            patience: self.mascot_patience,
            ..MascotAttention::default()
        }
    }

    /// How long ago `epoch` was on the frame clock — zero for one not
    /// latched yet, which is a motion that has not begun.
    fn since(&self, epoch: Option<Duration>) -> Duration {
        epoch.map_or(Duration::ZERO, |epoch| self.pulse.saturating_sub(epoch))
    }

    /// Start the motion clocks that are waiting for a frame: the banner's,
    /// and the open picker's preview. Called with every frame-clock reading
    /// ([`set_pulse`](Self::set_pulse)), so each counts from the first frame
    /// its mascot was actually on screen for — the checkpoint snapshot can
    /// hold the first frame for seconds, and a greeting must not have played
    /// to nobody.
    ///
    /// It is also where the banner's mascot attends to the user. A frame
    /// that finds the composer changed since the last — typed in, deleted
    /// from, the caret moved — rouses it, which keeps it awake a while
    /// longer; and it **notices**, reacting at once, when that change wakes
    /// it from its sleep, or is the first text in a composer the last frame
    /// found empty and it is not still reacting to the last time
    /// ([`banner_motion`](Self::banner_motion)).
    pub(super) fn latch_mascot_clocks(&mut self) {
        let now = self.pulse;
        self.banner_epoch.get_or_insert(now);
        if let Some(picker) = self.mascot_picker.as_mut() {
            picker.shown_at.get_or_insert(now);
        }
        // The text's length and the caret say whether the composer was
        // touched, without keeping a copy of the draft.
        let mark = (self.input.text().len(), self.input.cursor());
        let before = std::mem::replace(&mut self.composer_mark, mark);
        if mark == before || !self.banner_in_motion() {
            return;
        }
        let began = mark.0 > 0 && before.0 == 0;
        let asleep = mascot_asleep(
            self.mascot,
            self.since(self.banner_epoch),
            self.banner_attention(),
        );
        if asleep || (began && !self.noticing(now)) {
            self.banner_noticed = Some(now);
        }
        self.banner_stirred = Some(now);
    }

    /// Whether the banner's mascot is still reacting, at frame-clock reading
    /// `now`, to noticing the user.
    fn noticing(&self, now: Duration) -> bool {
        self.banner_noticed.is_some_and(|noticed| {
            now < noticed.saturating_add(Duration::from_millis(notice_ms(self.mascot)))
        })
    }

    /// Start the banner's motion over: the next frame latches a fresh epoch
    /// and the mascot greets from the top — after `/clear`, whose banner
    /// comes back fresh, and after a new mascot is chosen.
    pub(super) const fn restart_banner_motion(&mut self) {
        self.banner_epoch = None;
        self.banner_noticed = None;
        self.banner_stirred = None;
    }
}
