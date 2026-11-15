//! The banner mascot's motion: its stills, its schedule, and when the
//! session lets it move (`docs/mascot-motion.md`).

use super::*;
use crate::app::mascot_motion::{
    BLOOM_FLUTTER, BLOOM_SEESAW, BLOOM_SHY, Beat, CREST_DUCK, GEM_PULSE, GEM_ROCK,
    GEM_SPARKLE_ROUND, GEM_TWINKLE_BOTH, GEM_TWINKLE_DOWN, GEM_TWINKLE_UP, GREETING, Kind,
    SKITER_LEG_WAVE, SKITER_STRETCH, SPROUT_GROW, SPROUT_LEAF, TWIN_DROOP, TWIN_EAR_SWAY,
    TWIN_EAR_WIGGLE, Trick, dealt,
};

use unicode_width::UnicodeWidthStr;

/// Seeds the schedule tests run over — the unseeded default among them.
const SEEDS: [u64; 6] = [0, 1, 7, 42, 0xDEAD_BEEF, u64::MAX];

/// How many bars a schedule test walks.
const BARS: u32 = 60;

/// The art block's width in half cells: nine columns of two.
const HALF_COLS: usize = 18;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Display columns of `s` (the `ui::wrap::cols` measure, private to `ui`).
fn cols(s: &str) -> usize {
    s.width()
}

/// `mascot`'s resting art, as the owned rows a pose answers with.
fn rest_rows(mascot: Mascot) -> Vec<String> {
    mascot.art().iter().map(|row| (*row).to_string()).collect()
}

/// The glyph at (`row`, `col`) of `art`, a space past a short row's end.
fn glyph(art: &[String], row: usize, col: usize) -> char {
    art[row].chars().nth(col).unwrap_or(' ')
}

/// The cells where `a` and `b` differ, as (row, column).
fn changed_cells(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let mut cells = Vec::new();
    for row in 0..a.len().max(b.len()) {
        let width = a[row].chars().count().max(b[row].chars().count());
        for col in 0..width {
            if glyph(a, row, col) != glyph(b, row, col) {
                cells.push((row, col));
            }
        }
    }
    cells
}

/// The cells a blink closes: the two eyes, left then right — or, for the
/// gem, its one facet.
fn eyes(mascot: Mascot) -> Vec<(usize, usize)> {
    match mascot {
        Mascot::Crest | Mascot::Bloom | Mascot::Twin | Mascot::Sprout => vec![(1, 2), (1, 6)],
        Mascot::Skiter => vec![(0, 2), (0, 6)],
        Mascot::Gem => vec![(1, 4)],
    }
}

/// The mascots with a pair of eyes — every one but the gem.
const TWO_EYED: [Mascot; 5] = [
    Mascot::Crest,
    Mascot::Bloom,
    Mascot::Sprout,
    Mascot::Twin,
    Mascot::Skiter,
];

/// How an eye that rests as `open` — a hole in the cell's upper half (`▄`)
/// or its lower half (`▀`) — looks shut, looking left, looking right, and
/// wide.
fn eye_states(open: char) -> [char; 4] {
    match open {
        '▄' => ['█', '▟', '▙', '▂'],
        '▀' => ['█', '▜', '▛', '▔'],
        other => panic!("{other:?} is not an eye"),
    }
}

/// The quadrants a block glyph fills: upper left, upper right, lower left,
/// lower right.
fn quadrants(glyph: char) -> [bool; 4] {
    match glyph {
        ' ' => [false, false, false, false],
        '▘' => [true, false, false, false],
        '▝' => [false, true, false, false],
        '▖' => [false, false, true, false],
        '▗' => [false, false, false, true],
        '▀' => [true, true, false, false],
        '▄' => [false, false, true, true],
        '▌' => [true, false, true, false],
        '▐' => [false, true, false, true],
        '▚' => [true, false, false, true],
        '▞' => [false, true, true, false],
        '▛' => [true, true, true, false],
        '▜' => [true, true, false, true],
        '▙' => [true, false, true, true],
        '▟' => [false, true, true, true],
        '█' => [true, true, true, true],
        other => panic!("{other:?} is not a quadrant glyph"),
    }
}

/// `art` as a grid of half cells — two rows and two columns to a cell —
/// over the whole nine-column block: the resolution a quadrant glyph draws
/// at, and the one a hop or a scuttle moves the mascot by.
fn half_cells(art: &[String]) -> Vec<Vec<bool>> {
    let mut grid = vec![vec![false; HALF_COLS]; art.len() * 2];
    for (row, glyphs) in art.iter().enumerate() {
        for (col, glyph) in glyphs.chars().enumerate() {
            let [ul, ur, ll, lr] = quadrants(glyph);
            grid[row * 2][col * 2] = ul;
            grid[row * 2][col * 2 + 1] = ur;
            grid[row * 2 + 1][col * 2] = ll;
            grid[row * 2 + 1][col * 2 + 1] = lr;
        }
    }
    grid
}

/// `grid` moved `down` half rows and `right` half columns. Ink pushed off
/// the block is dropped, and counted.
fn moved(grid: &[Vec<bool>], down: isize, right: isize) -> (Vec<Vec<bool>>, usize) {
    let mut out = vec![vec![false; HALF_COLS]; grid.len()];
    let mut lost = 0;
    for (y, row) in grid.iter().enumerate() {
        for (x, &inked) in row.iter().enumerate() {
            if !inked {
                continue;
            }
            let (to_y, to_x) = (y as isize + down, x as isize + right);
            if (0..grid.len() as isize).contains(&to_y) && (0..HALF_COLS as isize).contains(&to_x) {
                out[to_y as usize][to_x as usize] = true;
            } else {
                lost += 1;
            }
        }
    }
    (out, lost)
}

/// `art` in a mirror: its columns reversed across the block and every glyph
/// swapped for its mirror image.
fn mirrored(art: &[String], width: usize) -> Vec<String> {
    let flip = |glyph: char| match glyph {
        '▘' => '▝',
        '▝' => '▘',
        '▖' => '▗',
        '▗' => '▖',
        '▌' => '▐',
        '▐' => '▌',
        '▚' => '▞',
        '▞' => '▚',
        '▛' => '▜',
        '▜' => '▛',
        '▙' => '▟',
        '▟' => '▙',
        other => other,
    };
    art.iter()
        .map(|row| {
            let padded: Vec<char> = row
                .chars()
                .chain(std::iter::repeat(' '))
                .take(width)
                .collect();
            let turned: String = padded.into_iter().rev().map(flip).collect();
            turned.trim_end().to_string()
        })
        .collect()
}

/// Every act a mascot plays: the greeting, its moves, its looks, and how it
/// notices the user.
fn all_acts(mascot: Mascot) -> Vec<&'static [Beat]> {
    std::iter::once(GREETING)
        .chain(mascot.moves().iter().copied())
        .chain(mascot.looks().iter().copied())
        .chain(std::iter::once(mascot.notice()))
        .collect()
}

/// Every gesture a mascot's acts call for — the greeting's, its moves',
/// its looks' and its notice's, each sided one both ways.
fn repertoire(mascot: Mascot) -> Vec<Gesture> {
    let mut gestures: Vec<Gesture> = Vec::new();
    for act in all_acts(mascot) {
        for beat in act {
            if let Beat::Do(gesture) = *beat {
                for gesture in [gesture, gesture.mirrored()] {
                    if !gestures.contains(&gesture) {
                        gestures.push(gesture);
                    }
                }
            }
        }
    }
    gestures
}

/// Every trick a mascot's acts call for, each once.
fn tricks(mascot: Mascot) -> Vec<&'static Trick> {
    let mut found: Vec<&'static Trick> = Vec::new();
    for act in all_acts(mascot) {
        for beat in act {
            if let Beat::Trick(trick) = *beat
                && !found.contains(&trick)
            {
                found.push(trick);
            }
        }
    }
    found
}

/// Everything `mascot` can draw, named: the stills of every gesture in its
/// repertoire, and of every trick it knows played both ways.
fn everything(mascot: Mascot) -> Vec<(String, Vec<Still>)> {
    let mut all: Vec<(String, Vec<Still>)> = repertoire(mascot)
        .into_iter()
        .map(|gesture| (format!("{gesture:?}"), mascot.stills(gesture)))
        .collect();
    for (index, trick) in tricks(mascot).into_iter().enumerate() {
        for flipped in [false, true] {
            all.push((
                format!("trick {index} flipped {flipped}"),
                mascot.trick_stills(trick, flipped),
            ));
        }
    }
    all
}

/// The glyphs a spark is drawn with — the ones the `sparkle` spinner
/// already draws (docs/spinner.md), the only glyphs outside the block
/// elements a mascot may wear, and only in a cell its resting art leaves
/// blank.
const SPARKS: [char; 3] = ['·', '✢', '✶'];

/// The cells a look may change: the eyes — the gem's facet, as it turns,
/// covers the three cells at the heart of the stone.
fn eye_region(mascot: Mascot) -> Vec<(usize, usize)> {
    match mascot {
        Mascot::Gem => vec![(1, 3), (1, 4), (1, 5)],
        _ => eyes(mascot),
    }
}

/// What a pose paints: its rows, and the light on them — a glint, a glow, a
/// ripple, a rainbow band.
type Painted = (Vec<String>, Option<i8>, u8, Option<u8>, Option<i8>);

/// An act as it plays: every pose it goes through and how long each is held.
type Played = Vec<(MascotPose, Duration)>;

/// Which act: its kind, its place in the mascot's list of that kind, and
/// whether it is played flipped.
type ActKey = (Kind, usize, bool);

/// What a pose paints. Two poses that paint the same are the same frame,
/// however they were put together.
fn painted(pose: &MascotPose) -> Painted {
    (pose.rows(), pose.glint, pose.glow, pose.ripple, pose.prism)
}

/// The timeline of a mascot the user keeps awake — one whose composer was
/// touched this very moment, so it never falls asleep: its schedule alone,
/// for as long as a test cares to walk it.
fn kept_awake(mascot: Mascot, seed: u64, at: Duration) -> MascotMotion {
    let attention = MascotAttention {
        stirred: Some(at),
        ..MascotAttention::default()
    };
    mascot_motion_attended(mascot, seed, at, attention)
}

/// The timeline of a mascot that noticed the user begin to type at
/// `noticed`, and has not been touched since.
fn noticing(mascot: Mascot, seed: u64, at: Duration, noticed: Duration) -> MascotMotion {
    let attention = MascotAttention {
        noticed: Some(noticed),
        stirred: Some(noticed),
        patience: None,
    };
    mascot_motion_attended(mascot, seed, at, attention)
}

/// Every pose the timeline visits in `[from, from + span)`, with the moment
/// each begins — walked the way the boundary does, one `holds` at a time.
fn walk(mascot: Mascot, seed: u64, from: Duration, span: Duration) -> Vec<(Duration, MascotPose)> {
    let mut visited = Vec::new();
    let mut at = from;
    while at < from + span {
        let motion = kept_awake(mascot, seed, at);
        assert!(motion.holds > Duration::ZERO, "a pose holds for a while");
        visited.push((at, motion.pose));
        at += motion.holds;
    }
    visited
}

/// The poses of `stills`, in order.
fn poses(stills: &[Still]) -> Vec<MascotPose> {
    stills.iter().map(|still| still.pose).collect()
}

/// `poses` with every run of equal neighbours folded into one.
fn folded(poses: Vec<MascotPose>) -> Vec<MascotPose> {
    let mut out: Vec<MascotPose> = Vec::new();
    for pose in poses {
        if out.last() != Some(&pose) {
            out.push(pose);
        }
    }
    out
}

/// When bar `bar`'s act begins, measured from the timeline's start: a bar
/// opens at rest, and that rest holds until the act.
fn act_start(mascot: Mascot, seed: u64, bar: u32) -> Duration {
    let opens = MOTION_BAR * bar;
    let motion = kept_awake(mascot, seed, opens);
    assert_eq!(
        motion.pose,
        MascotPose::rest(mascot),
        "{} bar {bar} opens at rest",
        mascot.name()
    );
    opens + motion.holds
}

/// `act` as `mascot` plays it — every pose and how long it is held, equal
/// neighbours folded together — `flipped` or as written.
fn played(mascot: Mascot, act: &[Beat], flipped: bool) -> Played {
    let rest = MascotPose::rest(mascot);
    let mut spans: Played = Vec::new();
    let mut push = |pose: MascotPose, hold: Duration| match spans.last_mut() {
        Some((last, held)) if *last == pose => *held += hold,
        _ => spans.push((pose, hold)),
    };
    for beat in act {
        match *beat {
            Beat::Rest(millis) => push(rest, ms(millis)),
            Beat::Do(gesture) => {
                let gesture = if flipped { gesture.mirrored() } else { gesture };
                for still in mascot.stills(gesture) {
                    push(still.pose, still.hold);
                }
            }
            Beat::Trick(trick) => {
                for still in mascot.trick_stills(trick, flipped) {
                    push(still.pose, still.hold);
                }
            }
        }
    }
    spans
}

/// How long `act` takes `mascot`.
fn length(mascot: Mascot, act: &[Beat]) -> Duration {
    played(mascot, act, false)
        .iter()
        .map(|&(_, hold)| hold)
        .sum()
}

/// What bar `bar` plays, read back off the timeline: every pose from the
/// act's first to its last, and how long each is held.
fn heard(mascot: Mascot, seed: u64, bar: u32) -> Played {
    let rest = MascotPose::rest(mascot);
    let closes = MOTION_BAR * (bar + 1);
    let mut spans = Vec::new();
    let mut at = act_start(mascot, seed, bar);
    while at < closes {
        let motion = kept_awake(mascot, seed, at);
        spans.push((motion.pose, motion.holds));
        at += motion.holds;
    }
    // The bar closes at rest, and that rest is not part of the act.
    assert_eq!(spans.pop().map(|(pose, _)| pose), Some(rest));
    spans
}

/// The acts of `kind` in `mascot`'s repertoire.
fn acts(mascot: Mascot, kind: Kind) -> &'static [&'static [Beat]] {
    match kind {
        Kind::Move => mascot.moves(),
        Kind::Look => mascot.looks(),
    }
}

/// Every act `mascot` knows, as it plays — what the timeline is read back
/// against. An act that reads the same both ways is listed once, as written.
struct Book {
    mascot: Mascot,
    entries: Vec<(ActKey, Played)>,
}

impl Book {
    fn of(mascot: Mascot) -> Self {
        let mut entries = Vec::new();
        for kind in [Kind::Move, Kind::Look] {
            for (index, act) in acts(mascot, kind).iter().enumerate() {
                let as_written = played(mascot, act, false);
                let flipped = played(mascot, act, true);
                if flipped != as_written {
                    entries.push(((kind, index, true), flipped));
                }
                entries.push(((kind, index, false), as_written));
            }
        }
        Self { mascot, entries }
    }

    /// The act bar `bar` plays.
    fn act_of(&self, seed: u64, bar: u32) -> ActKey {
        let heard = heard(self.mascot, seed, bar);
        self.entries
            .iter()
            .find(|(_, spans)| *spans == heard)
            .map(|&(key, _)| key)
            .unwrap_or_else(|| {
                panic!(
                    "{} seed {seed} bar {bar} plays nothing the mascot knows",
                    self.mascot.name()
                )
            })
    }

    /// Whether the act at `key` plays differently flipped.
    fn is_sided(&self, (kind, index, _): ActKey) -> bool {
        self.entries
            .iter()
            .any(|&(key, _)| key == (kind, index, true))
    }
}

/// Which kind of act bar `bar` plays and which turn of that kind it is:
/// after the greeting the bars alternate, a move first.
fn turn_of(bar: u32) -> (Kind, u64) {
    assert!(bar >= 1, "bar 0 is the greeting");
    if bar % 2 == 1 {
        (Kind::Move, u64::from(bar - 1) / 2)
    } else {
        (Kind::Look, u64::from(bar) / 2 - 1)
    }
}

// ===== the stills =====

/// Hold `rows` to the art block's shape: a pose is drawn in the resting
/// art's place, so it must fit there — the same rows, never wider than the
/// block, single-width glyphs only (a wide glyph shears the row —
/// docs/table-streaming.md "Wide glyphs"): block elements, or a spark in a
/// cell the resting art leaves blank.
fn assert_fits_the_block(mascot: Mascot, what: &str, rows: &[String]) {
    let rest = rest_rows(mascot);
    assert_eq!(
        rows.len(),
        rest.len(),
        "{} {what}: a still's row count",
        mascot.name()
    );
    for (r, row) in rows.iter().enumerate() {
        assert!(
            cols(row) <= mascot.art_width(),
            "{} {what}: {row:?} overflows the art block",
            mascot.name()
        );
        assert_eq!(
            cols(row),
            row.chars().count(),
            "{} {what}: {row:?} holds a wide glyph",
            mascot.name()
        );
        for (c, glyph_here) in row.chars().enumerate() {
            let block = glyph_here == ' ' || ('\u{2580}'..='\u{259F}').contains(&glyph_here);
            let spark = SPARKS.contains(&glyph_here) && glyph(&rest, r, c) == ' ';
            assert!(
                block || spark,
                "{} {what}: {glyph_here:?} at {r},{c} in {row:?}",
                mascot.name()
            );
        }
        assert_eq!(
            row.trim_end(),
            row,
            "{} {what}: {row:?} trails blanks the resting art never has",
            mascot.name()
        );
    }
}

#[test]
fn every_still_keeps_the_art_blocks_shape() {
    for mascot in Mascot::ALL {
        for (what, stills) in everything(mascot) {
            assert!(!stills.is_empty(), "{} has no {what}", mascot.name());
            for still in &stills {
                assert!(still.hold > Duration::ZERO);
                assert_fits_the_block(mascot, &what, &still.pose.rows());
            }
        }
    }
}

#[test]
fn only_the_gem_sparkles() {
    for mascot in Mascot::ALL {
        let sparkles = everything(mascot).iter().any(|(_, stills)| {
            stills.iter().any(|still| {
                still
                    .pose
                    .rows()
                    .concat()
                    .chars()
                    .any(|c| SPARKS.contains(&c))
            })
        });
        assert_eq!(sparkles, mascot == Mascot::Gem, "{}", mascot.name());
    }
}

