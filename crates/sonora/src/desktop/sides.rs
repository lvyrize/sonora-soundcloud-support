//! Lyrics that trade sides: each line comes in on the side the last one left free, and the line
//! before it stays on the other side, dimmed, until the next one takes its place, like two people
//! talking across the desktop. A line rises into place letter by letter, lights up word by word as
//! it is sung, and rises away when it is done. Letters only ever move up and down and fade, so a
//! line keeps the spacing it was set with.
//!
//! Where everything is follows from the playback position, so seeking just works; the only state
//! kept is a picture of what was on show when the song changed or playback jumped, which then
//! leaves the way a line does.

use std::rc::Rc;

use super::font::{Fonts, Weight};
use super::song::Song;

/// The layer's height in its own units; its width follows the screen's shape.
pub const H: f32 = 900.;

const MAIN: f32 = 24.;
const BACK: f32 = 15.;
const TITLE: f32 = 22.;
const ARTIST: f32 = 14.;
/// Row height, in type sizes.
const LEAD: f32 = 1.34;
/// A silence this long empties both sides and counts down to the next line.
const GAP: f32 = 6.;
const IN: f32 = 0.6;
const OUT: f32 = 0.5;
const FALL: f32 = 0.9;
const UNLIT: f32 = 0.42;
const PI: f32 = std::f32::consts::PI;
const DIMMED: f32 = 0.42;

fn clamp01(x: f32) -> f32 {
    x.clamp(0., 1.)
}
fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
fn ease_out(x: f32) -> f32 {
    1. - (1. - clamp01(x)).powi(3)
}
fn ease_io(x: f32) -> f32 {
    let x = clamp01(x);
    if x < 0.5 { 4. * x * x * x } else { 1. - (-2. * x + 2.).powi(3) / 2. }
}
fn ease_in(x: f32) -> f32 {
    clamp01(x).powi(2)
}
/// Eases out a little past the end and back, for things that land.
fn ease_back(x: f32) -> f32 {
    let x = clamp01(x) - 1.;
    1. + 2.4 * x * x * x + 1.4 * x * x
}

/// What a frame draws.
pub enum Mark {
    Glyph { ch: char, weight: Weight, x: f32, y: f32, angle: f32, size: f32, alpha: f32 },
    Dot { x: f32, y: f32, r: f32, alpha: f32 },
    Ring { x: f32, y: f32, r: f32, width: f32, alpha: f32 },
    /// A thin line through these points.
    Trail { points: Vec<(f32, f32)>, width: f32, alpha: f32 },
}

/// How soon the layer wants its next frame. Screens can refresh at 240 Hz and every frame of a
/// layer as big as the screen is the compositor's work too, so frames are spent only on motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    /// Something is moving: smooth frames.
    Motion,
    /// Only a line lighting up as it is sung, which a few frames a second carry.
    Live,
    /// Nothing changes for this many seconds.
    Wait(f32),
    /// Nothing will change until playback does.
    Still,
}

/// Gives where every character of `text` starts and, last, how wide it all is, in ems, with the
/// face's kerning applied.
pub type Measure<'a> = dyn FnMut(&str, Weight) -> Vec<f32> + 'a;

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}

impl Side {
    /// Which way is out, toward the screen's edge.
    fn out(self) -> f32 {
        match self {
            Side::Left => -1.,
            Side::Right => 1.,
        }
    }
}

/// How a line comes in.
#[derive(Clone, Copy, PartialEq)]
enum Enter {
    /// Letters rise into place one after another.
    Rise,
    /// Letters type in behind a caret.
    Type,
    /// Letters drop in from above and land.
    Drop,
    /// The whole line swings in from its edge like a door settling.
    Swing,
    /// Back after a long wait: the whole line bursts out of where the countdown ended, leaving
    /// an afterimage behind.
    Burst,
}

/// How a line goes.
#[derive(Clone, Copy, PartialEq)]
enum Exit {
    /// Letters rise away and fade.
    Rise,
    /// Letters fall one after another, turning as they go.
    Fall,
    /// The whole line slides off to its edge.
    Slide,
}

/// A line's part in the song, picked from what the song does: lines that come back are the
/// chorus, a few words held long echo, and the verses between take turns.
#[derive(Clone, Copy)]
struct Look {
    enter: Enter,
    exit: Exit,
    /// Words hop as they are sung.
    pulse: bool,
    /// The line sends faint copies of itself up while it is held.
    echo: bool,
}

const VERSE: Look = Look { enter: Enter::Rise, exit: Exit::Rise, pulse: false, echo: false };
const VERSE_TWO: Look = Look { enter: Enter::Type, exit: Exit::Fall, pulse: false, echo: false };
const CHORUS: Look = Look { enter: Enter::Swing, exit: Exit::Slide, pulse: true, echo: false };
const HELD: Look = Look { enter: Enter::Drop, exit: Exit::Fall, pulse: false, echo: true };
const CARD: Look = Look { enter: Enter::Type, exit: Exit::Rise, pulse: false, echo: false };

struct Letter {
    ch: char,
    weight: Weight,
    size: f32,
    x: f32,
    y: f32,
    /// When it lights up, and the word it is in, for the lift.
    lit_at: f32,
    word: (f32, f32),
    /// How bright it is once lit.
    tone: f32,
    lifts: bool,
}

/// A line set in place, with when it shows.
struct Placed {
    side: Side,
    look: Look,
    /// What the whole line turns about: its outer edge, half way down.
    pivot: (f32, f32),
    start: f32,
    letters: Vec<Letter>,
    enter: f32,
    dim: f32,
    leave: f32,
}

struct Countdown {
    x: f32,
    y: f32,
    from: f32,
    to: f32,
}

/// The hand-off between sides: a short streak that rises from the end of the line just sung,
/// crests and drops onto where the next line comes in, the hook from the first sketch.
struct Trail {
    from: (f32, f32),
    to: (f32, f32),
    /// When it lands, which is when the next line starts to come in.
    lands: f32,
}

impl Trail {
    const FLIGHT: f32 = 0.5;

    fn at(&self, u: f32) -> (f32, f32) {
        let (a, d) = (self.from, self.to);
        let crest = a.1.min(d.1) - H * 0.13;
        let b = (lerp(a.0, d.0, 0.22), crest);
        let c = (lerp(a.0, d.0, 0.7), crest);
        let v = 1. - u;
        let (k0, k1, k2, k3) = (v * v * v, 3. * v * v * u, 3. * v * u * u, u * u * u);
        (k0 * a.0 + k1 * b.0 + k2 * c.0 + k3 * d.0, k0 * a.1 + k1 * b.1 + k2 * c.1 + k3 * d.1)
    }
}

struct Laid {
    song: Rc<Song>,
    lines: Vec<Placed>,
    gaps: Vec<Countdown>,
    trails: Vec<Trail>,
}

/// What is on show and since when: `since` is the playback time it came in at, `age` how long
/// ago that was, so what was already due then comes in by the clock rather than all at once.
#[derive(Clone)]
struct View {
    laid: Rc<Laid>,
    since: f32,
    age: f32,
}

pub struct Sides {
    w: f32,
    view: Option<View>,
    /// What was on show before a jump, frozen at the time it was left, and how long it has been going.
    gone: Vec<(View, f32, f32)>,
    last_t: Option<f32>,
}

impl Sides {
    pub fn new(aspect: f32) -> Self {
        Self {
            w: H * aspect.clamp(1., 3.),
            view: None,
            gone: Vec::new(),
            last_t: None,
        }
    }

    /// Where line `i` sits: its outer edge and its middle height. Verses wander on from where
    /// the last line on that side was; a chorus line has a place of its own, picked by its words,
    /// so it comes back to the same spot each time. Lines keep clear of the top and bottom bars.
    fn spot(&self, song: &Song, i: usize, side: Side, chorus: bool, last_y: &mut [Option<f32>; 2]) -> (f32, f32) {
        let (top, bottom) = (H * 0.27, H * 0.76);
        let slot = match side {
            Side::Left => 0,
            Side::Right => 1,
        };
        let (y, inset) = match chorus {
            true => {
                let words: String = song.lines[i].words.iter().map(|word| word.text.to_lowercase()).collect();
                (lerp(top, bottom, noise(&words, 1)), noise(&words, 2))
            }
            false => {
                let seed = format!("{}#{i}", song.key);
                let from = last_y[slot].unwrap_or(H * (0.5 + 0.08 * slot as f32));
                let step = H * lerp(0.1, 0.24, noise(&seed, 1));
                let mut y = match noise(&seed, 2) < 0.5 {
                    true => from - step,
                    false => from + step,
                };
                // bounce off the edges of the band
                if y < top {
                    y = (2. * top - y).min(bottom);
                }
                if y > bottom {
                    y = (2. * bottom - y).max(top);
                }
                (y, noise(&seed, 3))
            }
        };
        last_y[slot] = Some(y);
        let margin = self.w * lerp(0.06, 0.15, inset);
        match side {
            Side::Left => (margin, y),
            Side::Right => (self.w - margin, y),
        }
    }