#[test]
fn the_resting_pose_is_the_catalogs_art() {
    for mascot in Mascot::ALL {
        let rest = MascotPose::rest(mascot);
        assert_eq!(rest.rows(), rest_rows(mascot));
        assert_eq!(rest.glint, None);
        assert_eq!(rest.glow, 0);
    }
}

#[test]
fn a_gesture_opens_and_ends_on_a_move() {
    // The timeline rests before a gesture and after it by itself; a still
    // that paints the resting art at either end would only pad the act.
    for mascot in Mascot::ALL {
        let rest = painted(&MascotPose::rest(mascot));
        for (what, stills) in everything(mascot) {
            for (end, still) in [("opens", &stills[0]), ("ends", &stills[stills.len() - 1])] {
                assert_ne!(
                    painted(&still.pose),
                    rest,
                    "{} {what} {end} at rest",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn no_still_repeats_the_one_before_it() {
    // Two stills that paint the same cells are one still held longer.
    for mascot in Mascot::ALL {
        for (what, stills) in everything(mascot) {
            for pair in stills.windows(2) {
                assert_ne!(
                    painted(&pair[0].pose),
                    painted(&pair[1].pose),
                    "{} {what}",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn a_sided_trick_the_other_way_is_its_mirror_image() {
    for mascot in Mascot::ALL {
        let width = mascot.art_width();
        for (index, trick) in tricks(mascot).into_iter().enumerate() {
            let turned: Vec<(Vec<String>, Duration)> = mascot
                .trick_stills(trick, false)
                .iter()
                .map(|still| (mirrored(&still.pose.rows(), width), still.hold))
                .collect();
            let other: Vec<(Vec<String>, Duration)> = mascot
                .trick_stills(trick, true)
                .iter()
                .map(|still| (still.pose.rows(), still.hold))
                .collect();
            if trick.is_sided() {
                assert_eq!(other, turned, "{} trick {index}", mascot.name());
            } else {
                assert_eq!(
                    mascot.trick_stills(trick, true),
                    mascot.trick_stills(trick, false),
                    "{} trick {index}: a trick with no side plays the same either way",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn every_trick_is_one_mascots_own() {
    // A trick is what one body does: no two mascots share one.
    let mut seen: Vec<&Trick> = Vec::new();
    for mascot in Mascot::ALL {
        let own = tricks(mascot);
        for trick in &own {
            assert!(!seen.contains(trick), "{}: a borrowed trick", mascot.name());
        }
        seen.extend(own);
    }
}

/// Whether `mascot`'s resting art leaves its block's last half-row blank —
/// the room it needs to dip.
fn room_below(mascot: Mascot) -> bool {
    let grid = half_cells(&rest_rows(mascot));
    !grid[grid.len() - 1].iter().any(|&inked| inked)
}

/// Whether it leaves the first and last half-columns blank — the room it
/// needs to lean.
fn room_beside(mascot: Mascot) -> bool {
    let grid = half_cells(&rest_rows(mascot));
    grid.iter().all(|row| !row[0] && !row[HALF_COLS - 1])
}

#[test]
fn the_room_around_each_mascot_is_what_the_art_leaves() {
    // What the rules below stand on: the bloom fills its block from edge to
    // edge, the sprout stands on its last half-row.
    let below: Vec<bool> = Mascot::ALL.iter().map(|&m| room_below(m)).collect();
    let beside: Vec<bool> = Mascot::ALL.iter().map(|&m| room_beside(m)).collect();
    assert_eq!(below, [true, true, false, true, true, true]);
    assert_eq!(beside, [true, false, true, true, true, true]);
}

#[test]
fn a_mascot_only_makes_the_moves_its_body_has() {
    let sides = [Side::Left, Side::Right];
    for mascot in Mascot::ALL {
        let name = mascot.name();
        let makes = |gesture: Gesture| !mascot.stills(gesture).is_empty();
        // Nothing moves up: a mascot with no room below makes no dip, and
        // every one with room hops.
        assert_eq!(makes(Gesture::Hop), room_below(mascot), "{name} hops");
        if !room_below(mascot) {
            assert!(!makes(Gesture::HappyHop), "{name} bounces");
        }
        for side in sides {
            // A lean needs room at both sides.
            if !room_beside(mascot) {
                for gesture in [
                    Gesture::Wiggle(side),
                    Gesture::Peek(side),
                    Gesture::Dance(side),
                ] {
                    assert!(!makes(gesture), "{name} {gesture:?}");
                }
            }
            // A dance dips as it leans.
            if !room_below(mascot) {
                assert!(!makes(Gesture::Dance(side)), "{name} dances");
            }
        }
        // Looks that take two eyes, or a lid.
        if mascot == Mascot::Gem {
            for gesture in [Gesture::Cross, Gesture::Doze] {
                assert!(!makes(gesture), "gem {gesture:?}");
            }
            for side in sides {
                for gesture in [
                    Gesture::Wink(side),
                    Gesture::Look(side),
                    Gesture::Huh(side),
                    Gesture::Peek(side),
                    Gesture::Wave(side),
                    Gesture::Tap(side),
                ] {
                    assert!(!makes(gesture), "gem {gesture:?}");
                }
            }
            for gesture in [Gesture::Cheer, Gesture::Patter, Gesture::HappyHop] {
                assert!(!makes(gesture), "gem {gesture:?}");
            }
        }
        if matches!(mascot, Mascot::Sprout | Mascot::Skiter) {
            assert!(!makes(Gesture::Squint), "{name}: no lid to squint with");
            for side in sides {
                assert!(!makes(Gesture::Huh(side)), "{name}: no lid");
            }
        }
    }
    // The twin has ears where the others have arms; the skitterer's legs
    // are its signature.
    for side in sides {
        assert!(Mascot::Twin.stills(Gesture::Wave(side)).is_empty());
        assert!(Mascot::Skiter.stills(Gesture::Tap(side)).is_empty());
    }
    assert!(Mascot::Skiter.stills(Gesture::Patter).is_empty());
    // …and what a mascot cannot make, no act of its asks for.
    for mascot in Mascot::ALL {
        for gesture in repertoire(mascot) {
            assert!(
                !mascot.stills(gesture).is_empty(),
                "{}: an act asks for {gesture:?}",
                mascot.name()
            );
        }
    }
}

#[test]
fn every_mascot_has_the_moves_every_body_can_make() {
    // A signature and a flourish of its own, its looks, and the light.
    for mascot in Mascot::ALL {
        for gesture in [
            Gesture::Blink,
            Gesture::Glance(Side::Left),
            Gesture::Dart(Side::Left),
            Gesture::Widen,
            Gesture::Signature,
            Gesture::Flourish(Side::Left),
            Gesture::Glow,
            Gesture::Ripple,
            Gesture::Prism(Side::Left),
            Gesture::Glint(Side::Left),
        ] {
            assert!(
                repertoire(mascot).contains(&gesture),
                "{}: no act of its makes {gesture:?}",
                mascot.name()
            );
        }
    }
}

#[test]
fn every_body_makes_the_whole_body_moves_it_has_room_for() {
    // The moves ported from the idle-animation branch: what a mascot has the
    // room for, its acts call for.
    for mascot in Mascot::ALL {
        let has = repertoire(mascot);
        if room_below(mascot) && mascot != Mascot::Gem {
            assert!(has.contains(&Gesture::HappyHop), "{}", mascot.name());
        }
        if room_beside(mascot) && mascot != Mascot::Gem {
            assert!(
                has.contains(&Gesture::Peek(Side::Left)),
                "{}",
                mascot.name()
            );
        }
        if room_beside(mascot) && room_below(mascot) {
            assert!(
                has.contains(&Gesture::Dance(Side::Left)),
                "{}",
                mascot.name()
            );
        }
    }
    for mascot in [Mascot::Crest, Mascot::Sprout, Mascot::Twin, Mascot::Gem] {
        assert!(
            repertoire(mascot).contains(&Gesture::Wiggle(Side::Left)),
            "{}",
            mascot.name()
        );
    }
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin] {
        let has = repertoire(mascot);
        for gesture in [
            Gesture::Tap(Side::Left),
            Gesture::Squint,
            Gesture::Huh(Side::Left),
        ] {
            assert!(has.contains(&gesture), "{} {gesture:?}", mascot.name());
        }
    }
    for mascot in [
        Mascot::Crest,
        Mascot::Bloom,
        Mascot::Sprout,
        Mascot::Twin,
        Mascot::Skiter,
    ] {
        assert!(
            repertoire(mascot).contains(&Gesture::Look(Side::Left)),
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn a_blink_closes_every_eye_and_touches_nothing_else() {
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Blink);
        for still in &stills {
            assert_eq!(still.pose.glint, None);
            assert_eq!(
                changed_cells(&rest, &still.pose.rows()),
                eyes(mascot),
                "{}: a blink moves only the eyes",
                mascot.name()
            );
        }
        assert!(
            stills
                .iter()
                .any(|still| eyes(mascot).iter().all(|&(row, col)| glyph(
                    &still.pose.rows(),
                    row,
                    col
                ) == '█')),
            "{}: the eyes never close",
            mascot.name()
        );
        let whole: Duration = stills.iter().map(|still| still.hold).sum();
        assert!(
            whole <= ms(250),
            "{}: a blink is quick, not {whole:?}",
            mascot.name()
        );
    }
}

#[test]
fn an_upper_half_eye_closes_through_a_lid() {
    // Where the eye is the cell's upper half, the lid rises through `▆`
    // before it shuts and after — an eyelid, not a cut.
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin, Mascot::Gem] {
        let (row, col) = eyes(mascot)[0];
        let seen: Vec<char> = mascot
            .stills(Gesture::Blink)
            .iter()
            .map(|still| glyph(&still.pose.rows(), row, col))
            .collect();
        assert_eq!(seen, ['▆', '█', '▆'], "{}", mascot.name());
    }
}

#[test]
fn a_wink_closes_one_eye_and_leaves_the_other_open() {
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        for (side, eye) in [(Side::Left, 0), (Side::Right, 1)] {
            let cell = eyes(mascot)[eye];
            let stills = mascot.stills(Gesture::Wink(side));
            for still in &stills {
                assert_eq!(
                    changed_cells(&rest, &still.pose.rows()),
                    [cell],
                    "{} {side:?}: a wink moves one eye",
                    mascot.name()
                );
            }
            assert!(
                stills
                    .iter()
                    .any(|still| glyph(&still.pose.rows(), cell.0, cell.1) == '█'),
                "{} {side:?}: the eye never closes",
                mascot.name()
            );
            // A wink is meant, so it is held longer than a blink.
            let whole: Duration = stills.iter().map(|still| still.hold).sum();
            let blink: Duration = mascot
                .stills(Gesture::Blink)
                .iter()
                .map(|still| still.hold)
                .sum();
            assert!(whole > blink, "{} {side:?}: {whole:?}", mascot.name());
        }
    }
}

#[test]
fn a_glance_looks_one_way_then_the_other() {
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        let resting = MascotPose::rest(mascot);
        let stills = mascot.stills(Gesture::Glance(Side::Left));
        let looks: Vec<&Still> = stills
            .iter()
            .filter(|still| still.pose != resting)
            .collect();
        assert_eq!(looks.len(), 2, "{}: two looks", mascot.name());
        assert_ne!(looks[0].pose, looks[1].pose, "{}", mascot.name());
        for look in &looks {
            assert!(
                look.hold >= ms(150),
                "{}: a look is held long enough to read",
                mascot.name()
            );
            assert_eq!(
                changed_cells(&rest, &look.pose.rows()),
                eyes(mascot),
                "{}: a glance moves only the eyes",
                mascot.name()
            );
        }
        assert!(
            stills.iter().any(|still| still.pose == resting),
            "{}: the eyes pass through centre between the two looks",
            mascot.name()
        );
    }
}

#[test]
fn a_glance_to_the_left_looks_left_first() {
    // An eye is a hole, and it looks where the hole goes.
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        let first = mascot.stills(Gesture::Glance(Side::Left))[0].pose.rows();
        for (row, col) in eyes(mascot) {
            let [_, left, _, _] = eye_states(glyph(&rest, row, col));
            assert_eq!(glyph(&first, row, col), left, "{}", mascot.name());
        }
    }
}

/// Where the gem's facet is in `rows`: the half columns of its hole — the
/// blank upper halves in the stone's middle row.
fn facet(rows: &[String]) -> Vec<usize> {
    let grid = half_cells(rows);
    (4..14).filter(|&x| !grid[2][x]).collect()
}

#[test]
fn the_gems_facet_slides_half_a_cell_at_a_time() {
    // The gem has no eyes to look about with: as it turns in the light its
    // facet slides — half a cell, a whole one, half back, through centre,
    // and the same the other way — never jumping a whole cell at once.
    let rest = rest_rows(Mascot::Gem);
    assert_eq!(facet(&rest), [8, 9]);
    let stills = Mascot::Gem.stills(Gesture::Glance(Side::Left));
    let mut path = vec![facet(&rest)];
    for still in &stills {
        let rows = still.pose.rows();
        assert!(
            changed_cells(&rest, &rows)
                .iter()
                .all(|cell| eye_region(Mascot::Gem).contains(cell)),
            "the stone turns, its outline stays: {rows:?}"
        );
        path.push(facet(&rows));
    }
    path.push(facet(&rest));
    assert_eq!(
        path,
        [
            vec![8, 9],
            vec![7, 8],
            vec![6, 7],
            vec![7, 8],
            vec![8, 9],
            vec![9, 10],
            vec![10, 11],
            vec![9, 10],
            vec![8, 9],
        ],
        "left first, half a cell a still"
    );
    // The whole cell either way is the look; it is held the longest.
    let longest = stills.iter().map(|still| still.hold).max();
    assert_eq!(stills[1].hold, longest.expect("stills"));
    assert_eq!(stills[5].hold, stills[1].hold);
}

#[test]
fn a_look_turns_both_eyes_one_way_and_holds_there() {
    // Not a glance's there-and-back: something over there has its interest.
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        for (side, state) in [(Side::Left, 1), (Side::Right, 2)] {
            let stills = mascot.stills(Gesture::Look(side));
            assert_eq!(stills.len(), 1, "{} {side:?}", mascot.name());
            let rows = stills[0].pose.rows();
            for (row, col) in eyes(mascot) {
                let looks = eye_states(glyph(&rest, row, col));
                assert_eq!(glyph(&rows, row, col), looks[state], "{}", mascot.name());
            }
            assert_eq!(
                changed_cells(&rest, &rows),
                eyes(mascot),
                "{}",
                mascot.name()
            );
            assert!(stills[0].hold >= ms(500), "{}: held", mascot.name());
        }
    }
}

#[test]
fn a_squint_lids_the_eyes_and_holds_them_there() {
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin, Mascot::Gem] {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Squint);
        assert_eq!(stills.len(), 1, "{}", mascot.name());
        let rows = stills[0].pose.rows();
        for (row, col) in eyes(mascot) {
            assert_eq!(glyph(&rows, row, col), '▆', "{}", mascot.name());
        }
        assert_eq!(
            changed_cells(&rest, &rows),
            eyes(mascot),
            "{}",
            mascot.name()
        );
        // Longer than a blink's lid ever stays: this is a look, not a blink.
        assert!(stills[0].hold >= ms(600), "{}", mascot.name());
    }
}

#[test]
fn a_puzzled_look_raises_one_eye_and_narrows_the_other() {
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin] {
        let rest = rest_rows(mascot);
        let cells = eyes(mascot);
        for (side, wide, narrow) in [(Side::Left, 0, 1), (Side::Right, 1, 0)] {
            let stills = mascot.stills(Gesture::Huh(side));
            assert_eq!(stills.len(), 1, "{} {side:?}", mascot.name());
            let rows = stills[0].pose.rows();
            assert_eq!(glyph(&rows, cells[wide].0, cells[wide].1), '▂');
            assert_eq!(glyph(&rows, cells[narrow].0, cells[narrow].1), '▆');
            assert_eq!(changed_cells(&rest, &rows), cells, "{}", mascot.name());
            assert!(stills[0].hold >= ms(500), "{}", mascot.name());
        }
    }
}

#[test]
fn darting_eyes_flick_from_side_to_side() {
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Dart(Side::Left));
        assert_eq!(stills.len(), 4, "{}", mascot.name());
        // Two looks, traded: left, right, left, right…
        assert_eq!(stills[0].pose, stills[2].pose, "{}", mascot.name());
        assert_eq!(stills[1].pose, stills[3].pose, "{}", mascot.name());
        assert_ne!(stills[0].pose, stills[1].pose, "{}", mascot.name());
        for (still, state) in stills.iter().zip([1, 2, 1, 2]) {
            assert!(
                still.hold >= ms(80) && still.hold <= ms(250),
                "{}: a dart is quick but seen",
                mascot.name()
            );
            for (row, col) in eyes(mascot) {
                let looks = eye_states(glyph(&rest, row, col));
                assert_eq!(
                    glyph(&still.pose.rows(), row, col),
                    looks[state],
                    "{}",
                    mascot.name()
                );
            }
            assert_eq!(
                changed_cells(&rest, &still.pose.rows()),
                eyes(mascot),
                "{}: only the eyes dart",
                mascot.name()
            );
        }
        // …or right first.
        let other_way = mascot.stills(Gesture::Dart(Side::Right));
        assert_eq!(other_way[0].pose, stills[1].pose, "{}", mascot.name());
        assert_eq!(other_way[1].pose, stills[0].pose, "{}", mascot.name());
    }
}

#[test]
fn crossed_eyes_look_at_each_other() {
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Cross);
        assert_eq!(stills.len(), 1, "{}", mascot.name());
        let rows = stills[0].pose.rows();
        let cells = eyes(mascot);
        let [_, left, right, _] = eye_states(glyph(&rest, cells[0].0, cells[0].1));
        // The left eye looks right and the right eye looks left.
        assert_eq!(
            glyph(&rows, cells[0].0, cells[0].1),
            right,
            "{}",
            mascot.name()
        );
        assert_eq!(
            glyph(&rows, cells[1].0, cells[1].1),
            left,
            "{}",
            mascot.name()
        );
        assert_eq!(changed_cells(&rest, &rows), cells, "{}", mascot.name());
        assert!(
            stills[0].hold >= ms(400),
            "{}: held to be seen",
            mascot.name()
        );
    }
}

#[test]
fn wide_eyes_open_the_hole_further() {
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Widen);
        assert_eq!(stills.len(), 1, "{}", mascot.name());
        let rows = stills[0].pose.rows();
        for (row, col) in eyes(mascot) {
            let [_, _, _, wide] = eye_states(glyph(&rest, row, col));
            assert_eq!(glyph(&rows, row, col), wide, "{}", mascot.name());
        }
        assert_eq!(
            changed_cells(&rest, &rows),
            eyes(mascot),
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn a_doze_nods_off_sleeps_and_starts_awake() {
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        let cells = eyes(mascot);
        let stills = mascot.stills(Gesture::Doze);
        let shut = |still: &Still| {
            cells
                .iter()
                .all(|&(row, col)| glyph(&still.pose.rows(), row, col) == '█')
        };
        // It sleeps for a good second…
        let asleep: Vec<&Still> = stills.iter().filter(|still| shut(still)).collect();
        assert_eq!(asleep.len(), 1, "{}: one sleep", mascot.name());
        assert!(asleep[0].hold >= ms(1_000), "{}", mascot.name());
        // …and wakes with a start: the last still is wide-eyed, and the body
        // is back exactly as it rests.
        let last = stills[stills.len() - 1].pose.rows();
        for &(row, col) in &cells {
            let [_, _, _, wide] = eye_states(glyph(&rest, row, col));
            assert_eq!(glyph(&last, row, col), wide, "{}", mascot.name());
        }
        assert_eq!(changed_cells(&rest, &last), cells, "{}", mascot.name());
        assert!(
            shut(&stills[stills.len() - 2]),
            "{}: woken from sleep",
            mascot.name()
        );
        let whole: Duration = stills.iter().map(|still| still.hold).sum();
        assert!(whole <= ms(2_000), "{}: {whole:?}", mascot.name());
    }
    // All but the skitterer sag as they go: the frill half down, the head to
    // one side, the leaf bent, an ear flat — before the eyes have closed.
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Sprout, Mascot::Twin] {
        let rest = rest_rows(mascot);
        let first = mascot.stills(Gesture::Doze)[0].pose.rows();
        assert!(
            changed_cells(&rest, &first)
                .iter()
                .any(|cell| !eyes(mascot).contains(cell)),
            "{}: nothing sags",
            mascot.name()
        );
        assert!(
            eyes(mascot)
                .iter()
                .any(|&(row, col)| glyph(&first, row, col) != '█'),
            "{}: it nods off before it sleeps",
            mascot.name()
        );
    }
}

#[test]
fn every_signature_is_the_mascots_own() {
    // Each mascot's signature is the move its description names, and no two
    // share one. Five move their art; the gem's is light, since what a cut
    // gem does is catch it.
    let mut seen: Vec<Vec<Painted>> = Vec::new();
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Signature);
        if mascot == Mascot::Gem {
            assert!(stills.iter().all(|still| still.pose.rows() == rest));
            assert!(stills.iter().any(|still| still.pose.glow > 0));
        } else {
            assert!(
                stills
                    .iter()
                    .all(|still| still.pose.glint.is_none() && still.pose.glow == 0),
                "{}",
                mascot.name()
            );
            assert!(
                stills.iter().any(|still| still.pose.rows() != rest),
                "{}: the signature moves nothing",
                mascot.name()
            );
            // …and not the eyes: that is what a blink and a glance are for.
            for still in &stills {
                assert!(
                    changed_cells(&rest, &still.pose.rows())
                        .iter()
                        .all(|cell| !eyes(mascot).contains(cell)),
                    "{}: the signature moves an eye",
                    mascot.name()
                );
            }
        }
        let drawn: Vec<_> = stills.iter().map(|still| painted(&still.pose)).collect();
        assert!(!seen.contains(&drawn), "{}: a borrowed move", mascot.name());
        seen.push(drawn);
    }
}