    fn anchor(&self, side: Side) -> (f32, f32) {
        let margin = (self.w * 0.075).max(60.);
        match side {
            Side::Left => (margin, H * 0.55),
            Side::Right => (self.w - margin, H * 0.64),
        }
    }

    /// One frame: what to draw, and whether something will move before the next line is due.
    pub fn step(
        &mut self,
        fonts: &mut Fonts,
        measure: &mut Measure<'_>,
        song: &Rc<Song>,
        t: f32,
        dt: f32,
        playing: bool,
    ) -> (Vec<Mark>, Pace) {
        let new_song = self.view.as_ref().is_none_or(|view| view.laid.song.key != song.key);
        let relaid = self.view.as_ref().is_some_and(|view| !Rc::ptr_eq(&view.laid.song, song));
        let jumped = self.last_t.is_some_and(|last| (t - last).abs() > 2.5);
        if new_song || jumped {
            let mut age = 0.;
            if let (Some(view), Some(last)) = (self.view.take(), self.last_t) {
                self.gone.push((view, last, 0.));
                // let what was on show rise out of the way before the new lines rise in
                age = -0.3;
            }
            self.view = Some(View {
                laid: Rc::new(self.lay(fonts, measure, song)),
                since: t,
                age,
            });
        } else if relaid {
            // the lyrics came in late or changed; set them again without starting over
            let laid = Rc::new(self.lay(fonts, measure, song));
            if let Some(view) = &mut self.view {
                view.laid = laid;
            }
        }
        self.last_t = Some(t);

        let mut marks = Vec::new();
        let (mut moving, mut live) = (false, false);
        for (view, frozen, out) in &mut self.gone {
            *out += dt;
            moving |= draw(view, *frozen, Some(*out), &mut marks).0;
        }
        self.gone.retain(|(_, _, out)| *out < FALL + 0.6);
        if let Some(view) = &mut self.view {
            view.age += dt;
            let (motion, singing) = draw(view, t, None, &mut marks);
            moving |= motion && (playing || view.age < IN + 0.6);
            live = singing && playing;
        }
        moving |= !self.gone.is_empty();
        let pace = match (moving, live, playing) {
            (true, _, _) => Pace::Motion,
            (_, true, _) => Pace::Live,
            (_, _, true) => self
                .view
                .as_ref()
                .and_then(|view| view.laid.next(t))
                .map_or(Pace::Still, |next| Pace::Wait(next - t)),
            _ => Pace::Still,
        };
        (marks, pace)
    }

    fn lay(&self, fonts: &mut Fonts, measure: &mut Measure<'_>, song: &Rc<Song>) -> Laid {
        let lines = &song.lines;
        let n = lines.len();
        let big = |k: usize| k + 1 < n && lines[k + 1].start - lines[k].end > GAP;
        let mut placed = Vec::with_capacity(n + 1);
        let mut gaps = Vec::new();
        let mut trails = Vec::new();
        // where the last line's words ended, and which side it was on
        let mut ended: Option<(Side, (f32, f32))> = None;

        // the song's name, until the singing starts; on the right, since the first line comes in
        // on the left and lyrics that arrive late can send the name off as that line comes in
        let first = lines.first().map(|line| line.start);
        if first.is_none_or(|first| first > 2.5) {
            let (x, y) = self.anchor(Side::Right);
            let mut letters = Vec::new();
            let title = set(fonts, measure, &[(song.title.as_str(), (0., 0.))], TITLE, Weight::SemiBold, self.w * 0.38);
            let artist = set(fonts, measure, &[(song.artist.as_str(), (0., 0.))], ARTIST, Weight::Regular, self.w * 0.38);
            let height = title.rows as f32 * TITLE * LEAD + artist.rows as f32 * ARTIST * LEAD;
            let top = y - height / 2.;
            letters.extend(title.place(Side::Right, x, top, 1., false));
            letters.extend(artist.place(Side::Right, x, top + title.rows as f32 * TITLE * LEAD + 2., 0.62, false));
            placed.push(Placed {
                side: Side::Right,
                look: CARD,
                pivot: (x, y),
                start: f32::NEG_INFINITY,
                letters,
                enter: f32::NEG_INFINITY,
                dim: f32::INFINITY,
                leave: first.map_or(f32::INFINITY, |first| first - 1.1),
            });
        }

        let looks = choreograph(song);
        let mut side = Side::Left;
        // where the last line on each side sat, so the next one there wanders on from it
        let mut last_y = [None::<f32>; 2];
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                side = match big(i - 1) {
                    true => Side::Left,
                    false => match side {
                        Side::Left => Side::Right,
                        Side::Right => Side::Left,
                    },
                };
            }
            let (x, y) = self.spot(song, i, side, looks[i].pulse, &mut last_y);
            let width = self.w * 0.34;
            let words: Vec<(&str, (f32, f32))> = line.words.iter().map(|w| (w.text.as_str(), (w.start, w.end))).collect();
            let main = set(fonts, measure, &words, MAIN, Weight::SemiBold, width);
            let backing: Vec<(&str, (f32, f32))> = line.background.iter().map(|w| (w.text.as_str(), (w.start, w.end))).collect();
            let back = (!backing.is_empty()).then(|| set(fonts, measure, &backing, BACK, Weight::Regular, width));
            let main_h = main.rows as f32 * MAIN * LEAD;
            let back_h = back.as_ref().map_or(0., |back| back.rows as f32 * BACK * LEAD + 4.);
            let top = y - (main_h + back_h) / 2.;
            let mut letters = main.place(side, x, top, 1., true);
            if let Some(back) = back {
                letters.extend(back.place(side, x, top + main_h + 4., 0.78, false));
            }

            let mut leave = match i + 2 < n {
                // gone from its side before the line after next comes in there
                true => lines[i + 2].start - 0.4 - exit_length(looks[i].exit),
                false => lines[n - 1].end + 2.5,
            };
            if big(i) {
                leave = leave.min(line.end + 1.2);
            } else if big(i + 1) {
                leave = leave.min(lines[i + 1].end + 1.2);
            }
            let dim = match i + 1 < n {
                true => lines[i + 1].start - 0.15,
                false => line.end + 0.6,
            };
            let mut look = looks[i];
            if i > 0 && big(i - 1) {
                look.enter = Enter::Burst;
            }
            let sung: Vec<&Letter> = letters.iter().filter(|letter| letter.lifts).collect();
            if let (Some(first), Some(last)) = (sung.first(), sung.last()) {
                let begins = (first.x - first.size * 0.55, first.y);
                if let Some((was, end)) = ended
                    && was != side
                    && look.enter != Enter::Burst
                {
                    trails.push(Trail {
                        from: end,
                        to: begins,
                        lands: line.start - 0.35,
                    });
                }
                ended = Some((side, (last.x + last.size * 0.5, last.y)));
            }
            placed.push(Placed {
                side,
                look,
                pivot: (x, y),
                start: line.start,
                letters,
                enter: line.start - 0.35,
                dim,
                leave: leave.max(line.start + 0.4),
            });
            if i > 0 && big(i - 1) {
                // the countdown waits where this line will come back in
                gaps.push(Countdown {
                    x,
                    y,
                    from: lines[i - 1].end + 1.6,
                    to: line.start - 0.4,
                });
            }
        }
        Laid {
            song: song.clone(),
            lines: placed,
            gaps,
            trails,
        }
    }
}

impl Laid {
    /// When something next starts to change after `t`.
    fn next(&self, t: f32) -> Option<f32> {
        let lines = self.lines.iter().flat_map(|line| [line.enter, line.dim, line.leave]);
        let gaps = self.gaps.iter().flat_map(|gap| [gap.from, gap.to - 0.35]);
        let trails = self.trails.iter().map(|trail| trail.lands - Trail::FLIGHT);
        lines.chain(gaps).chain(trails).filter(|at| *at > t && at.is_finite()).min_by(f32::total_cmp)
    }
}

/// Words set in rows no wider than asked, kerned as the face says.
struct Set {
    rows: usize,
    /// Each letter with its row, its left edge in the row, and its word's times.
    letters: Vec<(char, usize, f32, (f32, f32), f32)>,
    widths: Vec<f32>,
    size: f32,
    weight: Weight,
}