#[test]
fn the_gem_catches_the_light_twice() {
    // Its signature: two flashes to full strength, dark between them.
    let stills = Mascot::Gem.stills(Gesture::Signature);
    let peaks = stills.iter().filter(|still| still.pose.glow == 100).count();
    assert_eq!(peaks, 2);
    assert!(
        stills
            .iter()
            .any(|still| still.pose == MascotPose::rest(Mascot::Gem)),
        "dark between the two"
    );
    for still in &stills {
        assert_eq!(still.pose.glint, None);
        assert!(still.hold <= ms(150), "a flash is quick");
    }
}

#[test]
fn the_gem_spins_edge_on_and_back() {
    // Its flourish: the gem narrows to a sliver — its facet gone, edge-on —
    // and widens again, the same stills coming back as went.
    let stills = Mascot::Gem.stills(Gesture::Flourish(Side::Left));
    let widths: Vec<usize> = stills
        .iter()
        .map(|still| {
            let rows = still.pose.rows();
            let inked = |row: &String| row.chars().filter(|&glyph| glyph != ' ').count();
            rows.iter().map(inked).max().unwrap_or(0)
        })
        .collect();
    let narrowest = widths.iter().position(|&w| w == 1).expect("edge-on");
    assert_eq!(narrowest * 2 + 1, widths.len(), "{widths:?}");
    assert!(
        widths[..=narrowest]
            .windows(2)
            .all(|pair| pair[1] < pair[0])
    );
    let mut back = poses(&stills);
    back.reverse();
    assert_eq!(back, poses(&stills), "it comes back the way it went");
}

#[test]
fn every_flourish_is_a_second_move_of_the_mascots_own() {
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Flourish(Side::Left));
        assert!(
            stills.iter().any(|still| still.pose.rows() != rest),
            "{}",
            mascot.name()
        );
        // Not the signature over again: it strikes no pose the signature does.
        let signature = poses(&mascot.stills(Gesture::Signature));
        for still in &stills {
            assert!(
                still.pose == MascotPose::rest(mascot) || !signature.contains(&still.pose),
                "{}: the flourish borrows from the signature",
                mascot.name()
            );
            assert_eq!(still.pose.glint, None);
            assert_eq!(still.pose.glow, 0);
        }
    }
}

#[test]
fn the_crests_frill_ripples_one_spike_at_a_time() {
    let rest = rest_rows(Mascot::Crest);
    for (side, order) in [
        (Side::Left, [1, 3, 5, 7, 5, 3, 1]),
        (Side::Right, [7, 5, 3, 1, 3, 5, 7]),
    ] {
        let stills = Mascot::Crest.stills(Gesture::Flourish(side));
        let mut dipped = Vec::new();
        for still in &stills {
            let changed = changed_cells(&rest, &still.pose.rows());
            assert_eq!(changed.len(), 1, "one spike down at a time");
            assert_eq!(changed[0].0, 0, "the frill is the top row");
            dipped.push(changed[0].1);
        }
        assert_eq!(dipped, order, "{side:?}: along the frill and back");
    }
}

#[test]
fn the_skitterer_scuttles_half_a_cell_each_way() {
    // The whole creature steps sideways — every half cell of it, legs and
    // eyes too — and back through where it rests.
    let rest = half_cells(&rest_rows(Mascot::Skiter));
    let stills = Mascot::Skiter.stills(Gesture::Flourish(Side::Left));
    let grids: Vec<Vec<Vec<bool>>> = stills
        .iter()
        .map(|still| half_cells(&still.pose.rows()))
        .collect();
    let (left, lost_left) = moved(&rest, 0, -1);
    let (right, lost_right) = moved(&rest, 0, 1);
    assert_eq!((lost_left, lost_right), (0, 0), "it has the room");
    assert_eq!(
        grids,
        [
            left.clone(),
            rest,
            right,
            half_cells(&rest_rows(Mascot::Skiter)),
            left
        ]
    );
}

/// A whole-body still read against the resting art: the half rows down and
/// half columns right the art is moved by, and what each eye (the gem's
/// facet) is doing — `o`pen, `s`hut, looking `l`eft or `r`ight.
type Shift = (isize, isize, String);

/// `rows` as `mascot`'s resting art moved whole — every half cell of it,
/// the eyes in whatever state — if that is what it is.
fn shift_of(mascot: Mascot, rows: &[String]) -> Option<Shift> {
    let rest_art = rest_rows(mascot);
    let rest = half_cells(&rest_art);
    let grid = half_cells(rows);
    let quads = |grid: &[Vec<bool>], row: usize, col: usize| {
        [
            grid[row * 2][col * 2],
            grid[row * 2][col * 2 + 1],
            grid[row * 2 + 1][col * 2],
            grid[row * 2 + 1][col * 2 + 1],
        ]
    };
    for down in 0..=1 {
        for right in -1..=1 {
            // Moved back by the shift, the still must be the resting art —
            // the eyes aside, which may be doing anything an eye does.
            let (back, lost) = moved(&grid, -down, -right);
            if lost > 0 {
                continue;
            }
            let mut faces = String::new();
            let fits = (0..rest_art.len()).all(|row| {
                (0..HALF_COLS / 2).all(|col| {
                    let here = quads(&back, row, col);
                    if !eyes(mascot).contains(&(row, col)) {
                        return here == quads(&rest, row, col);
                    }
                    let open = glyph(&rest_art, row, col);
                    let [shut, left, right, _] = eye_states(open);
                    match [open, shut, left, right]
                        .iter()
                        .position(|&state| quadrants(state) == here)
                    {
                        Some(state) => {
                            faces.push(['o', 's', 'l', 'r'][state]);
                            true
                        }
                        None => false,
                    }
                })
            });
            if fits {
                return Some((down, right, faces));
            }
        }
    }
    None
}

/// The shifts of every still of `gesture` as `mascot` makes it.
fn shifts(mascot: Mascot, gesture: Gesture) -> Vec<Shift> {
    mascot
        .stills(gesture)
        .iter()
        .map(|still| {
            let rows = still.pose.rows();
            shift_of(mascot, &rows).unwrap_or_else(|| {
                panic!(
                    "{} {gesture:?}: {rows:?} is not the mascot moved whole",
                    mascot.name()
                )
            })
        })
        .collect()
}

/// `mascot`'s eyes all doing one thing (see [`Shift`]).
fn all_eyes(mascot: Mascot, state: char) -> String {
    std::iter::repeat_n(state, eyes(mascot).len()).collect()
}

/// The moves that carry the whole body: a hop, a lean, a dip.
const WHOLE_BODY: [Gesture; 8] = [
    Gesture::Hop,
    Gesture::HappyHop,
    Gesture::Wiggle(Side::Left),
    Gesture::Wiggle(Side::Right),
    Gesture::Peek(Side::Left),
    Gesture::Peek(Side::Right),
    Gesture::Dance(Side::Left),
    Gesture::Dance(Side::Right),
];

#[test]
fn a_whole_body_move_moves_every_half_cell() {
    // Every half cell of the mascot moves together — its eyes with it — so
    // nothing about it changes shape: the art is quadrant glyphs, and half a
    // cell is a move they draw exactly.
    for mascot in Mascot::ALL {
        for gesture in WHOLE_BODY {
            for still in mascot.stills(gesture) {
                let rows = still.pose.rows();
                assert!(
                    shift_of(mascot, &rows).is_some(),
                    "{} {gesture:?}: {rows:?}",
                    mascot.name()
                );
                assert_eq!((still.pose.glint, still.pose.glow), (None, 0));
            }
        }
    }
}

#[test]
fn a_hop_drops_the_whole_mascot_half_a_row() {
    for mascot in [
        Mascot::Crest,
        Mascot::Bloom,
        Mascot::Twin,
        Mascot::Skiter,
        Mascot::Gem,
    ] {
        let open = all_eyes(mascot, 'o');
        let moves = shifts(mascot, Gesture::Hop);
        assert!(
            moves
                .iter()
                .all(|shift| *shift == (1, 0, open.clone()) || *shift == (0, 0, open.clone())),
            "{}: {moves:?}",
            mascot.name()
        );
        assert!(moves.contains(&(1, 0, open)), "{}", mascot.name());
    }
}

#[test]
fn a_happy_hop_bounces_three_times_with_its_eyes_squeezed_shut() {
    // The ^^ of a pleased face, on the way down each time.
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin, Mascot::Skiter] {
        let (open, shut) = (all_eyes(mascot, 'o'), all_eyes(mascot, 's'));
        assert_eq!(
            shifts(mascot, Gesture::HappyHop),
            [
                (1, 0, shut.clone()),
                (0, 0, open.clone()),
                (1, 0, shut.clone()),
                (0, 0, open),
                (1, 0, shut),
            ],
            "{}",
            mascot.name()
        );
        for still in mascot.stills(Gesture::HappyHop) {
            assert!(still.hold <= ms(150), "{}: a bounce", mascot.name());
        }
    }
}