fn set(fonts: &mut Fonts, measure: &mut Measure<'_>, words: &[(&str, (f32, f32))], size: f32, weight: Weight, max: f32) -> Set {
    let text = words.iter().map(|(word, _)| *word).collect::<Vec<_>>().join(" ");
    let xs = measure(&text, weight);
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| xs.get(i).or(xs.last()).copied().unwrap_or(0.) * size;
    let mut out = Set {
        rows: 1,
        letters: Vec::new(),
        widths: Vec::new(),
        size,
        weight,
    };
    let (mut row, mut row_start, mut row_end) = (0, 0., 0.);
    let mut i = 0;
    for (w, (word, time)) in words.iter().enumerate() {
        let count = word.chars().count();
        let (from, to) = (at(i), at(i + count));
        if w > 0 && to - row_start > max {
            out.widths.push(row_end - row_start);
            row += 1;
            row_start = from;
        }
        for (k, ch) in chars[i..i + count].iter().enumerate() {
            let left = at(i + k) - row_start;
            let lit = lerp(time.0, time.1, k as f32 / count.max(1) as f32);
            out.letters.push((*ch, row, left + fonts.advance(*ch, weight) * size / 2., *time, lit));
        }
        row_end = to;
        i += count + 1;
    }
    out.widths.push(row_end - row_start);
    out.rows = row + 1;
    out
}

impl Set {
    fn place(&self, side: Side, x: f32, top: f32, tone: f32, lifts: bool) -> Vec<Letter> {
        let lead = self.size * LEAD;
        self.letters
            .iter()
            .map(|(ch, row, centre, word, lit_at)| {
                let left = match side {
                    Side::Left => x,
                    Side::Right => x - self.widths[*row],
                };
                Letter {
                    ch: *ch,
                    weight: self.weight,
                    size: self.size,
                    x: left + centre,
                    y: top + (*row as f32 + 0.5) * lead,
                    lit_at: *lit_at,
                    word: *word,
                    tone,
                    lifts,
                }
            })
            .collect()
    }
}

/// How long a line takes to leave, its last letter included.
fn exit_length(exit: Exit) -> f32 {
    match exit {
        Exit::Rise => OUT + 0.22,
        Exit::Fall => FALL + 0.45,
        Exit::Slide => OUT,
    }
}

/// Picks every line's look; see [`Look`].
fn choreograph(song: &Song) -> Vec<Look> {
    let keys: Vec<String> = song
        .lines
        .iter()
        .map(|line| {
            line.words
                .iter()
                .flat_map(|word| word.text.chars())
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        })
        .collect();
    let mut seen = std::collections::HashMap::<&str, usize>::new();
    for key in &keys {
        *seen.entry(key.as_str()).or_default() += 1;
    }
    let mut block = 0usize;
    let mut in_verse = false;
    song.lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let chorus = keys[i].len() > 3 && seen[keys[i].as_str()] >= 2;
            let held = line.words.len() <= 3 && line.end - line.start >= 3.;
            if chorus || held {
                in_verse = false;
                return if chorus { CHORUS } else { HELD };
            }
            let gap = i > 0 && line.start - song.lines[i - 1].end > 3.5;
            if in_verse && gap || !in_verse && i > 0 {
                block += 1;
            }
            in_verse = true;
            match block % 2 {
                0 => VERSE,
                _ => VERSE_TWO,
            }
        })
        .collect()
}

/// A number in 0..1 that stays the same for the same text and salt.
fn noise(text: &str, salt: u64) -> f32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for byte in text.bytes() {
        hash = (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
    }
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    (hash >> 40) as f32 / (1u64 << 24) as f32
}

/// A small fixed turn for letter `j`, so falling letters don't all turn alike.
fn spin(j: usize) -> f32 {
    ((j * 7919 + 3) % 13) as f32 / 12. - 0.5
}