#[test]
fn a_wiggle_rocks_the_whole_mascot_side_to_side() {
    for mascot in [Mascot::Crest, Mascot::Sprout, Mascot::Twin, Mascot::Gem] {
        let open = all_eyes(mascot, 'o');
        let left = (0, -1, open.clone());
        let right = (0, 1, open);
        assert_eq!(
            shifts(mascot, Gesture::Wiggle(Side::Left)),
            [left.clone(), right.clone(), left, right],
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn a_peek_leans_out_and_looks_the_same_way() {
    for mascot in [Mascot::Crest, Mascot::Sprout, Mascot::Twin, Mascot::Skiter] {
        for (side, right, look) in [(Side::Left, -1, 'l'), (Side::Right, 1, 'r')] {
            let look = all_eyes(mascot, look);
            assert_eq!(
                shifts(mascot, Gesture::Peek(side)),
                [(0, 0, look.clone()), (0, right, look.clone()), (0, 0, look)],
                "{} {side:?}",
                mascot.name()
            );
            let stills = mascot.stills(Gesture::Peek(side));
            assert!(
                stills[1].hold > stills[0].hold,
                "{}: it lingers out there",
                mascot.name()
            );
        }
    }
}

#[test]
fn a_dance_dips_from_one_side_to_the_other() {
    for mascot in [Mascot::Crest, Mascot::Twin, Mascot::Skiter, Mascot::Gem] {
        let open = all_eyes(mascot, 'o');
        let moves = shifts(mascot, Gesture::Dance(Side::Left));
        let steps: Vec<&Shift> = moves.iter().step_by(2).collect();
        let beats: Vec<&Shift> = moves.iter().skip(1).step_by(2).collect();
        let (left, right) = ((1, -1, open.clone()), (1, 1, open.clone()));
        assert_eq!(
            steps,
            [&left, &right, &left, &right],
            "{}: a step each way, twice",
            mascot.name()
        );
        assert!(
            beats.iter().all(|beat| **beat == (0, 0, open.clone())),
            "{}: a beat upright between steps",
            mascot.name()
        );
    }
}

#[test]
fn tapping_feet_lift_the_outer_foot_on_each_side_in_turn() {
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin] {
        let rest_art = rest_rows(mascot);
        let rest = MascotPose::rest(mascot);
        let feet = rest_art.len() - 1;
        let inked: Vec<usize> = rest_art[feet]
            .chars()
            .enumerate()
            .filter(|&(_, glyph)| glyph != ' ')
            .map(|(col, _)| col)
            .collect();
        let (outer_left, outer_right) = (inked[0], inked[inked.len() - 1]);
        let stills = mascot.stills(Gesture::Tap(Side::Left));
        for pair in stills.windows(2) {
            assert!(
                pair[0].pose == rest || pair[1].pose == rest,
                "{}: a beat between taps",
                mascot.name()
            );
        }
        let lifted: Vec<usize> = stills
            .iter()
            .filter(|still| still.pose != rest)
            .map(|still| {
                let rows = still.pose.rows();
                let changed = changed_cells(&rest_art, &rows);
                assert_eq!(changed.len(), 1, "{}: one foot", mascot.name());
                let (row, col) = changed[0];
                assert_eq!(row, feet, "{}", mascot.name());
                assert_eq!(glyph(&rows, row, col), ' ', "{}: lifted", mascot.name());
                col
            })
            .collect();
        assert_eq!(
            lifted,
            [outer_left, outer_right, outer_left, outer_right],
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn the_sprout_cheers_with_its_arms_since_it_cannot_hop() {
    // It stands on the block's floor, so it throws both arms up instead —
    // three times — and its roots stay where they are.
    let rest = rest_rows(Mascot::Sprout);
    let resting = MascotPose::rest(Mascot::Sprout);
    let stills = Mascot::Sprout.stills(Gesture::Cheer);
    let up: Vec<&Still> = stills
        .iter()
        .filter(|still| still.pose != resting)
        .collect();
    assert_eq!(up.len(), 3);
    for still in &up {
        assert_eq!(still.pose, up[0].pose);
        let changed = changed_cells(&rest, &still.pose.rows());
        assert!(changed.iter().all(|&(row, _)| row == 1), "only the arms");
        assert!(changed.iter().any(|&(_, col)| col < 2), "the left arm");
        assert!(changed.iter().any(|&(_, col)| col > 6), "the right arm");
    }
}

#[test]
fn the_gem_floats_where_the_others_hop() {
    // A hop is over in a tenth of a second; the gem hangs in the air.
    let quick: Duration = Mascot::Crest
        .stills(Gesture::Hop)
        .iter()
        .map(|still| still.hold)
        .sum();
    let slow: Duration = Mascot::Gem
        .stills(Gesture::Hop)
        .iter()
        .map(|still| still.hold)
        .sum();
    assert!(quick <= ms(150), "{quick:?}");
    assert!(slow >= ms(600), "{slow:?}");
}

#[test]
fn a_wave_moves_an_arm_and_leaves_the_face_alone() {
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Sprout, Mascot::Skiter] {
        let rest = rest_rows(mascot);
        for side in [Side::Left, Side::Right] {
            let stills = mascot.stills(Gesture::Wave(side));
            assert!(
                stills.len() >= 3,
                "{}: a wave goes back and forth",
                mascot.name()
            );
            for still in &stills {
                assert!(
                    changed_cells(&rest, &still.pose.rows())
                        .iter()
                        .all(|cell| !eyes(mascot).contains(cell)),
                    "{} {side:?}: a wave moves an eye",
                    mascot.name()
                );
            }
        }
    }
    // The crest and the sprout wave one arm, on the side asked for.
    for mascot in [Mascot::Crest, Mascot::Sprout] {
        let rest = rest_rows(mascot);
        for (side, half) in [(Side::Left, 0..4), (Side::Right, 5..9)] {
            for still in mascot.stills(Gesture::Wave(side)) {
                assert!(
                    changed_cells(&rest, &still.pose.rows())
                        .iter()
                        .all(|&(_, col)| half.contains(&col)),
                    "{} {side:?}: the other arm moves",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn a_cheer_is_a_hop_with_the_arms_thrown_up() {
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Twin, Mascot::Skiter] {
        let rest = MascotPose::rest(mascot);
        let hop = mascot.stills(Gesture::Hop)[0].pose;
        let stills = mascot.stills(Gesture::Cheer);
        // Down, up with the arms out, down, up again.
        assert_eq!(stills[0].pose, hop, "{}: it crouches first", mascot.name());
        assert_eq!(stills[2].pose, hop, "{}", mascot.name());
        assert_eq!(stills[1].pose, stills[3].pose, "{}", mascot.name());
        assert_ne!(stills[1].pose, rest, "{}: the arms go up", mascot.name());
        assert_ne!(stills[1].pose, hop, "{}", mascot.name());
        assert!(
            stills[1].hold > stills[0].hold,
            "{}: it hangs at the top",
            mascot.name()
        );
    }
}

#[test]
fn pattering_feet_trade_places() {
    for mascot in [Mascot::Crest, Mascot::Bloom, Mascot::Sprout, Mascot::Twin] {
        let rest_art = rest_rows(mascot);
        let feet = rest_art.len() - 1;
        let stills = mascot.stills(Gesture::Patter);
        assert!(stills.len() >= 4, "{}: several steps", mascot.name());
        for (index, still) in stills.iter().enumerate() {
            assert_eq!(
                still.pose,
                stills[index % 2].pose,
                "{}: two steps, traded",
                mascot.name()
            );
            assert!(
                changed_cells(&rest_art, &still.pose.rows())
                    .iter()
                    .all(|&(row, _)| row == feet),
                "{}: only the feet patter",
                mascot.name()
            );
        }
        // Each step lifts half the feet: between them the two steps hold
        // every foot once, and neither lifts ink that is not a foot.
        let rest = half_cells(&rest_art);
        let one = half_cells(&stills[0].pose.rows());
        let other = half_cells(&stills[1].pose.rows());
        let mut lifted = (0, 0);
        for y in 0..rest.len() {
            for x in 0..HALF_COLS {
                assert!(
                    !(one[y][x] || other[y][x]) || rest[y][x],
                    "{}: a step adds ink at {y},{x}",
                    mascot.name()
                );
                assert!(
                    !rest[y][x] || one[y][x] || other[y][x],
                    "{}: both steps lift {y},{x}",
                    mascot.name()
                );
                lifted.0 += usize::from(rest[y][x] && !one[y][x]);
                lifted.1 += usize::from(rest[y][x] && !other[y][x]);
            }
        }
        assert_eq!(lifted, (2, 2), "{}: two feet a step", mascot.name());
    }
}

// ===== the twirl =====

/// The leftmost and rightmost half columns of `rows` that hold ink.
fn extent(rows: &[String]) -> (usize, usize) {
    let grid = half_cells(rows);
    let inked: Vec<usize> = (0..HALF_COLS)
        .filter(|&x| grid.iter().any(|row| row[x]))
        .collect();
    (inked[0], inked[inked.len() - 1])
}

/// How many half cells of `rows` are holes: blank, with ink somewhere to
/// the left, the right, above and below — what an open eye is.
fn holes(rows: &[String]) -> usize {
    let grid = half_cells(rows);
    let mut count = 0;
    for y in 0..grid.len() {
        for x in 0..HALF_COLS {
            let enclosed = !grid[y][x]
                && grid[y][..x].iter().any(|&inked| inked)
                && grid[y][x + 1..].iter().any(|&inked| inked)
                && grid[..y].iter().any(|row| row[x])
                && grid[y + 1..].iter().any(|row| row[x]);
            count += usize::from(enclosed);
        }
    }
    count
}

#[test]
fn an_open_eye_is_a_hole_in_the_face() {
    // What the twirl's and the sleep's tests stand on: at rest each eye is
    // two half cells of hole — the gem's one facet likewise — and nothing
    // else about a mascot is enclosed.
    for mascot in Mascot::ALL {
        assert_eq!(
            holes(&rest_rows(mascot)),
            eyes(mascot).len() * 2,
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn a_twirl_turns_the_mascot_edge_on_and_back() {
    for mascot in TWO_EYED {
        let rest = rest_rows(mascot);
        let width = mascot.art_width();
        let stills = mascot.stills(Gesture::Twirl);
        assert_eq!(stills.len(), 5, "{}", mascot.name());
        // It comes back the way it went…
        let mut back = poses(&stills);
        back.reverse();
        assert_eq!(back, poses(&stills), "{}", mascot.name());
        // …narrowing about its own middle at every step, to one cell
        // edge-on.
        let span = |rows: &[String]| {
            let (left, right) = extent(rows);
            assert_eq!(
                left,
                HALF_COLS - 1 - right,
                "{}: off its middle",
                mascot.name()
            );
            right - left + 1
        };
        let spans: Vec<usize> = stills[..3]
            .iter()
            .map(|still| span(&still.pose.rows()))
            .collect();
        let (rest_left, rest_right) = extent(&rest);
        assert!(
            rest_right - rest_left + 1 > spans[0] && spans[0] > spans[1] && spans[1] > spans[2],
            "{}: {spans:?}",
            mascot.name()
        );
        assert_eq!(spans[2], 2, "{}: edge-on is one cell wide", mascot.name());
        for still in &stills {
            let rows = still.pose.rows();
            assert_eq!(
                mirrored(&rows, width),
                rows,
                "{}: a turn has no side",
                mascot.name()
            );
            // As tall as it stands: its top and its feet stay where they are.
            for (row, glyphs) in rows.iter().enumerate() {
                assert_eq!(
                    glyphs.trim().is_empty(),
                    rest[row].trim().is_empty(),
                    "{}: row {row} of {rows:?}",
                    mascot.name()
                );
            }
            assert_eq!((still.pose.glint, still.pose.glow), (None, 0));
        }
        // Its eyes stay on its face, closer together, until it is edge-on.
        assert_eq!(holes(&stills[0].pose.rows()), 2, "{}", mascot.name());
        assert_eq!(holes(&stills[1].pose.rows()), 2, "{}", mascot.name());
        assert_eq!(holes(&stills[2].pose.rows()), 0, "{}", mascot.name());
    }
    // The gem's flourish is its spin; it has no second one.
    assert!(Mascot::Gem.stills(Gesture::Twirl).is_empty());
}

#[test]
fn every_mascot_edge_on_is_the_same_sliver() {
    // Edge-on there is nothing of a mascot to tell it by — the gem's own
    // spin passes through the same still.
    let edge = |mascot: Mascot, gesture: Gesture| mascot.stills(gesture)[2].pose.rows();
    let gem = edge(Mascot::Gem, Gesture::Flourish(Side::Left));
    for mascot in TWO_EYED {
        assert_eq!(edge(mascot, Gesture::Twirl), gem, "{}", mascot.name());
    }
}

// ===== the tricks: what one body alone does =====

/// The stills of `trick` as `mascot` plays it, as written.
fn trick(mascot: Mascot, trick: &Trick) -> Vec<Still> {
    mascot.trick_stills(trick, false)
}

/// How many glyphs of `row` are ink.
fn ink(row: &str) -> usize {
    row.chars().filter(|&glyph| glyph != ' ').count()
}

/// The rows of `stills` that change from `mascot`'s resting art.
fn rows_touched(mascot: Mascot, stills: &[Still]) -> Vec<usize> {
    let rest = rest_rows(mascot);
    let mut rows: Vec<usize> = stills
        .iter()
        .flat_map(|still| changed_cells(&rest, &still.pose.rows()))
        .map(|(row, _)| row)
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

#[test]
fn every_trick_is_in_its_mascots_repertoire() {
    for (mascot, owned) in [
        (Mascot::Crest, vec![&CREST_DUCK]),
        (
            Mascot::Bloom,
            vec![&BLOOM_SEESAW, &BLOOM_SHY, &BLOOM_FLUTTER],
        ),
        (Mascot::Sprout, vec![&SPROUT_LEAF, &SPROUT_GROW]),
        (
            Mascot::Twin,
            vec![&TWIN_EAR_WIGGLE, &TWIN_EAR_SWAY, &TWIN_DROOP],
        ),
        (Mascot::Skiter, vec![&SKITER_LEG_WAVE, &SKITER_STRETCH]),
        (
            Mascot::Gem,
            vec![
                &GEM_TWINKLE_UP,
                &GEM_TWINKLE_DOWN,
                &GEM_TWINKLE_BOTH,
                &GEM_SPARKLE_ROUND,
                &GEM_ROCK,
                &GEM_PULSE,
            ],
        ),
    ] {
        let known = tricks(mascot);
        for trick in owned {
            assert!(
                known.contains(&trick),
                "{}: {trick:?} is never played",
                mascot.name()
            );
        }
    }
}

#[test]
fn the_crest_ducks_its_frill_then_pops_it_up() {
    let stills = trick(Mascot::Crest, &CREST_DUCK);
    assert_eq!(rows_touched(Mascot::Crest, &stills), [0], "only the frill");
    assert_eq!(
        stills[0].pose.rows()[0],
        " ▄▄▄▄▄▄▄",
        "it ducks: the frill flat"
    );
    let longest = stills.iter().map(|still| still.hold).max();
    assert_eq!(
        Some(stills[0].hold),
        longest,
        "and keeps its head down a moment"
    );
    assert!(
        stills
            .iter()
            .any(|still| still.pose.rows()[0] == " ▙▙▙▄▟▟▟"),
        "then flares it up"
    );
}

#[test]
fn the_bloom_seesaws_its_arms() {
    let rest = rest_rows(Mascot::Bloom);
    let stills = trick(Mascot::Bloom, &BLOOM_SEESAW);
    assert_eq!(stills.len(), 4);
    for (index, still) in stills.iter().enumerate() {
        let rows = still.pose.rows();
        assert!(
            changed_cells(&rest, &rows)
                .iter()
                .all(|cell| [(1, 0), (1, 8)].contains(cell)),
            "the arms alone: {rows:?}"
        );
        // One arm down while the other goes up, then the other way: the
        // left one first.
        let (down, up) = if index % 2 == 0 { (0, 8) } else { (8, 0) };
        assert_eq!(glyph(&rows, 1, down), '▄', "{index}");
        assert_eq!(glyph(&rows, 1, up), '▀', "{index}");
    }
    assert!(BLOOM_SEESAW.is_sided());
}

#[test]
fn the_bloom_tucks_its_arms_in_shyly() {
    let rest = rest_rows(Mascot::Bloom);
    let stills = trick(Mascot::Bloom, &BLOOM_SHY);
    assert_eq!(stills.len(), 1);
    let rows = stills[0].pose.rows();
    assert_eq!(changed_cells(&rest, &rows), [(1, 0), (1, 8)]);
    assert_eq!((glyph(&rows, 1, 0), glyph(&rows, 1, 8)), (' ', ' '));
    assert!(stills[0].hold >= ms(400), "held, bashfully");
}

#[test]
fn the_bloom_flutters_both_arms() {
    let rest = MascotPose::rest(Mascot::Bloom);
    let stills = trick(Mascot::Bloom, &BLOOM_FLUTTER);
    let down: Vec<&Still> = stills.iter().filter(|still| still.pose != rest).collect();
    assert_eq!(down.len(), 3, "three beats of its arms");
    for still in &down {
        assert_eq!(still.pose.rows()[1], "▄█▄███▄█▄");
    }
}

#[test]
fn the_sprouts_leaf_opens_to_one_side() {
    let rest = rest_rows(Mascot::Sprout);
    let stills = trick(Mascot::Sprout, &SPROUT_LEAF);
    assert_eq!(
        rows_touched(Mascot::Sprout, &stills),
        [0],
        "only the stem's tip"
    );
    let open = stills
        .iter()
        .max_by_key(|still| still.hold)
        .expect("stills");
    assert!(
        ink(&open.pose.rows()[0]) > ink(&rest[0]),
        "a leaf is more of it"
    );
    assert_eq!(
        stills[0].pose,
        stills[stills.len() - 1].pose,
        "out and back"
    );
    assert!(SPROUT_LEAF.is_sided());
}

#[test]
fn the_sprout_shrinks_to_a_bud_then_puts_out_a_leaf() {
    let rest = rest_rows(Mascot::Sprout);
    let stills = trick(Mascot::Sprout, &SPROUT_GROW);
    assert_eq!(rows_touched(Mascot::Sprout, &stills), [0]);
    let tips: Vec<usize> = stills
        .iter()
        .map(|still| ink(&still.pose.rows()[0]))
        .collect();
    // ink(" ▄") is the bud's one glyph: the stem's top half gone.
    assert_eq!(stills[0].pose.rows()[0], "    ▄", "a bud first");
    let leaf = tips.iter().position(|&n| n > ink(&rest[0]));
    assert!(leaf.is_some_and(|leaf| leaf > 0), "then a leaf: {tips:?}");
}

#[test]
fn the_twins_ears_wiggle_out_and_in() {
    let rest = rest_rows(Mascot::Twin);
    let stills = trick(Mascot::Twin, &TWIN_EAR_WIGGLE);
    assert_eq!(rows_touched(Mascot::Twin, &stills), [0], "only the ears");
    assert_eq!(stills.len(), 4);
    let (out, inward) = (stills[0].pose.rows(), stills[1].pose.rows());
    assert!(ink(&out[0]) > ink(&rest[0]), "out past the head: {out:?}");
    assert_eq!(stills[2].pose, stills[0].pose);
    assert_eq!(stills[3].pose, stills[1].pose);
    assert_ne!(inward[0], rest[0]);
    assert!(!TWIN_EAR_WIGGLE.is_sided());
}

#[test]
fn the_twins_ears_sway_together() {
    let stills = trick(Mascot::Twin, &TWIN_EAR_SWAY);
    assert_eq!(rows_touched(Mascot::Twin, &stills), [0]);
    // Both ears lean one way, then — through upright — the other.
    let first = stills[0].pose.rows();
    let last = stills[stills.len() - 1].pose.rows();
    assert_eq!(mirrored(&first, 9), last);
    assert!(
        stills
            .iter()
            .any(|still| still.pose == MascotPose::rest(Mascot::Twin))
    );
    assert!(TWIN_EAR_SWAY.is_sided());
}

#[test]
fn the_twins_ears_droop_and_prick_up() {
    let stills = trick(Mascot::Twin, &TWIN_DROOP);
    assert_eq!(rows_touched(Mascot::Twin, &stills), [0]);
    assert_eq!(stills[0].pose.rows()[0], " ▄▄▄▄▄▄▄", "both ears flat");
    assert!(stills[0].hold >= ms(300), "a sulk is held");
    assert_ne!(
        stills[stills.len() - 1].pose,
        MascotPose::rest(Mascot::Twin)
    );
}

#[test]
fn the_skitterers_legs_lift_in_a_wave() {
    let rest = rest_rows(Mascot::Skiter);
    let stills = trick(Mascot::Skiter, &SKITER_LEG_WAVE);
    let lifted: Vec<usize> = stills
        .iter()
        .map(|still| {
            let rows = still.pose.rows();
            let changed = changed_cells(&rest, &rows);
            assert_eq!(changed.len(), 1, "one leg at a time");
            assert_eq!(changed[0].0, 2, "the legs");
            assert_eq!(glyph(&rows, 2, changed[0].1), ' ', "lifted");
            changed[0].1
        })
        .collect();
    assert_eq!(
        lifted,
        [1, 2, 3, 5, 6, 7, 1, 2, 3, 5, 6, 7],
        "down the row, twice"
    );
    assert!(SKITER_LEG_WAVE.is_sided());
}

#[test]
fn the_skitterer_stretches_its_legs() {
    let rest = rest_rows(Mascot::Skiter);
    let stills = trick(Mascot::Skiter, &SKITER_STRETCH);
    assert_eq!(rows_touched(Mascot::Skiter, &stills), [2], "only the legs");
    assert_eq!(stills[0].pose, stills[stills.len() - 1].pose);
    let spread = |still: &Still| {
        let row = &still.pose.rows()[2];
        let first = row.chars().position(|glyph| glyph != ' ').unwrap_or(0);
        row.chars().count() - first
    };
    let longest = stills
        .iter()
        .max_by_key(|still| still.hold)
        .expect("stills");
    assert!(
        spread(longest) > spread(&stills[0]),
        "out wide, from tucked in"
    );
    assert!(spread(&stills[0]) <= ink(&rest[2]) + 2);
}

/// The sparks drawn in `rows`, as (row, column, glyph).
fn sparks(rows: &[String]) -> Vec<(usize, usize, char)> {
    let mut found = Vec::new();
    for (row, glyphs) in rows.iter().enumerate() {
        for (col, glyph) in glyphs.chars().enumerate() {
            if SPARKS.contains(&glyph) {
                found.push((row, col, glyph));
            }
        }
    }
    found
}

/// The corners of the gem's block a spark lands in: the top right, the
/// bottom right, the bottom left and the top left — clockwise.
const CORNERS: [(usize, usize); 4] = [(0, 8), (2, 7), (2, 1), (0, 0)];

/// The one spark in each of `stills`, which may change nothing else.
fn twinkle(stills: &[Still]) -> Vec<(usize, usize, char)> {
    let rest = rest_rows(Mascot::Gem);
    stills
        .iter()
        .map(|still| {
            let rows = still.pose.rows();
            let lit = sparks(&rows);
            assert_eq!(lit.len(), 1, "{rows:?}");
            let (row, col, _) = lit[0];
            assert_eq!(changed_cells(&rest, &rows), [(row, col)], "{rows:?}");
            lit[0]
        })
        .collect()
}

#[test]
fn a_twinkle_grows_and_fades_in_a_corner_the_stone_leaves_bare() {
    let up = twinkle(&trick(Mascot::Gem, &GEM_TWINKLE_UP));
    assert!(up.iter().all(|&(row, col, _)| (row, col) == CORNERS[0]));
    let glyphs: String = up.iter().map(|&(_, _, glyph)| glyph).collect();
    assert_eq!(glyphs, "·✢✶✢·", "it grows to a star and fades");
    let down = twinkle(&trick(Mascot::Gem, &GEM_TWINKLE_DOWN));
    assert!(down.iter().all(|&(row, col, _)| (row, col) == CORNERS[2]));
    // Both: the top corner, then the opposite one below.
    let both = twinkle(
        &trick(Mascot::Gem, &GEM_TWINKLE_BOTH)
            .into_iter()
            .filter(|still| still.pose != MascotPose::rest(Mascot::Gem))
            .collect::<Vec<_>>(),
    );
    assert_eq!((both[0].0, both[0].1), CORNERS[0]);
    let last = both[both.len() - 1];
    assert_eq!((last.0, last.1), CORNERS[2]);
}

#[test]
fn the_gems_sparkle_goes_round_all_four_corners() {
    let round = twinkle(&trick(Mascot::Gem, &GEM_SPARKLE_ROUND));
    let mut visited: Vec<(usize, usize)> = round.iter().map(|&(row, col, _)| (row, col)).collect();
    visited.dedup();
    assert_eq!(visited, CORNERS, "clockwise from the top right");
    assert!(round.iter().any(|&(_, _, glyph)| glyph == '✶'));
}

#[test]
fn the_gem_rocks_on_its_point() {
    let open = all_eyes(Mascot::Gem, 'o');
    let stills = trick(Mascot::Gem, &GEM_ROCK);
    let moves: Vec<Shift> = stills
        .iter()
        .map(|still| shift_of(Mascot::Gem, &still.pose.rows()).expect("whole"))
        .collect();
    assert_eq!(
        moves,
        [(0, -1, open.clone()), (0, 0, open.clone()), (0, 1, open)]
    );
    assert!(
        stills[0].hold >= ms(200),
        "it tips and stays tipped a moment"
    );
}

#[test]
fn the_gems_facet_pulses() {
    let rest = rest_rows(Mascot::Gem);
    let resting = MascotPose::rest(Mascot::Gem);
    let stills = trick(Mascot::Gem, &GEM_PULSE);
    let open: Vec<&Still> = stills
        .iter()
        .filter(|still| still.pose != resting)
        .collect();
    assert_eq!(open.len(), 2, "twice");
    for still in open {
        let rows = still.pose.rows();
        assert_eq!(changed_cells(&rest, &rows), [(1, 4)]);
        assert_eq!(glyph(&rows, 1, 4), '▂', "the facet opens wide");
    }
}

#[test]
fn a_sided_gesture_the_other_way_is_its_mirror_image() {
    // Every mascot is the same either side of its middle, so "left" and
    // "right" are one move seen in a mirror: the same stills, turned.
    for mascot in Mascot::ALL {
        let width = mascot.art_width();
        for gesture in repertoire(mascot) {
            // A glint is light, not art, and has a rule of its own.
            if gesture.mirrored() == gesture || matches!(gesture, Gesture::Glint(_)) {
                continue;
            }
            let turned: Vec<(Vec<String>, Duration)> = mascot
                .stills(gesture)
                .iter()
                .map(|still| (mirrored(&still.pose.rows(), width), still.hold))
                .collect();
            let other: Vec<(Vec<String>, Duration)> = mascot
                .stills(gesture.mirrored())
                .iter()
                .map(|still| (still.pose.rows(), still.hold))
                .collect();
            assert_eq!(other, turned, "{} {gesture:?}", mascot.name());
        }
    }
}

#[test]
fn every_mascot_rests_the_same_in_a_mirror() {
    // What the rule above stands on.
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        assert_eq!(
            mirrored(&rest, mascot.art_width()),
            rest,
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn only_the_sided_gestures_change_in_a_mirror() {
    for gesture in [
        Gesture::Blink,
        Gesture::Cross,
        Gesture::Widen,
        Gesture::Squint,
        Gesture::Doze,
        Gesture::Signature,
        Gesture::Hop,
        Gesture::HappyHop,
        Gesture::Twirl,
        Gesture::Cheer,
        Gesture::Patter,
        Gesture::Glow,
        Gesture::Ripple,
    ] {
        assert_eq!(gesture.mirrored(), gesture);
    }
    for sided in [
        Gesture::Wink,
        Gesture::Glance,
        Gesture::Look,
        Gesture::Dart,
        Gesture::Huh,
        Gesture::Flourish,
        Gesture::Wiggle,
        Gesture::Peek,
        Gesture::Dance,
        Gesture::Wave,
        Gesture::Tap,
        Gesture::Glint,
        Gesture::Prism,
    ] {
        let (left, right) = (sided(Side::Left), sided(Side::Right));
        assert_eq!(left.mirrored(), right);
        assert_eq!(right.mirrored(), left);
    }
    // Every gesture is listed, each sided one both ways.
    assert_eq!(Gesture::ALL.len(), 13 + 13 * 2);
    for gesture in Gesture::ALL {
        assert!(Gesture::ALL.contains(&gesture.mirrored()));
    }
}

/// Whether `pose`'s light falls on any glyph of its art.
fn lights_something(pose: &MascotPose) -> bool {
    (0..pose.rows().len()).any(|row| (0..9).any(|col| pose.light(col, row) > 0.0))
}

/// `mascot` at rest with a glint centred on `centre` — the still of its
/// sweep that sits there.
fn glint_at(mascot: Mascot, centre: i8) -> MascotPose {
    mascot
        .stills(Gesture::Glint(Side::Left))
        .iter()
        .map(|still| still.pose)
        .find(|pose| pose.glint == Some(centre))
        .expect("the sweep passes there")
}

#[test]
fn a_glint_is_a_leaning_band_three_cells_wide() {
    // The skitterer's upper rows are solid, so every cell under the band
    // shows it.
    let pose = glint_at(Mascot::Skiter, 4);
    let rows = pose.rows();
    // On the middle row the band is centred on the pose's column: full
    // under it, half a column off, nothing two off.
    assert_eq!(pose.light(4, 1), 1.0);
    assert_eq!(pose.light(3, 1), 0.5);
    assert_eq!(pose.light(5, 1), 0.5);
    assert_eq!(pose.light(2, 1), 0.0);
    assert_eq!(pose.light(6, 1), 0.0);
    // It leans like a `/`: a column further right on the row above, a
    // column further left on the row below.
    assert_eq!(pose.light(5, 0), 1.0);
    assert_eq!(pose.light(3, 2), 1.0);
    // Light shows on ink: a blank cell under the band is not lit…
    assert_eq!(glyph(&rows, 2, 4), ' ');
    assert_eq!(pose.light(4, 2), 0.0);
    // …nor is anything past the art, or with no light on the mascot.
    assert_eq!(pose.light(9, 1), 0.0);
    assert_eq!(pose.light(4, 3), 0.0);
    assert_eq!(MascotPose::rest(Mascot::Skiter).light(4, 1), 0.0);
}

#[test]
fn a_glint_crosses_the_resting_art_from_edge_to_edge() {
    for mascot in Mascot::ALL {
        let stills = mascot.stills(Gesture::Glint(Side::Left));
        let centres: Vec<i8> = stills
            .iter()
            .map(|still| {
                assert_eq!(
                    still.pose.rows(),
                    rest_rows(mascot),
                    "a glint moves no glyph"
                );
                assert_eq!(still.pose.glow, 0);
                assert!(
                    lights_something(&still.pose),
                    "{}: a still that lights nothing is a frame drawn for nothing",
                    mascot.name()
                );
                still.pose.glint.expect("a glint still carries its centre")
            })
            .collect();
        // One column a still, never stalling, from the first position that
        // lights a glyph to the last: it enters at the left edge and leaves
        // at the right.
        assert!(
            centres.windows(2).all(|pair| pair[1] == pair[0] + 1),
            "{centres:?}"
        );
        let width = i8::try_from(mascot.art_width()).expect("a narrow block");
        assert!(centres[0] < 0, "{}: {centres:?}", mascot.name());
        assert!(
            centres[centres.len() - 1] >= width - 1,
            "{}: {centres:?}",
            mascot.name()
        );
        assert!(
            stills.windows(2).all(|pair| pair[0].hold == pair[1].hold),
            "a steady sweep"
        );
        let whole: Duration = stills.iter().map(|still| still.hold).sum();
        assert!(
            whole >= ms(350) && whole <= ms(650),
            "{}: the sweep takes {whole:?}",
            mascot.name()
        );
    }
}

#[test]
fn a_glint_from_the_right_is_the_same_sweep_backwards() {
    for mascot in Mascot::ALL {
        let mut there = poses(&mascot.stills(Gesture::Glint(Side::Left)));
        let back = poses(&mascot.stills(Gesture::Glint(Side::Right)));
        there.reverse();
        assert_eq!(back, there, "{}", mascot.name());
    }
}

#[test]
fn a_glow_swells_and_fades_over_the_whole_mascot() {
    for mascot in Mascot::ALL {
        let stills = mascot.stills(Gesture::Glow);
        let levels: Vec<u8> = stills
            .iter()
            .map(|still| {
                assert_eq!(
                    still.pose.rows(),
                    rest_rows(mascot),
                    "a glow moves no glyph"
                );
                assert_eq!(still.pose.glint, None);
                still.pose.glow
            })
            .collect();
        // Up to one peak and down again, the same way it came.
        let peak = levels.len() / 2;
        assert!(
            levels[..=peak].windows(2).all(|pair| pair[1] > pair[0]),
            "{levels:?}"
        );
        let mut fading = levels.clone();
        fading.reverse();
        assert_eq!(fading, levels, "{levels:?}");
        assert!(levels[0] > 0 && levels[peak] <= 100, "{levels:?}");
        // Every glyph is lit alike, and no blank cell is lit at all.
        let pose = stills[peak].pose;
        let rows = pose.rows();
        for (row, glyphs) in rows.iter().enumerate() {
            for col in 0..9 {
                let inked = glyphs.chars().nth(col).is_some_and(|glyph| glyph != ' ');
                let expected = if inked {
                    f32::from(levels[peak]) / 100.0
                } else {
                    0.0
                };
                assert_eq!(
                    pose.light(col, row),
                    expected,
                    "{} {row},{col}",
                    mascot.name()
                );
            }
        }
        let whole: Duration = stills.iter().map(|still| still.hold).sum();
        assert!(
            whole >= ms(300) && whole <= ms(700),
            "{}: the glow takes {whole:?}",
            mascot.name()
        );
    }
}

// ===== the acts =====

/// Whether `pose` tints any glyph of its art with a hue.
fn tints_something(pose: &MascotPose) -> bool {
    (0..pose.rows().len()).any(|row| (0..9).any(|col| pose.hue(col, row).is_some()))
}

/// How far a glyph is from the middle of the block, in columns — a row
/// counts for two, a cell being twice as tall as it is wide.
fn from_middle(col: usize, row: usize) -> f32 {
    let (across, down) = (col as f32 - 4.0, (row as f32 - 1.0) * 2.0);
    (across * across + down * down).sqrt()
}

#[test]
fn a_ripple_of_light_spreads_from_the_middle() {
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Ripple);
        assert!(
            stills.len() >= 5,
            "{}: {} stills",
            mascot.name(),
            stills.len()
        );
        let mut last_reach = -1.0_f32;
        for (index, still) in stills.iter().enumerate() {
            let pose = still.pose;
            assert_eq!(pose.rows(), rest, "light moves no glyph");
            assert_eq!(pose.ripple, Some(index as u8), "a column further a still");
            assert_eq!((pose.glint, pose.glow, pose.prism), (None, 0, None));
            assert!(
                lights_something(&pose),
                "{}: still {index} lights nothing",
                mascot.name()
            );
            // The ring: its light sits further from the middle each still.
            let (mut weight, mut reach) = (0.0_f32, 0.0_f32);
            for (row, glyphs) in rest.iter().enumerate() {
                for col in 0..glyphs.chars().count() {
                    let light = pose.light(col, row);
                    assert!((0.0..=1.0).contains(&light));
                    if glyph(&rest, row, col) == ' ' {
                        assert_eq!(light, 0.0, "light shows on ink");
                    }
                    weight += light;
                    reach += light * from_middle(col, row);
                }
            }
            let reach = reach / weight;
            assert!(
                reach > last_reach,
                "{}: still {index} reaches {reach}, the last {last_reach}",
                mascot.name()
            );
            last_reach = reach;
        }
        // It starts in the very middle, at full strength, and nowhere
        // further than a cell away.
        let first = stills[0].pose;
        assert_eq!(first.light(4, 1), 1.0, "{}", mascot.name());
        assert_eq!(first.light(1, 1), 0.0, "{}", mascot.name());
        // …and has left the middle by the time it reaches the edge.
        assert_eq!(stills[stills.len() - 1].pose.light(4, 1), 0.0);
        let whole: Duration = stills.iter().map(|still| still.hold).sum();
        assert!(whole <= ms(500), "{}: a pulse, not a wash", mascot.name());
    }
}

#[test]
fn a_rainbow_band_crosses_the_mascot() {
    for mascot in Mascot::ALL {
        let rest = rest_rows(mascot);
        let stills = mascot.stills(Gesture::Prism(Side::Left));
        let centres: Vec<i8> = stills
            .iter()
            .map(|still| still.pose.prism.expect("a band"))
            .collect();
        assert!(
            centres.windows(2).all(|pair| pair[1] == pair[0] + 1),
            "{}: a column a still, left to right: {centres:?}",
            mascot.name()
        );
        for still in &stills {
            let pose = still.pose;
            assert_eq!(pose.rows(), rest, "colour moves no glyph");
            assert_eq!((pose.glint, pose.glow, pose.ripple), (None, 0, None));
            assert!(!lights_something(&pose), "a band of colour, not of light");
            assert!(
                tints_something(&pose),
                "{}: the band at {:?} tints nothing",
                mascot.name(),
                pose.prism
            );
            for (row, glyphs) in rest.iter().enumerate() {
                for col in 0..9 {
                    if glyphs.chars().nth(col).is_none_or(|glyph| glyph == ' ') {
                        assert_eq!(pose.hue(col, row), None, "colour shows on ink");
                    }
                }
            }
        }
        // Every glyph is washed whole as the band passes over it…
        for (row, glyphs) in rest.iter().enumerate() {
            for (col, glyph) in glyphs.chars().enumerate() {
                if glyph == ' ' {
                    continue;
                }
                assert!(
                    stills.iter().any(|still| still
                        .pose
                        .hue(col, row)
                        .is_some_and(|(_, strength)| strength == 1.0)),
                    "{}: {row},{col} never wears the band",
                    mascot.name()
                );
            }
        }
        // …and the sweep off the edges is no still at all: it opens and
        // closes on a tinted mascot, a column either side of which is none.
        let outside = |centre: i8| {
            let mut pose = MascotPose::rest(mascot);
            pose.prism = Some(centre);
            pose
        };
        assert!(!tints_something(&outside(centres[0] - 1)));
        assert!(!tints_something(&outside(centres[centres.len() - 1] + 1)));
        // From the right it is the same sweep backwards.
        let mut backwards = poses(&mascot.stills(Gesture::Prism(Side::Right)));
        backwards.reverse();
        assert_eq!(backwards, poses(&stills), "{}", mascot.name());
    }
}

#[test]
fn the_band_holds_the_spectrum_in_order_and_leans_like_the_glint() {
    // The skitterer's upper rows are solid, so every cell under the band
    // shows it. Centred on the block the band covers all nine columns.
    let mut pose = MascotPose::rest(Mascot::Skiter);
    pose.prism = Some(4);
    let across: Vec<(f32, f32)> = (0..9)
        .map(|col| pose.hue(col, 1).expect("under the band"))
        .collect();
    let places: Vec<f32> = across.iter().map(|&(place, _)| place).collect();
    assert!(
        places.windows(2).all(|pair| pair[1] > pair[0]),
        "one end of the spectrum to the other: {places:?}"
    );
    assert!(places[0] < 0.1 && places[8] > 0.9, "{places:?}");
    assert!(
        (places[4] - 0.5).abs() < 1e-6,
        "the middle hue in the middle"
    );
    // Whole across the band, fading on its outermost column.
    let strengths: Vec<f32> = across.iter().map(|&(_, strength)| strength).collect();
    assert_eq!(strengths[1..8], [1.0; 7]);
    assert_eq!((strengths[0], strengths[8]), (0.5, 0.5));
    // It leans a column a row, like a `/`: the row above wears each hue a
    // column further right.
    for col in 1..8 {
        assert_eq!(pose.hue(col + 1, 0), pose.hue(col, 1), "col {col}");
    }
}

#[test]
fn every_mascot_has_plenty_of_moves_and_of_looks() {
    for mascot in Mascot::ALL {
        for (kind, least, acts) in [("moves", 10, mascot.moves()), ("looks", 6, mascot.looks())] {
            assert!(
                acts.len() >= least,
                "{}: only {} {kind}",
                mascot.name(),
                acts.len()
            );
            for (index, act) in acts.iter().enumerate() {
                assert!(
                    !matches!(act.first(), None | Some(Beat::Rest(_)))
                        && !matches!(act.last(), None | Some(Beat::Rest(_))),
                    "{} {kind} {index}: an act opens and ends on something done",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn only_one_look_is_a_bare_blink() {
    // The rest of a mascot's blinking closes some other act.
    for mascot in Mascot::ALL {
        let bare = mascot
            .looks()
            .iter()
            .filter(|act| {
                act.iter()
                    .all(|beat| matches!(beat, Beat::Rest(_) | Beat::Do(Gesture::Blink)))
            })
            .count();
        assert_eq!(bare, 1, "{}", mascot.name());
    }
}

#[test]
fn a_mascot_blinks_twice_as_it_wakes() {
    for mascot in TWO_EYED {
        let doze = mascot
            .looks()
            .iter()
            .find(|act| act.contains(&Beat::Do(Gesture::Doze)))
            .expect("it dozes");
        let after: Vec<&Beat> = doze
            .iter()
            .skip_while(|beat| **beat != Beat::Do(Gesture::Doze))
            .skip(1)
            .filter(|beat| matches!(beat, Beat::Do(_)))
            .collect();
        assert_eq!(
            after,
            [&Beat::Do(Gesture::Blink), &Beat::Do(Gesture::Blink)]
        );
    }
}

#[test]
fn a_twirl_leaves_it_dizzy() {
    // Round it goes — and its eyes cross, and it blinks them straight.
    for mascot in TWO_EYED {
        let twirl = mascot
            .moves()
            .iter()
            .find(|act| act.contains(&Beat::Do(Gesture::Twirl)))
            .expect("it twirls");
        let after: Vec<&Beat> = twirl
            .iter()
            .skip_while(|beat| **beat != Beat::Do(Gesture::Twirl))
            .skip(1)
            .filter(|beat| matches!(beat, Beat::Do(_)))
            .collect();
        assert_eq!(
            after,
            [&Beat::Do(Gesture::Cross), &Beat::Do(Gesture::Blink)],
            "{}",
            mascot.name()
        );
    }
}

#[test]
fn no_two_acts_of_a_mascot_play_alike() {
    // The schedule's variety is only as good as its list: an act that plays
    // the same as another is one act listed twice.
    for mascot in Mascot::ALL {
        let mut seen: Vec<Played> = Vec::new();
        for act in mascot.moves().iter().chain(mascot.looks()) {
            for flipped in [false, true] {
                let spans = played(mascot, act, flipped);
                if flipped && spans == played(mascot, act, false) {
                    continue;
                }
                assert!(!seen.contains(&spans), "{}: {act:?}", mascot.name());
                seen.push(spans);
            }
        }
    }
}

/// Whether `gesture` is a look: the eyes — the gem's facet — and nothing
/// else (a doze alone sags the body as it nods off).
const fn is_look(gesture: Gesture) -> bool {
    matches!(
        gesture,
        Gesture::Blink
            | Gesture::Wink(_)
            | Gesture::Glance(_)
            | Gesture::Look(_)
            | Gesture::Dart(_)
            | Gesture::Cross
            | Gesture::Widen
            | Gesture::Squint
            | Gesture::Huh(_)
            | Gesture::Doze
    )
}

/// Whether every still of `stills` changes nothing of `mascot` but its eyes
/// (its facet), and lights nothing.
fn only_eyes(mascot: Mascot, stills: &[Still]) -> bool {
    let rest = rest_rows(mascot);
    stills.iter().all(|still| {
        still.pose.glint.is_none()
            && still.pose.glow == 0
            && changed_cells(&rest, &still.pose.rows())
                .iter()
                .all(|cell| eye_region(mascot).contains(cell))
    })
}

#[test]
fn a_look_moves_the_eyes_and_a_move_moves_more() {
    // What the schedule alternates between: a look is the eyes (the gem's
    // facet) and nothing else; a move is the body or the light.
    for mascot in Mascot::ALL {
        for gesture in repertoire(mascot) {
            if is_look(gesture) && gesture != Gesture::Doze {
                assert!(
                    only_eyes(mascot, &mascot.stills(gesture)),
                    "{}: {gesture:?} moves more than the eyes",
                    mascot.name()
                );
            }
        }
        for act in mascot.looks() {
            for beat in *act {
                match *beat {
                    Beat::Do(gesture) => assert!(
                        is_look(gesture),
                        "{}: {gesture:?} among the looks",
                        mascot.name()
                    ),
                    Beat::Trick(trick) => assert!(
                        only_eyes(mascot, &mascot.trick_stills(trick, false)),
                        "{}: {trick:?} among the looks",
                        mascot.name()
                    ),
                    Beat::Rest(_) => {}
                }
            }
        }
        for act in mascot.moves() {
            let moves_more = act.iter().any(|beat| match *beat {
                Beat::Do(gesture) => !is_look(gesture),
                Beat::Trick(trick) => !only_eyes(mascot, &mascot.trick_stills(trick, false)),
                Beat::Rest(_) => false,
            });
            assert!(moves_more, "{}: {act:?} among the moves", mascot.name());
        }
    }
}

#[test]
fn every_act_fits_its_bar() {
    // An act starts no earlier than `MOTION_ACT_EARLIEST` into its bar and
    // the bar's last 700 ms are at rest, so that is all the room it has.
    let room = MOTION_BAR - ms(700) - MOTION_ACT_EARLIEST;
    for mascot in Mascot::ALL {
        for act in mascot.moves().iter().chain(mascot.looks()) {
            assert!(
                length(mascot, act) <= room,
                "{}: {act:?} takes {:?}",
                mascot.name(),
                length(mascot, act)
            );
        }
        assert!(
            length(mascot, GREETING) <= MOTION_BAR - ms(700) - MOTION_GREETING_DELAY,
            "{}: the greeting takes {:?}",
            mascot.name(),
            length(mascot, GREETING)
        );
    }
}

// ===== the schedule =====

#[test]
fn a_mascot_rests_until_its_greeting() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            let opening = mascot_motion(mascot, seed, Duration::ZERO);
            assert_eq!(opening.pose, MascotPose::rest(mascot));
            assert_eq!(opening.holds, MOTION_GREETING_DELAY);
            let nearly = mascot_motion(mascot, seed, MOTION_GREETING_DELAY - ms(1));
            assert_eq!(nearly.pose, MascotPose::rest(mascot));
            assert_eq!(nearly.holds, ms(1), "the hold is what is left of it");
            let begun = mascot_motion(mascot, seed, MOTION_GREETING_DELAY);
            assert_ne!(begun.pose, MascotPose::rest(mascot), "{}", mascot.name());
        }
    }
}

#[test]
fn the_greeting_is_a_glint_then_the_signature_then_a_blink() {
    for mascot in Mascot::ALL {
        let rest = MascotPose::rest(mascot);
        let mut expected = vec![rest];
        for gesture in [
            Gesture::Glint(Side::Left),
            Gesture::Signature,
            Gesture::Blink,
        ] {
            expected.extend(poses(&mascot.stills(gesture)));
            expected.push(rest);
        }
        for seed in SEEDS {
            let visited: Vec<MascotPose> = walk(mascot, seed, Duration::ZERO, MOTION_BAR)
                .into_iter()
                .map(|(_, pose)| pose)
                .collect();
            assert_eq!(
                visited,
                folded(expected.clone()),
                "{} seed {seed}",
                mascot.name()
            );
        }
    }
}

#[test]
fn the_greeting_does_not_depend_on_the_seed() {
    // The first thing a mascot does is the same at every launch.
    for mascot in Mascot::ALL {
        let first = walk(mascot, SEEDS[0], Duration::ZERO, MOTION_BAR);
        for seed in SEEDS {
            assert_eq!(walk(mascot, seed, Duration::ZERO, MOTION_BAR), first);
        }
    }
}

#[test]
fn every_bar_opens_and_closes_at_rest() {
    // An act starts in the bar's middle and is over well before the bar is,
    // so two acts never run into each other.
    for mascot in Mascot::ALL {
        let rest = MascotPose::rest(mascot);
        for seed in SEEDS {
            for bar in 0..BARS {
                let opens = MOTION_BAR * bar;
                for into in (0..=600).step_by(50) {
                    assert_eq!(
                        kept_awake(mascot, seed, opens + ms(into)).pose,
                        rest,
                        "{} seed {seed} bar {bar}: {into}ms in",
                        mascot.name()
                    );
                }
                let closes = opens + MOTION_BAR;
                for before in (1..=700).step_by(50) {
                    assert_eq!(
                        kept_awake(mascot, seed, closes - ms(before)).pose,
                        rest,
                        "{} seed {seed} bar {bar}: {before}ms before its end",
                        mascot.name()
                    );
                }
            }
        }
    }
}

#[test]
fn acts_begin_in_the_middle_of_their_bars_and_are_spaced() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            let mut last = act_start(mascot, seed, 1);
            for bar in 1..BARS {
                let start = act_start(mascot, seed, bar);
                let into = start - MOTION_BAR * bar;
                assert!(
                    (MOTION_ACT_EARLIEST..=MOTION_ACT_LATEST).contains(&into),
                    "seed {seed} bar {bar}: the act begins {into:?} in"
                );
                if bar > 1 {
                    let gap = start - last;
                    assert!(
                        gap >= ms(2_700) && gap <= ms(5_300),
                        "seed {seed} bar {bar}: {gap:?} after the last act"
                    );
                }
                last = start;
            }
        }
    }
}

#[test]
fn acts_do_not_keep_time() {
    // An act every N seconds on the dot reads as a machine. The offsets
    // must actually vary from bar to bar.
    for seed in SEEDS {
        let offsets: Vec<Duration> = (1..BARS)
            .map(|bar| act_start(Mascot::Crest, seed, bar) - MOTION_BAR * bar)
            .collect();
        let distinct: std::collections::BTreeSet<Duration> = offsets.iter().copied().collect();
        assert!(
            distinct.len() > offsets.len() / 2,
            "seed {seed}: {} distinct offsets in {} bars",
            distinct.len(),
            offsets.len()
        );
    }
}

#[test]
fn a_long_act_starts_early_enough_to_finish() {
    // The start is scattered over what the act leaves of its bar: a doze
    // cannot begin as late as a blink can, and still it never begins on the
    // dot.
    let book = Book::of(Mascot::Crest);
    let doze = Mascot::Crest
        .looks()
        .iter()
        .position(|act| act.contains(&Beat::Do(Gesture::Doze)))
        .expect("the crest dozes");
    let room = MOTION_BAR - ms(700) - length(Mascot::Crest, Mascot::Crest.looks()[doze]);
    assert!(room < MOTION_ACT_LATEST, "the doze is the long one");
    let mut offsets = std::collections::BTreeSet::new();
    for seed in 0..40 {
        for bar in (2..BARS).step_by(2) {
            let (_, turn) = turn_of(bar);
            let looks = Mascot::Crest.looks().len();
            if dealt(
                seed,
                Kind::Look,
                turn,
                looks,
                Mascot::Crest.late(Kind::Look),
            ) != doze
            {
                continue;
            }
            assert_eq!(book.act_of(seed, bar), (Kind::Look, doze, false));
            offsets.insert(act_start(Mascot::Crest, seed, bar) - MOTION_BAR * bar);
        }
    }
    assert!(offsets.len() > 10, "{} starts", offsets.len());
    assert!(offsets.iter().all(|&into| into <= room), "{offsets:?}");
    assert!(
        offsets.iter().any(|&into| into > room - ms(200)),
        "it uses the room it has"
    );
}

#[test]
fn a_hold_runs_exactly_to_the_next_pose_that_differs() {
    // The boundary sleeps for `holds` and draws again, so every wake must
    // have something new to draw — and nothing may change before it.
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            let visited = walk(mascot, seed, Duration::ZERO, MOTION_BAR * 40);
            for pair in visited.windows(2) {
                let ((at, pose), (next_at, next)) = (pair[0], pair[1]);
                assert_ne!(
                    painted(&pose),
                    painted(&next),
                    "{} seed {seed}: woke at {next_at:?} to what was already drawn",
                    mascot.name()
                );
                assert_eq!(
                    kept_awake(mascot, seed, next_at - ms(1)).pose,
                    pose,
                    "{} seed {seed}: the pose from {at:?} changed early",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn a_resting_mascot_asks_for_nothing_until_its_next_act() {
    // Between acts nothing is drawn at all: the rest after one act holds
    // straight through to the next bar's act, never waking at the boundary.
    for seed in SEEDS {
        for bar in 1..BARS {
            let closing = MOTION_BAR * (bar + 1) - ms(200);
            let motion = kept_awake(Mascot::Crest, seed, closing);
            assert_eq!(motion.pose, MascotPose::rest(Mascot::Crest));
            assert_eq!(
                closing + motion.holds,
                act_start(Mascot::Crest, seed, bar + 1),
                "seed {seed} bar {bar}"
            );
        }
    }
}

#[test]
fn a_deal_plays_every_act_once_a_cycle() {
    // The acts of a kind are dealt like a shuffled deck: all of them go by
    // before any comes round again.
    for kind in [Kind::Move, Kind::Look] {
        for count in 3..=9usize {
            for seed in 0..50 {
                for cycle in 0..12 {
                    let mut hand: Vec<usize> = (0..count)
                        .map(|slot| dealt(seed, kind, (cycle * count + slot) as u64, count, None))
                        .collect();
                    hand.sort_unstable();
                    assert_eq!(
                        hand,
                        (0..count).collect::<Vec<_>>(),
                        "seed {seed} {kind:?} cycle {cycle} of {count}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_late_act_sits_out_the_first_deal() {
    // The first deal is every act but the late one; from the second on, the
    // late one is in the deck with the rest.
    for kind in [Kind::Move, Kind::Look] {
        for count in 4..=9usize {
            for seed in 0..30 {
                for late in 0..count {
                    let deal = |turn: usize| dealt(seed, kind, turn as u64, count, Some(late));
                    let mut first: Vec<usize> = (0..count - 1).map(deal).collect();
                    first.sort_unstable();
                    let all_but: Vec<usize> = (0..count).filter(|&act| act != late).collect();
                    assert_eq!(
                        first, all_but,
                        "seed {seed} {kind:?} of {count}, late {late}"
                    );
                    for cycle in 0..8 {
                        let from = count - 1 + cycle * count;
                        let mut hand: Vec<usize> = (from..from + count).map(deal).collect();
                        hand.sort_unstable();
                        assert_eq!(
                            hand,
                            (0..count).collect::<Vec<_>>(),
                            "seed {seed} {kind:?} cycle {cycle}, late {late}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn no_act_is_dealt_twice_in_a_row() {
    // Not within a cycle — every act is dealt once — and not across the join
    // between two, where the last of one deal could meet itself.
    for kind in [Kind::Move, Kind::Look] {
        for count in 3..=9usize {
            for seed in 0..300 {
                let lates = std::iter::once(None).chain((0..count).map(Some));
                for late in lates {
                    let turns: Vec<usize> = (0..count as u64 * 12)
                        .map(|turn| dealt(seed, kind, turn, count, late))
                        .collect();
                    assert!(
                        turns.windows(2).all(|pair| pair[0] != pair[1]),
                        "seed {seed} {kind:?} of {count}, late {late:?}: {turns:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn each_cycle_is_dealt_afresh() {
    // A fixed order would be a loop the eye learns. Each cycle's order is
    // its own, another seed's is another, and the moves are not dealt in the
    // looks' order.
    let count = 8;
    let hand = |seed, kind, cycle: u64| -> Vec<usize> {
        (0..count as u64)
            .map(|slot| dealt(seed, kind, cycle * count as u64 + slot, count, None))
            .collect()
    };
    let cycles: std::collections::BTreeSet<Vec<usize>> =
        (0..40).map(|cycle| hand(7, Kind::Move, cycle)).collect();
    assert!(cycles.len() >= 38, "{} orders in 40 cycles", cycles.len());
    let seeds: std::collections::BTreeSet<Vec<usize>> =
        (0..40).map(|seed| hand(seed, Kind::Move, 0)).collect();
    assert!(seeds.len() >= 38, "{} orders over 40 seeds", seeds.len());
    assert_ne!(hand(7, Kind::Move, 0), hand(7, Kind::Look, 0));
    assert_eq!(
        hand(7, Kind::Move, 3),
        hand(7, Kind::Move, 3),
        "one seed, one order"
    );
    // Every act leads a cycle sooner or later: the deal is not lopsided.
    let leaders: std::collections::BTreeSet<usize> = (0..200)
        .map(|seed| dealt(seed, Kind::Move, count as u64, count, None))
        .collect();
    assert_eq!(leaders.len(), count);
}

#[test]
fn the_first_deal_does_not_open_on_what_the_greeting_showed() {
    // The greeting has just crossed the mascot with a glint, made the
    // signature and closed on a blink. The signature leads the moves and the
    // glint closes them, the bare blink leads the looks — and the first
    // cycle opens on none of the three. Any other act can come first, the
    // late one aside.
    for mascot in Mascot::ALL {
        let moves = mascot.moves();
        assert_eq!(moves[0], [Beat::Do(Gesture::Signature)]);
        assert_eq!(
            moves[moves.len() - 1],
            [Beat::Do(Gesture::Glint(Side::Left))]
        );
        assert_eq!(mascot.looks()[0], [Beat::Do(Gesture::Blink)]);
    }
    for count in 4..=9usize {
        let firsts = |kind, late| -> std::collections::BTreeSet<usize> {
            (0..600)
                .map(|seed| dealt(seed, kind, 0, count, late))
                .collect()
        };
        assert_eq!(
            firsts(Kind::Move, None),
            (1..count - 1).collect(),
            "moves of {count}: any but the first and the last can open"
        );
        assert_eq!(
            firsts(Kind::Look, None),
            (1..count).collect(),
            "looks of {count}: any but the first can open"
        );
        assert_eq!(
            firsts(Kind::Look, Some(count - 1)),
            (1..count - 1).collect(),
            "looks of {count}: nor the late one"
        );
    }
}

#[test]
fn the_doze_is_the_late_look() {
    // A mascot does not nod off the moment it has said hello: its doze waits
    // for the second deal of its looks.
    for mascot in Mascot::ALL {
        let doze = mascot
            .looks()
            .iter()
            .position(|act| act.contains(&Beat::Do(Gesture::Doze)));
        assert_eq!(mascot.late(Kind::Look), doze, "{}", mascot.name());
        assert_eq!(mascot.late(Kind::Move), None, "{}", mascot.name());
    }
}

#[test]
fn a_mascot_dozes_only_once_it_has_idled_a_while() {
    for mascot in TWO_EYED {
        let book = Book::of(mascot);
        let looks = mascot.looks().len() as u32;
        let doze = mascot.late(Kind::Look).expect("it dozes");
        for seed in 0..30 {
            // Its first deal of looks — more than half a minute — no doze…
            let first_deal = 2..=2 * (looks - 1);
            for bar in first_deal.clone().step_by(2) {
                assert_ne!(
                    book.act_of(seed, bar),
                    (Kind::Look, doze, false),
                    "{} seed {seed} bar {bar}",
                    mascot.name()
                );
            }
            // …and in the next, it does.
            let next = (2 * looks..2 * (2 * looks - 1) + 1).step_by(2);
            assert!(
                next.into_iter()
                    .any(|bar| book.act_of(seed, bar) == (Kind::Look, doze, false)),
                "{} seed {seed}: never dozes",
                mascot.name()
            );
        }
        assert!(MOTION_BAR * 2 * (looks - 1) >= Duration::from_secs(30));
    }
}

#[test]
fn the_first_idle_act_is_new_to_the_banner() {
    // …and so on the timeline: whatever a mascot does first after its
    // greeting, it is not the glint or the signature over again.
    for mascot in Mascot::ALL {
        let book = Book::of(mascot);
        let moves = mascot.moves();
        for seed in 0..60 {
            let (kind, index, _) = book.act_of(seed, 1);
            assert_eq!(kind, Kind::Move, "{} seed {seed}", mascot.name());
            assert!(
                index != 0 && index != moves.len() - 1,
                "{} seed {seed}: {:?} straight after the greeting",
                mascot.name(),
                moves[index]
            );
            let (kind, index, _) = book.act_of(seed, 2);
            assert_eq!(kind, Kind::Look, "{} seed {seed}", mascot.name());
            assert_ne!(index, 0, "{} seed {seed}: a bare blink", mascot.name());
        }
    }
}

#[test]
fn moves_and_looks_take_turns_and_play_what_is_dealt() {
    // After the greeting the mascot makes a move, then gives a look, then a
    // move again — so no stretch of an idle banner is all eyes — and each is
    // the next one off its deck.
    for mascot in Mascot::ALL {
        let book = Book::of(mascot);
        for seed in SEEDS {
            for bar in 1..40 {
                let (kind, turn) = turn_of(bar);
                let count = acts(mascot, kind).len();
                let expected = dealt(seed, kind, turn, count, mascot.late(kind));
                let (played_kind, index, _) = book.act_of(seed, bar);
                assert_eq!(
                    (played_kind, index),
                    (kind, expected),
                    "{} seed {seed} bar {bar}",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn a_sided_act_plays_both_ways() {
    // Which eye winks, which way it glances first, which arm waves: a coin
    // flipped for every bar.
    for mascot in Mascot::ALL {
        let book = Book::of(mascot);
        let (mut as_written, mut flipped) = (0, 0);
        for bar in 1..200 {
            let key = book.act_of(5, bar);
            if !book.is_sided(key) {
                continue;
            }
            if key.2 {
                flipped += 1;
            } else {
                as_written += 1;
            }
        }
        assert!(
            as_written >= 10 && flipped >= 10,
            "{}: {as_written} as written, {flipped} flipped",
            mascot.name()
        );
    }
}

#[test]
fn a_bare_blink_is_a_small_share_of_what_a_mascot_does() {
    // A face at rest blinks, but a mascot that only ever blinks reads as a
    // loop. A blink is mostly punctuation — the end of a cheer, of a doze —
    // and over a long idle a bar that is nothing but blinking is at most one
    // in eight, while the mascot is seen doing at least nine different
    // things.
    for mascot in Mascot::ALL {
        let book = Book::of(mascot);
        let bars = 200;
        let mut blinks = 0;
        let mut seen = std::collections::BTreeSet::new();
        for bar in 1..=bars {
            let (kind, index, _) = book.act_of(3, bar);
            let only_blinks = acts(mascot, kind)[index]
                .iter()
                .all(|beat| matches!(beat, Beat::Rest(_) | Beat::Do(Gesture::Blink)));
            blinks += u32::from(only_blinks);
            seen.insert((kind == Kind::Move, index));
        }
        assert!(
            blinks * 8 <= bars,
            "{}: {blinks} of {bars} bars only blink",
            mascot.name()
        );
        assert!(
            seen.len() >= 9,
            "{}: {} different acts",
            mascot.name(),
            seen.len()
        );
    }
}

#[test]
fn half_a_minute_of_idling_shows_seven_different_things() {
    // What the banner is for: someone who watches it for half a minute after
    // the greeting sees seven acts, and no two of them are the same.
    assert!(MOTION_BAR * 8 <= Duration::from_secs(32));
    for mascot in Mascot::ALL {
        let book = Book::of(mascot);
        for seed in 0..40 {
            let seen: std::collections::BTreeSet<(bool, usize)> = (1..=7)
                .map(|bar| {
                    let (kind, index, _) = book.act_of(seed, bar);
                    (kind == Kind::Move, index)
                })
                .collect();
            assert_eq!(seen.len(), 7, "{} seed {seed}", mascot.name());
        }
    }
}

#[test]
fn the_schedule_is_the_seeds() {
    let starts = |seed| -> Vec<Duration> {
        (1..BARS)
            .map(|bar| act_start(Mascot::Crest, seed, bar))
            .collect()
    };
    assert_eq!(starts(7), starts(7), "one seed, one schedule");
    assert_ne!(starts(7), starts(8), "another seed, another schedule");
    // …and what plays is the seed's too, not only when.
    let acts = |seed| walk(Mascot::Crest, seed, MOTION_BAR, MOTION_BAR * 30);
    assert_eq!(acts(7), acts(7));
}

#[test]
fn the_timeline_runs_for_as_long_as_the_session_idles() {
    // A banner left up for a day still answers at once: fast asleep, a
    // breath at a time — and one kept awake all day still plays its bars.
    let day = Duration::from_secs(24 * 60 * 60);
    for mascot in Mascot::ALL {
        let motion = mascot_motion(mascot, 9, day);
        assert!(motion.holds > Duration::ZERO);
        assert!(motion.holds <= MOTION_BAR);
        assert_eq!(motion.pose.rows().len(), mascot.art().len());
        assert_eq!(holes(&motion.pose.rows()), 0, "{}: asleep", mascot.name());
        let awake = kept_awake(mascot, 9, day);
        assert!(awake.holds > Duration::ZERO);
        assert!(awake.holds <= MOTION_BAR * 2);
    }
    // …and at the end of time it does not overflow.
    let motion = mascot_motion(Mascot::Crest, u64::MAX, Duration::MAX);
    assert!(motion.holds > Duration::ZERO);
    let motion = kept_awake(Mascot::Crest, u64::MAX, Duration::MAX);
    assert!(motion.holds > Duration::ZERO);
}

// ===== noticing the user =====

/// Moments the tests have the mascot notice the user: before its greeting,
/// in the middle of it, mid-act, and just before a bar ends.
const NOTICED: [Duration; 4] = [
    Duration::from_millis(300),
    Duration::from_millis(1_500),
    Duration::from_millis(3 * 4_000 + 1_234),
    Duration::from_millis(7 * 4_000 + 3_900),
];

/// When a mascot that noticed the user at `noticed` takes its schedule up
/// again: the first bar boundary at or after its notice ends.
fn resumes(mascot: Mascot, noticed: Duration) -> Duration {
    let end = noticed + length(mascot, mascot.notice());
    let bar = MOTION_BAR.as_millis();
    ms(u64::try_from(end.as_millis().div_ceil(bar) * bar).expect("a short test"))
}

#[test]
fn every_mascot_notices_with_wide_eyes_then_something_glad() {
    for mascot in Mascot::ALL {
        let notice = mascot.notice();
        assert_eq!(notice[0], Beat::Do(Gesture::Widen), "{}", mascot.name());
        assert!(
            notice.iter().any(|beat| match *beat {
                Beat::Do(gesture) => !is_look(gesture),
                Beat::Trick(trick) => !only_eyes(mascot, &mascot.trick_stills(trick, false)),
                Beat::Rest(_) => false,
            }),
            "{}: and then it moves",
            mascot.name()
        );
        // A reaction, not a performance.
        assert!(
            length(mascot, notice) <= ms(1_500),
            "{}: {:?}",
            mascot.name(),
            length(mascot, notice)
        );
    }
}

#[test]
fn a_mascot_reacts_the_moment_it_notices_the_user() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            for noticed in NOTICED {
                let end = noticed + length(mascot, mascot.notice());
                let mut heard: Played = Vec::new();
                let mut at = noticed;
                while at < end {
                    let motion = noticing(mascot, seed, at, noticed);
                    heard.push((motion.pose, motion.holds));
                    at += motion.holds;
                }
                assert_eq!(
                    heard,
                    played(mascot, mascot.notice(), false),
                    "{} seed {seed} at {noticed:?}",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn after_noticing_it_rests_and_takes_its_schedule_up_at_the_next_bar() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            for noticed in NOTICED {
                let end = noticed + length(mascot, mascot.notice());
                let resume = resumes(mascot, noticed);
                let settled = noticing(mascot, seed, end, noticed);
                assert_eq!(settled.pose, MascotPose::rest(mascot));
                let bar = u32::try_from(resume.as_millis() / MOTION_BAR.as_millis()).expect("bar");
                assert_eq!(
                    end + settled.holds,
                    act_start(mascot, seed, bar),
                    "{} seed {seed} at {noticed:?}: at rest until the next act",
                    mascot.name()
                );
                for (at, pose) in walk(mascot, seed, resume, MOTION_BAR * 3) {
                    let motion = noticing(mascot, seed, at, noticed);
                    assert_eq!(motion, kept_awake(mascot, seed, at), "{at:?}");
                    assert_eq!(motion.pose, pose);
                }
            }
        }
    }
}

#[test]
fn until_it_notices_its_schedule_is_untouched() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            for noticed in NOTICED {
                for (at, pose) in walk(mascot, seed, Duration::ZERO, noticed) {
                    if at >= noticed {
                        break;
                    }
                    let motion = noticing(mascot, seed, at, noticed);
                    assert_eq!(motion.pose, pose, "{} seed {seed} {at:?}", mascot.name());
                }
            }
        }
    }
}

#[test]
fn a_notice_keeps_every_hold_exact() {
    // The boundary sleeps for `holds` around a notice as anywhere else.
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            for noticed in NOTICED {
                let mut visited = Vec::new();
                let mut at = Duration::ZERO;
                while at < noticed + MOTION_BAR * 4 {
                    let motion = noticing(mascot, seed, at, noticed);
                    assert!(motion.holds > Duration::ZERO);
                    visited.push((at, motion.pose));
                    at += motion.holds;
                }
                for pair in visited.windows(2) {
                    let ((at, pose), (next_at, next)) = (pair[0], pair[1]);
                    assert_ne!(
                        painted(&pose),
                        painted(&next),
                        "{} seed {seed} noticed {noticed:?}: woke at {next_at:?} to the same",
                        mascot.name()
                    );
                    assert_eq!(
                        noticing(mascot, seed, next_at - ms(1), noticed).pose,
                        pose,
                        "{} seed {seed} noticed {noticed:?}: the pose from {at:?} changed early",
                        mascot.name()
                    );
                }
            }
        }
    }
}

// ===== sleep =====

/// When a mascot roused at `roused` — and not since — is asleep from: the
/// first bar boundary a whole `MOTION_SLEEP_AFTER` later.
fn asleep_from(roused: Duration) -> Duration {
    let bar = MOTION_BAR.as_millis();
    let due = (roused + MOTION_SLEEP_AFTER).as_millis();
    ms(u64::try_from(due.div_ceil(bar) * bar).expect("a short test"))
}

/// The poses a sleeping mascot goes through from `from`, where it nods off:
/// the nod, then a breath out and a breath in.
fn slumber(mascot: Mascot, seed: u64, from: Duration) -> [MascotMotion; 3] {
    let nod = mascot_motion(mascot, seed, from);
    let out = mascot_motion(mascot, seed, from + nod.holds);
    let breath_in = mascot_motion(mascot, seed, from + nod.holds + out.holds);
    [nod, out, breath_in]
}

#[test]
fn a_mascot_left_alone_falls_asleep() {
    for mascot in Mascot::ALL {
        let rest = MascotPose::rest(mascot);
        for seed in SEEDS {
            let from = asleep_from(Duration::ZERO);
            // Awake to the end of its last bar, which closes at rest — and
            // that rest runs exactly to the moment it nods off.
            let before = mascot_motion(mascot, seed, from - ms(1));
            assert_eq!(before.pose, rest, "{}", mascot.name());
            assert_eq!(before.holds, ms(1));
            let [nod, out, breath_in] = slumber(mascot, seed, from);
            assert_ne!(
                painted(&nod.pose),
                painted(&rest),
                "{}: it nods off",
                mascot.name()
            );
            assert!(nod.holds <= ms(600), "{}: a nod is brief", mascot.name());
            // Then it breathes: two poses by turns, slowly, eyes shut in both.
            assert_ne!(
                painted(&out.pose),
                painted(&breath_in.pose),
                "{}",
                mascot.name()
            );
            for breath in [out, breath_in] {
                assert!(
                    breath.holds >= ms(1_500),
                    "{}: a breath is slow",
                    mascot.name()
                );
                assert_eq!(
                    holes(&breath.pose.rows()),
                    0,
                    "{}: an eye open in its sleep: {:?}",
                    mascot.name(),
                    breath.pose.rows()
                );
            }
            let mut at = from + nod.holds;
            for round in 0..4 {
                for breath in [out, breath_in] {
                    assert_eq!(
                        mascot_motion(mascot, seed, at),
                        breath,
                        "{} breath {round}",
                        mascot.name()
                    );
                    at += breath.holds;
                }
            }
            // …for as long as it is left alone.
            let much_later = mascot_motion(mascot, seed, from + Duration::from_secs(3 * 60 * 60));
            assert!(
                much_later.pose == out.pose || much_later.pose == breath_in.pose,
                "{}",
                mascot.name()
            );
        }
    }
}

#[test]
fn a_sleeping_mascot_keeps_to_the_art_block() {
    for mascot in Mascot::ALL {
        for (index, breath) in slumber(mascot, 0, asleep_from(Duration::ZERO))
            .iter()
            .enumerate()
        {
            let rows = breath.pose.rows();
            assert_fits_the_block(mascot, &format!("asleep {index}"), &rows);
            assert_eq!(breath.pose.glint, None);
            assert_eq!(breath.pose.prism, None);
        }
    }
}

#[test]
fn every_mascot_sleeps_in_its_own_way() {
    // The crest's frill sinks and rises with its breath, the bloom's head
    // swells, the sprout's leaf droops, the twin's ears half fold, the
    // skitterer sinks onto its legs — and a gem, which has no breath,
    // glows faintly and goes dark.
    let mut seen: Vec<[Painted; 2]> = Vec::new();
    for mascot in Mascot::ALL {
        let [_, out, breath_in] = slumber(mascot, 0, asleep_from(Duration::ZERO));
        let pair = [painted(&out.pose), painted(&breath_in.pose)];
        assert!(!seen.contains(&pair), "{}: a borrowed sleep", mascot.name());
        seen.push(pair);
        if mascot == Mascot::Gem {
            assert_eq!(
                out.pose.rows(),
                breath_in.pose.rows(),
                "a stone does not move"
            );
            assert_ne!(out.pose.glow, breath_in.pose.glow, "it glows");
        } else {
            assert_ne!(out.pose.rows(), breath_in.pose.rows(), "{}", mascot.name());
            assert_eq!((out.pose.glow, breath_in.pose.glow), (0, 0));
        }
    }
}

#[test]
fn falling_asleep_keeps_every_hold_exact() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            let from = asleep_from(Duration::ZERO);
            let mut visited = Vec::new();
            let mut at = from - MOTION_BAR * 2;
            while at < from + MOTION_BAR * 4 {
                let motion = mascot_motion(mascot, seed, at);
                assert!(motion.holds > Duration::ZERO);
                visited.push((at, motion.pose));
                at += motion.holds;
            }
            for pair in visited.windows(2) {
                let ((at, pose), (next_at, next)) = (pair[0], pair[1]);
                assert_ne!(
                    painted(&pose),
                    painted(&next),
                    "{} seed {seed}: woke at {next_at:?} to the same",
                    mascot.name()
                );
                assert_eq!(
                    mascot_motion(mascot, seed, next_at - ms(1)).pose,
                    pose,
                    "{} seed {seed}: the pose from {at:?} changed early",
                    mascot.name()
                );
            }
        }
    }
}

#[test]
fn a_sleeping_mascot_draws_a_frame_every_couple_of_seconds() {
    // What an idle terminal costs once the mascot has dropped off: under a
    // frame a second, where its waking schedule draws several.
    let from = asleep_from(Duration::ZERO) + MOTION_BAR;
    let minute = Duration::from_secs(60);
    for mascot in Mascot::ALL {
        let mut frames = 0;
        let mut at = from;
        while at < from + minute {
            at += mascot_motion(mascot, 0, at).holds;
            frames += 1;
        }
        assert!(
            frames <= 32,
            "{}: {frames} frames a minute asleep",
            mascot.name()
        );
        let awake = walk(mascot, 0, MOTION_BAR, minute).len();
        assert!(awake > frames * 2, "{}: {awake} awake", mascot.name());
    }
}

#[test]
fn touching_the_composer_keeps_it_awake_three_minutes_more() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            let stirred = MOTION_BAR * 10 + ms(700);
            let attention = MascotAttention {
                stirred: Some(stirred),
                ..MascotAttention::default()
            };
            let at = |at: Duration| mascot_motion_attended(mascot, seed, at, attention);
            // Where a mascot nobody touched would be asleep, it plays its
            // schedule…
            let unroused = asleep_from(Duration::ZERO) + ms(1_000);
            assert_eq!(at(unroused), kept_awake(mascot, seed, unroused));
            // …and drops off three minutes after the touch instead.
            let from = asleep_from(stirred);
            assert!(
                from >= stirred + MOTION_SLEEP_AFTER
                    && from < stirred + MOTION_SLEEP_AFTER + MOTION_BAR
            );
            assert_eq!(at(from - ms(1)).pose, MascotPose::rest(mascot));
            assert_eq!(at(from - ms(1)).holds, ms(1));
            let [nod, out, _] = slumber(mascot, seed, asleep_from(Duration::ZERO));
            assert_eq!(at(from).pose, nod.pose, "{}", mascot.name());
            assert_eq!(at(from + nod.holds).pose, out.pose, "{}", mascot.name());
        }
    }
}

#[test]
fn a_mascot_falls_asleep_once_its_patience_is_spent() {
    // How long it stays awake untouched is three minutes unless the session
    // says otherwise.
    for mascot in Mascot::ALL {
        let patient = |patience: Duration, at: Duration| {
            let attention = MascotAttention {
                patience: Some(patience),
                ..MascotAttention::default()
            };
            mascot_motion_attended(mascot, 0, at, attention)
        };
        // Eight seconds: asleep from the bar that opens then.
        let eight = Duration::from_secs(8);
        let from = MOTION_BAR * 2;
        assert_eq!(patient(eight, from - ms(1)).pose, MascotPose::rest(mascot));
        assert_eq!(patient(eight, from - ms(1)).holds, ms(1));
        let [nod, out, _] = slumber(mascot, 0, asleep_from(Duration::ZERO));
        assert_eq!(patient(eight, from), nod, "{}", mascot.name());
        assert_eq!(patient(eight, from + nod.holds), out, "{}", mascot.name());
        // No end to it: awake for good.
        let day = Duration::from_secs(24 * 60 * 60);
        assert_eq!(patient(Duration::MAX, day), kept_awake(mascot, 0, day));
    }
}

#[test]
fn how_long_it_stays_awake_can_be_set_for_a_run() {
    // `ALTER_ZERO_MASCOT_SLEEP_SECS`, read at the boundary: whole seconds,
    // `0` for a mascot that never sleeps, anything else left to the default.
    assert_eq!(mascot_patience(None), None);
    assert_eq!(mascot_patience(Some("8")), Some(Duration::from_secs(8)));
    assert_eq!(mascot_patience(Some(" 30 ")), Some(Duration::from_secs(30)));
    assert_eq!(mascot_patience(Some("0")), Some(Duration::MAX));
    for junk in ["", "soon", "-3", "1.5"] {
        assert_eq!(mascot_patience(Some(junk)), None, "{junk:?}");
    }
}

#[test]
fn typing_wakes_a_sleeping_mascot_with_a_start() {
    for mascot in Mascot::ALL {
        for seed in SEEDS {
            // Deep asleep — and then the user types.
            let noticed = asleep_from(Duration::ZERO) + MOTION_BAR * 5 + ms(1_300);
            let [_, out, breath_in] = slumber(mascot, seed, asleep_from(Duration::ZERO));
            let asleep = noticing(mascot, seed, noticed - ms(1), noticed);
            assert!(asleep.pose == out.pose || asleep.pose == breath_in.pose);
            assert_eq!(asleep.holds, ms(1), "its breath is cut short");
            // Its eyes fly open, and it is glad: the notice, from the top.
            let end = noticed + length(mascot, mascot.notice());
            let mut heard: Played = Vec::new();
            let mut at = noticed;
            while at < end {
                let motion = noticing(mascot, seed, at, noticed);
                heard.push((motion.pose, motion.holds));
                at += motion.holds;
            }
            assert_eq!(
                heard,
                played(mascot, mascot.notice(), false),
                "{}",
                mascot.name()
            );
            // Then its schedule again from the next bar, wide awake…
            let resume = resumes(mascot, noticed);
            for (at, pose) in walk(mascot, seed, resume, MOTION_BAR * 3) {
                assert_eq!(noticing(mascot, seed, at, noticed).pose, pose, "{at:?}");
            }
            // …until it has been left alone three minutes more.
            let again = asleep_from(resume);
            assert_eq!(again, resume + MOTION_SLEEP_AFTER, "a bar boundary already");
            assert_eq!(
                noticing(mascot, seed, again - ms(1), noticed).pose,
                MascotPose::rest(mascot)
            );
            assert_eq!(
                noticing(mascot, seed, again + ms(700), noticed).pose,
                out.pose,
                "{}",
                mascot.name()
            );
        }
    }
}

// ===== when the session lets it move =====

#[test]
fn a_fresh_session_has_its_banner_in_motion() {
    let app = App::new();
    assert!(app.banner_in_motion());
    assert_eq!(
        app.banner_motion().expect("in motion").pose,
        MascotPose::rest(Mascot::Crest),
        "before any frame the mascot rests"
    );
}

#[test]
fn the_banner_stops_at_the_first_cell() {
    let mut app = App::new();
    app.record_user_message("hello");
    assert!(!app.banner_in_motion());
    assert_eq!(app.banner_motion(), None);
}

#[test]
fn the_setting_stills_the_banner() {
    let mut app = App::new();
    app.settings_mut().mascot_animation = false;
    assert!(!app.banner_in_motion());
    assert_eq!(app.banner_motion(), None);
}

#[test]
fn an_agent_session_view_shows_no_motion() {
    // Its banner tops another conversation's transcript.
    let mut app = App::new();
    app.agent_view = Some("agent-1".to_string());
    assert!(!app.banner_in_motion());
}

#[test]
fn the_motion_counts_from_the_first_frame_not_from_launch() {
    // The frame clock has been running since the loop began; the mascot's
    // greeting is timed from the first frame it is actually on screen for.
    let mut app = App::new();
    app.set_pulse(ms(5_000));
    let opening = app.banner_motion().expect("in motion");
    assert_eq!(opening.pose, MascotPose::rest(Mascot::Crest));
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
    app.set_pulse(ms(5_000) + MOTION_GREETING_DELAY);
    assert_eq!(
        app.banner_motion().expect("in motion").pose,
        Mascot::Crest.stills(Gesture::Glint(Side::Left))[0].pose,
        "the greeting opens on its glint"
    );
}

#[test]
fn the_banner_wears_the_sessions_mascot_and_seed() {
    let mut app = App::new();
    app.set_mascot(Mascot::Skiter);
    app.seed_mascot_motion(11);
    app.set_pulse(Duration::ZERO);
    let at = MOTION_BAR * 3 + ms(1_500);
    app.set_pulse(at);
    assert_eq!(
        app.banner_motion(),
        Some(mascot_motion(Mascot::Skiter, 11, at))
    );
}

#[test]
fn clear_greets_again() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    app.set_pulse(MOTION_BAR * 4);
    app.record_user_message("hello");
    app.clear_conversation();
    // The next frame is the fresh banner's first.
    app.set_pulse(MOTION_BAR * 5 + ms(123));
    let opening = app.banner_motion().expect("in motion again");
    assert_eq!(opening.pose, MascotPose::rest(Mascot::Crest));
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
}

#[test]
fn the_mascot_notices_the_user_start_typing() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    let typed = MOTION_BAR * 2 + ms(1_000);
    app.set_pulse(typed - ms(16));
    type_str(&mut app, "h");
    app.set_pulse(typed);
    let motion = app.banner_motion().expect("in motion");
    assert_eq!(motion, noticing(Mascot::Crest, 0, typed, typed));
    assert_eq!(
        motion.pose,
        Mascot::Crest.stills(Gesture::Widen)[0].pose,
        "its eyes go wide"
    );
}

#[test]
fn it_notices_as_typing_begins_not_at_every_key() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    let typed = MOTION_BAR * 2 + ms(1_000);
    type_str(&mut app, "h");
    app.set_pulse(typed);
    type_str(&mut app, "ello");
    app.set_pulse(typed + ms(200));
    assert_eq!(
        app.banner_motion(),
        Some(noticing(Mascot::Crest, 0, typed + ms(200), typed))
    );
    // Typing on long after: its schedule, as ever.
    let later = MOTION_BAR * 9 + ms(300);
    type_str(&mut app, " there");
    app.set_pulse(later);
    assert_eq!(
        app.banner_motion(),
        Some(mascot_motion(Mascot::Crest, 0, later))
    );
}

#[test]
fn it_notices_again_when_typing_starts_over() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    type_str(&mut app, "x");
    app.set_pulse(MOTION_BAR * 2);
    // Deleted and typed again mid-notice: the notice plays on.
    app.on_key(key(KeyCode::Backspace));
    app.set_pulse(MOTION_BAR * 2 + ms(100));
    type_str(&mut app, "y");
    app.set_pulse(MOTION_BAR * 2 + ms(200));
    assert_eq!(
        app.banner_motion(),
        Some(noticing(
            Mascot::Crest,
            0,
            MOTION_BAR * 2 + ms(200),
            MOTION_BAR * 2
        ))
    );
    // Long after, the composer emptied and filled again: a fresh notice.
    app.on_key(key(KeyCode::Backspace));
    app.set_pulse(MOTION_BAR * 6);
    type_str(&mut app, "z");
    let again = MOTION_BAR * 6 + ms(500);
    app.set_pulse(again);
    assert_eq!(
        app.banner_motion(),
        Some(noticing(Mascot::Crest, 0, again, again))
    );
}

#[test]
fn clear_forgets_a_notice_and_greets_afresh() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    type_str(&mut app, "h");
    app.set_pulse(MOTION_BAR * 2);
    app.clear_conversation();
    app.set_pulse(MOTION_BAR * 2 + ms(50));
    let opening = app.banner_motion().expect("in motion");
    assert_eq!(opening.pose, MascotPose::rest(Mascot::Crest));
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
}

#[test]
fn choosing_a_mascot_greets_with_it() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    app.set_pulse(ms(30_000));
    app.open_mascot_picker();
    app.on_key(key(KeyCode::Down));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::SelectMascot(Mascot::Bloom)
    );
    app.set_pulse(ms(31_000));
    let opening = app.banner_motion().expect("in motion");
    assert_eq!(opening.pose, MascotPose::rest(Mascot::Bloom));
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
    app.set_pulse(ms(31_000) + MOTION_GREETING_DELAY);
    assert_eq!(
        app.banner_motion().expect("in motion").pose,
        Mascot::Bloom.stills(Gesture::Glint(Side::Left))[0].pose,
        "the new mascot says hello"
    );
}

#[test]
fn the_banner_falls_asleep_when_nobody_types() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    let later = MOTION_SLEEP_AFTER + MOTION_BAR * 2;
    app.set_pulse(later);
    let motion = app.banner_motion().expect("in motion");
    assert_eq!(motion, mascot_motion(Mascot::Crest, 0, later));
    assert_eq!(holes(&motion.pose.rows()), 0, "its eyes are shut");
}

#[test]
fn a_keystroke_wakes_the_sleeping_banner() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    // A draft begun early, then left: the mascot noticed then, and has
    // long since dropped off.
    type_str(&mut app, "draft");
    app.set_pulse(ms(1_000));
    let later = MOTION_SLEEP_AFTER + MOTION_BAR * 3;
    app.set_pulse(later);
    assert_eq!(
        holes(&app.banner_motion().expect("in motion").pose.rows()),
        0,
        "asleep over the draft"
    );
    // One more character — into a composer that already held text.
    type_str(&mut app, "!");
    app.set_pulse(later + ms(16));
    assert_eq!(
        app.banner_motion().expect("in motion").pose,
        Mascot::Crest.stills(Gesture::Widen)[0].pose,
        "it starts awake"
    );
}

#[test]
fn moving_the_caret_wakes_it_too() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    type_str(&mut app, "draft");
    app.set_pulse(ms(1_000));
    let later = MOTION_SLEEP_AFTER + MOTION_BAR * 3;
    app.set_pulse(later);
    app.on_key(key(KeyCode::Left));
    app.set_pulse(later + ms(16));
    assert_eq!(
        app.banner_motion().expect("in motion").pose,
        Mascot::Crest.stills(Gesture::Widen)[0].pose
    );
}

#[test]
fn typing_on_keeps_the_banner_awake() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    // Three keys a minute apart, the last two minutes in: it noticed the
    // first, and the others only kept it company.
    let minute = Duration::from_secs(60);
    for n in 0..3 {
        type_str(&mut app, "x");
        app.set_pulse(minute * n + ms(500));
    }
    // Past the bedtime of a mascot left alone since that first key — and
    // not a key since, so nothing has woken it: it never dropped off.
    let at = minute * 3 + MOTION_BAR * 5;
    assert!(
        at > asleep_from(MOTION_BAR),
        "long past an untouched mascot's bedtime"
    );
    app.set_pulse(at);
    assert_eq!(app.banner_motion(), Some(kept_awake(Mascot::Crest, 0, at)));
    // Three minutes after the last key, it does.
    let bedtime = asleep_from(minute * 2 + ms(500));
    app.set_pulse(bedtime + MOTION_BAR);
    assert_eq!(
        holes(&app.banner_motion().expect("in motion").pose.rows()),
        0,
        "asleep at last"
    );
}

#[test]
fn the_sessions_patience_is_the_banners_and_the_previews() {
    let mut app = App::new();
    app.set_mascot_patience(Some(Duration::from_secs(8)));
    app.set_pulse(Duration::ZERO);
    app.set_pulse(MOTION_BAR * 3);
    assert_eq!(
        holes(&app.banner_motion().expect("in motion").pose.rows()),
        0,
        "asleep after eight seconds"
    );
    // The picker's preview keeps the same hours, on its own clock.
    app.open_mascot_picker();
    app.set_pulse(MOTION_BAR * 4);
    app.set_pulse(MOTION_BAR * 7);
    assert_eq!(
        holes(&app.mascot_preview_motion().expect("previewing").pose.rows()),
        0
    );
}

#[test]
fn a_key_that_leaves_the_composer_alone_does_not_wake_it() {
    let mut app = App::new();
    app.set_pulse(Duration::ZERO);
    let later = MOTION_SLEEP_AFTER + MOTION_BAR * 3;
    app.set_pulse(later);
    // Up in an empty composer with no history to recall: nothing changes.
    app.on_key(key(KeyCode::Up));
    app.set_pulse(later + ms(16));
    assert_eq!(
        app.banner_motion(),
        Some(mascot_motion(Mascot::Crest, 0, later + ms(16)))
    );
}

// ===== the /mascot picker's preview =====

#[test]
fn the_preview_greets_as_a_mascot_is_highlighted() {
    let mut app = App::new();
    app.set_pulse(ms(40_000));
    assert_eq!(app.mascot_preview_motion(), None, "no picker, no preview");
    app.open_mascot_picker();
    // The first frame after the open is the preview's own start.
    app.set_pulse(ms(41_000));
    let opening = app.mascot_preview_motion().expect("previewing");
    assert_eq!(opening.pose, MascotPose::rest(Mascot::Crest));
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
    app.set_pulse(ms(41_000) + MOTION_GREETING_DELAY);
    assert_eq!(
        app.mascot_preview_motion().expect("previewing").pose,
        Mascot::Crest.stills(Gesture::Glint(Side::Left))[0].pose
    );
}

#[test]
fn moving_the_highlight_starts_the_next_mascots_greeting() {
    let mut app = App::new();
    app.open_mascot_picker();
    app.set_pulse(ms(1_000));
    app.set_pulse(ms(1_000) + MOTION_GREETING_DELAY + ms(100));
    assert_ne!(
        app.mascot_preview_motion().expect("previewing").pose,
        MascotPose::rest(Mascot::Crest),
        "crest is mid-greeting"
    );
    app.on_key(key(KeyCode::Down));
    app.set_pulse(ms(3_000));
    let opening = app.mascot_preview_motion().expect("previewing");
    assert_eq!(
        opening.pose,
        MascotPose::rest(Mascot::Bloom),
        "bloom starts from rest"
    );
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
    // A key that leaves the highlight where it was restarts nothing.
    app.set_pulse(ms(3_000) + MOTION_GREETING_DELAY);
    app.on_key(key(KeyCode::Left));
    app.set_pulse(ms(3_000) + MOTION_GREETING_DELAY + ms(1));
    assert_ne!(
        app.mascot_preview_motion().expect("previewing").pose,
        MascotPose::rest(Mascot::Bloom)
    );
}

#[test]
fn a_search_that_changes_the_highlight_restarts_the_preview() {
    let mut app = App::new();
    app.open_mascot_picker();
    app.set_pulse(ms(1_000));
    app.set_pulse(ms(1_000) + MOTION_GREETING_DELAY + ms(100));
    type_str(&mut app, "gem");
    app.set_pulse(ms(9_000));
    let opening = app.mascot_preview_motion().expect("previewing");
    assert_eq!(opening.pose, MascotPose::rest(Mascot::Gem));
    assert_eq!(opening.holds, MOTION_GREETING_DELAY);
    // Nothing matches: nothing to preview.
    type_str(&mut app, "zzz");
    assert_eq!(app.mascot_preview_motion(), None);
}

#[test]
fn the_setting_stills_the_preview_too() {
    let mut app = App::new();
    app.settings_mut().mascot_animation = false;
    app.open_mascot_picker();
    app.set_pulse(ms(1_000));
    assert_eq!(app.mascot_preview_motion(), None);
}

#[test]
fn the_preview_moves_even_with_a_conversation_under_it() {
    // The banner above has settled, but the picker is still a showcase.
    let mut app = App::new();
    app.record_user_message("hello");
    app.open_mascot_picker();
    app.set_pulse(ms(1_000));
    assert!(app.mascot_preview_motion().is_some());
    assert!(!app.banner_in_motion());
}