/// Draws a view at `t`; `out` makes everything leave, that long ago. Says whether anything moves,
/// and whether a line is being sung.
fn draw(view: &View, t: f32, out: Option<f32>, marks: &mut Vec<Mark>) -> (bool, bool) {
    let (mut moving, mut live) = (false, false);
    // how far into its entrance something due at `enter` is, `delay` late
    let came = |enter: f32, delay: f32, length: f32| match enter <= view.since {
        true => (view.age - delay) / length,
        false => (t - enter - delay) / length,
    };
    for line in &view.laid.lines {
        if t < line.enter - 0.01 && line.enter > view.since {
            continue;
        }
        let gone = |delay: f32, length: f32| {
            let by_time = (t - line.leave - delay) / length;
            match out {
                Some(out) => by_time.max((out - delay) / length),
                None => by_time,
            }
        };
        if gone(0.45, FALL) >= 1. {
            continue;
        }
        let look = line.look;
        let edge = line.side.out();
        let whole_in = came(line.enter, 0., IN + 0.25);
        let whole_out = gone(0., OUT);
        let dim = lerp(1., DIMMED, ease_out((t - line.dim) / 0.5));
        let current = t >= line.enter && t < line.dim;
        live |= current;
        moving |= current && (look.pulse || look.echo);
        moving |= whole_in < 1. || (t > line.dim && t < line.dim + 0.5);

        // the line as a whole: sliding along, or turning about its edge
        let slide = match look.enter {
            Enter::Rise | Enter::Type => 26. * (1. - ease_out(whole_in)),
            _ => 0.,
        } + match look.exit {
            Exit::Slide => 80. * ease_in(whole_out),
            _ => 0.,
        };
        let burst = match look.enter {
            Enter::Burst => lerp(0.55, 1., ease_back(whole_in)),
            _ => 1.,
        };
        let swing = match look.enter {
            Enter::Swing => edge * 0.5 * (1. - ease_back(whole_in)),
            _ => 0.,
        };
        let (swing_sin, swing_cos) = swing.sin_cos();

        let count = line.letters.len().max(1) as f32;
        let typing = (0.9 / count).min(0.045);
        let mut caret = None;
        for (j, letter) in line.letters.iter().enumerate() {
            let stagger = j as f32 / count;
            let (p_in, shown, mut dy, mut angle) = match look.enter {
                Enter::Rise => {
                    let p = came(line.enter, stagger * 0.28, IN);
                    let e = ease_out(p);
                    (p, e, 13. * (1. - e), edge * -0.16 * (1. - e))
                }
                Enter::Type => {
                    let p = came(line.enter, j as f32 * typing, 0.1);
                    if p < 0. && caret.is_none() {
                        caret = Some((letter.x - letter.size * 0.32, letter.y, letter.size));
                    }
                    (p, clamp01(p), 0., 0.)
                }
                Enter::Drop => {
                    let p = came(line.enter, stagger * 0.35, 0.7);
                    (p, clamp01(p * 2.5), -22. * (1. - ease_back(p)), 0.)
                }
                Enter::Swing => (whole_in, ease_out(whole_in * 1.4), 0., 0.),
                Enter::Burst => (whole_in, ease_out(whole_in * 2.), 0., 0.),
            };
            let (p_out, hidden) = match look.exit {
                Exit::Rise => {
                    let p = gone(stagger * 0.22, OUT);
                    let e = ease_in(p);
                    dy -= 16. * e;
                    angle -= edge * 0.08 * e;
                    (p, e)
                }
                Exit::Fall => {
                    let p = clamp01(gone(stagger * 0.45, FALL));
                    dy += 110. * p * p;
                    angle += spin(j) * 1.1 * p;
                    (p, p * p)
                }
                Exit::Slide => (whole_out, ease_in(whole_out)),
            };
            moving |= p_in < 1. || (p_out > 0. && p_out < 1.);
            let alpha = shown * (1. - hidden);
            if alpha <= 0.004 {
                continue;
            }
            let lit = clamp01((t - letter.lit_at) / 0.12);
            let (start, end) = letter.word;
            let singing = clamp01((t - start) / 0.12) * (1. - clamp01((t - end) / 0.3));
            let (x, mut size) = (letter.x, letter.size);
            if look.pulse && letter.lifts {
                // each word gives a little hop as it comes, then settles a touch higher
                let hop = clamp01((t - start) / 0.32);
                dy -= (5. * (hop * PI).sin() + 1.5) * singing.min(1.) * (hop > 0.) as u8 as f32;
            } else if letter.lifts {
                dy -= 2.2 * singing;
            }
            let (mut x, mut y) = (x + edge * slide, letter.y + dy);
            if burst != 1. {
                // grows out of the countdown's spot, which is the line's outer edge
                x = line.pivot.0 + (x - line.pivot.0) * burst;
                y = line.pivot.1 + (y - line.pivot.1) * burst;
                size *= burst;
            }
            if swing != 0. {
                let (rx, ry) = (x - line.pivot.0, y - line.pivot.1);
                x = line.pivot.0 + rx * swing_cos - ry * swing_sin;
                y = line.pivot.1 + rx * swing_sin + ry * swing_cos;
                angle += swing;
            }
            let alpha = alpha * dim * letter.tone * lerp(UNLIT, 1., lit);
            if look.echo && current && letter.lifts && lit > 0. {
                for k in 0..2 {
                    let phase = ((t - line.start) / 1.5 + k as f32 * 0.5).rem_euclid(1.);
                    marks.push(Mark::Glyph {
                        ch: letter.ch,
                        weight: letter.weight,
                        x,
                        y: y - 14. * phase,
                        angle,
                        size,
                        alpha: alpha * 0.3 * (1. - phase) * lit,
                    });
                }
            }
            marks.push(Mark::Glyph {
                ch: letter.ch,
                weight: letter.weight,
                x,
                y,
                angle,
                size,
                alpha,
            });
        }
        if let Some((x, y, size)) = caret {
            marks.push(Mark::Glyph {
                ch: '|',
                weight: Weight::Regular,
                x: x + edge * slide,
                y,
                angle: 0.,
                size,
                alpha: 0.8 * dim * (1. - clamp01(whole_out)),
            });
        }
    }
    for trail in &view.laid.trails {
        // the head flies the curve; the tail chases it and catches up as it lands
        let p = (t - (trail.lands - Trail::FLIGHT)) / Trail::FLIGHT;
        if !(0. ..1.25).contains(&p) || out.is_some() {
            continue;
        }
        moving = true;
        let head = ease_io(p.min(1.));
        let tail = ease_io(((p - 0.25) / 1.0).clamp(0., 1.));
        if head - tail < 0.01 {
            continue;
        }
        let points: Vec<(f32, f32)> = (0..=24).map(|k| trail.at(lerp(tail, head, k as f32 / 24.))).collect();
        marks.push(Mark::Trail {
            points,
            width: 1.3,
            alpha: 0.6 * (1. - clamp01((p - 0.85) / 0.4)),
        });
    }
    for gap in &view.laid.gaps {
        let leaving = match out {
            Some(out) => 1. - clamp01(out / OUT),
            None => 1.,
        };
        // the dots gather into one just before the line, which pops into a ring
        let gather = ease_in((t - (gap.to - 0.35)) / 0.35);
        let shown = clamp01((t - gap.from) / 0.4) * (1. - clamp01((t - gap.to) / 0.05)) * leaving;
        let centre = gap.x + 19.;
        if shown > 0. {
            moving |= shown < 1. || gather > 0.;
            let p = clamp01((t - gap.from) / (gap.to - gap.from).max(0.1));
            for k in 0..3 {
                let lit = clamp01(p * 3. - k as f32);
                let x = gap.x + 4. + k as f32 * 15.;
                marks.push(Mark::Dot {
                    x: lerp(x, centre, gather),
                    y: gap.y,
                    r: 3.2 + 0.8 * lit + 1.4 * gather,
                    alpha: shown * lerp(0.25, 0.9, lit.max(gather)),
                });
            }
        }
        let ring = (t - gap.to) / 1.1;
        if ring > 0. && ring < 1. && out.is_none() {
            moving = true;
            let e = ease_out(ring);
            marks.push(Mark::Ring {
                x: centre,
                y: gap.y,
                r: 4. + 150. * e,
                width: lerp(2.2, 0.6, e),
                alpha: 0.55 * (1. - ring) * (1. - ring),
            });
        }
    }
    (moving, live)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::song::{Line, Word};

    fn line(start: f32, text: &str) -> Line {
        let words: Vec<&str> = text.split(' ').collect();
        let per = 2.8 / words.len() as f32;
        let word = |i: usize, w: &str| Word {
            text: w.into(),
            start: start + i as f32 * per,
            end: start + (i + 1) as f32 * per - 0.02,
        };
        Line {
            start,
            end: start + 2.8,
            words: words.iter().enumerate().map(|(i, w)| word(i, w)).collect(),
            background: vec![word(2, "(ooh)")],
        }
    }

    fn song(key: &str) -> Rc<Song> {
        let mut t = 4.;
        let mut lines = Vec::new();
        let texts = [
            "I left the porch light burning for you tonight and every night after that",
            "the road is quiet now",
            "stay",
            "come home come home",
            "come home come home",
            "the radio hums an old song",
            "you used to sing along",
            "come home come home",
            "come home come home",
            "and the porch light burns",
            "on",
        ];
        for (i, text) in texts.iter().enumerate() {
            let mut next = line(t, text);
            if text.len() < 5 {
                next.end = t + 3.5;
            }
            lines.push(next);
            t += if i == 5 { 12. } else if text.len() < 5 { 4. } else { 3.2 };
        }
        Rc::new(Song { key: key.into(), title: "Porchlight".into(), artist: "Hollow Coast".into(), lines })
    }

    fn check(marks: &[Mark], w: f32) {
        for mark in marks {
            if let Mark::Glyph { x, y, angle, size, alpha, .. } = mark {
                assert!(x.is_finite() && y.is_finite() && angle.is_finite() && alpha.is_finite());
                assert!(*size <= MAIN * 1.15, "type stays small");
                assert!(*x > 0. && *x < w && *y > 0. && *y < H, "on screen");
            }
        }
    }

    #[test]
    fn trades_sides_through_a_song_with_seeks_and_changes() {
        let mut fonts = Fonts::new().expect("bundled fonts");
        let mut measure = |text: &str, weight: Weight| {
            let mut fonts = Fonts::new().unwrap();
            let mut x = 0.;
            let mut xs: Vec<f32> = text
                .chars()
                .map(|ch| {
                    let at = x;
                    x += fonts.advance(ch, weight);
                    at
                })
                .collect();
            xs.push(x);
            xs
        };
        let mut sides = Sides::new(16. / 9.);
        let w = sides.w;
        let a = song("a");
        let (mut left, mut right) = (0, 0);
        let mut t = 0.;
        while t < 70. {
            let (marks, _) = sides.step(&mut fonts, &mut measure, &a, t, 1. / 60., true);
            check(&marks, w);
            for mark in &marks {
                if let Mark::Glyph { x, .. } = mark {
                    match *x < w / 2. {
                        true => left += 1,
                        false => right += 1,
                    }
                }
            }
            t += 1. / 60.;
        }
        assert!(left > 1000 && right > 1000, "both sides are used");
        let looks = choreograph(&a);
        assert!(looks.iter().any(|look| look.enter == Enter::Swing), "the chorus swings");
        assert!(looks.iter().any(|look| look.echo), "held lines echo");
        assert!(looks.iter().any(|look| look.enter == Enter::Type), "the second verse types");
        let laid = sides.view.as_ref().unwrap().laid.clone();
        for pair in laid.lines.windows(3) {
            let (before, after) = (&pair[0], &pair[2]);
            if before.side == after.side && before.enter.is_finite() {
                assert!(before.leave + exit_length(before.look.exit) <= after.enter + 0.05, "a side is clear before its next line");
            }
        }
        assert!(laid.lines.iter().any(|line| line.look.enter == Enter::Burst), "lines come back with a burst");
        assert!(!laid.trails.is_empty(), "a streak hands each line to the other side");
        let heights: std::collections::BTreeSet<i32> = laid.lines.iter().map(|line| line.pivot.1 as i32).collect();
        assert!(heights.len() >= 6, "lines don't sit at a couple of fixed heights: {heights:?}");
        for line in &laid.lines {
            assert!(line.pivot.1 >= H * 0.27 - 0.5 && line.pivot.1 <= H * 0.76 + 0.5, "clear of the bars");
        }
        for (at, steps) in [(20., 60), (55., 60), (0.2, 120), (30., 30)] {
            let mut t = at;
            for _ in 0..steps {
                let (marks, _) = sides.step(&mut fonts, &mut measure, &a, t, 1. / 60., true);
                check(&marks, w);
                t += 1. / 60.;
            }
        }
        let b = song("b");
        let mut settled = false;
        for i in 0..900 {
            let (marks, pace) = sides.step(&mut fonts, &mut measure, &b, i as f32 / 60., 1. / 60., i % 200 < 150);
            check(&marks, w);
            settled |= matches!(pace, Pace::Wait(_) | Pace::Still);
        }
        assert!(settled, "it rests between lines");
    }
}
