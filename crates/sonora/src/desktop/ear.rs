//! Listens for the drop: the moment a song goes from where it was to far louder at once, like the
//! bass slamming back in after a build-up. It reads the spectrum the visualizer already has, a
//! few dozen times a second and only while the desktop layer is up, so it costs next to nothing.
//!
//! A drop is a jump within about half a second, of the whole mix or of the bass, up to about the
//! loudest the song has been. A song that is simply loud, or swells slowly, has no drop. After
//! one, until the song settles back, each kick of the bass is reported too, so the lyrics can
//! move with it.

use std::collections::VecDeque;

/// How long the ear has to have heard a song before it trusts what it knows of it.
const SETTLED: f32 = 8.;
/// How much past it keeps.
const KEPT: f32 = 6.;
/// The least time between two drops.
const COOLDOWN: f32 = 20.;
/// The longest a drop's stretch of kicks lasts.
const STRETCH: f32 = 30.;
/// The bands counted as bass: the lowest of the spectrum's 32, about 100 to 200 Hz.
const BASS: usize = 6;

/// What the ear heard on a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// The drop, and how hard it hit, about 0..1.
    Drop(f32),
    /// A kick of the bass in the stretch after a drop.
    Kick,
}

#[derive(Default)]
pub struct Ear {
    /// How long it has listened since the song started or moved.
    clock: f32,
    /// The mix and the bass on every tick, with when.
    past: VecDeque<(f32, f32, f32)>,
    level: f32,
    bass: f32,
    /// The bass a tick ago, and how much it rose since, for kicks.
    last_bass: f32,
    onset: f32,
    /// The loudest the song has held for about a second, sinking slowly.
    top: f32,
    held: f32,
    last_drop: Option<f32>,
    /// While the stretch after a drop lasts: how loud the drop was, and when it ends at the latest.
    stretch: Option<(f32, f32)>,
    last_kick: f32,
}

impl Ear {
    /// Forgets the song, after a jump, a pause or a new one.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Takes the spectrum's bands, `dt` seconds after the last tick.
    pub fn hear(&mut self, bands: &[f32], dt: f32) -> Option<Heard> {
        if bands.is_empty() || !dt.is_finite() || dt <= 0. {
            return None;
        }
        let dt = dt.min(0.25);
        self.clock += dt;
        let mean = |bands: &[f32]| bands.iter().sum::<f32>() / bands.len().max(1) as f32;
        let level_now = mean(bands);
        let bass_now = mean(&bands[..BASS.min(bands.len())]);
        // quick to follow, so a drop shows within a tick or two
        let quick = 1. - (-dt / 0.09).exp();
        self.level += (level_now - self.level) * quick;
        self.bass += (bass_now - self.bass) * quick;
        self.held += (self.level - self.held) * (1. - (-dt / 1.).exp());
        self.top = (self.top * (-dt * 0.01).exp()).max(self.held);

        let between = |from: f32, to: f32| {
            let (mut level, mut bass, mut count) = (0., 0., 0);
            for (at, l, b) in &self.past {
                if *at >= self.clock - from && *at <= self.clock - to {
                    level += l;
                    bass += b;
                    count += 1;
                }
            }
            (count > 0).then(|| (level / count as f32, bass / count as f32))
        };
        self.onset = bass_now - self.last_bass;
        let heard = match (
            self.clock >= SETTLED,
            between(1.2, 0.45),
            between(KEPT, 0.45),
        ) {
            (true, Some(just), Some(before)) => self.judge(just, before),
            _ => None,
        };

        self.past.push_back((self.clock, self.level, self.bass));
        while self
            .past
            .front()
            .is_some_and(|(at, _, _)| *at < self.clock - KEPT)
        {
            self.past.pop_front();
        }
        self.last_bass = bass_now;
        heard
    }

    fn judge(
        &mut self,
        (just_level, just_bass): (f32, f32),
        (before_level, _): (f32, f32),
    ) -> Option<Heard> {
        let cooled = self.last_drop.is_none_or(|at| self.clock - at >= COOLDOWN);
        let jumped = self.level >= just_level * 1.3 && self.level - just_level >= 0.08;
        let slammed = self.bass >= just_bass * 1.6 && self.bass - just_bass >= 0.15;
        // up to about the loudest the song has been, and well above the last few seconds
        let loud = self.level >= self.top * 0.9 && self.level >= before_level * 1.2;
        if cooled && loud && (jumped || slammed) {
            self.last_drop = Some(self.clock);
            self.stretch = Some((self.level, self.clock + STRETCH));
            self.last_kick = self.clock;
            let rise = (self.level - just_level).max(self.bass - just_bass);
            return Some(Heard::Drop((rise / 0.4).clamp(0.35, 1.)));
        }

        // the stretch after it lasts while the song stays near as loud
        let (dropped, until) = self.stretch?;
        if self.clock > until || self.held < dropped * 0.7 {
            self.stretch = None;
            return None;
        }
        if self.onset >= 0.06 && self.clock - self.last_kick >= 0.28 {
            self.last_kick = self.clock;
            return Some(Heard::Kick);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: f32 = 0.03;

    /// Bands for a mix at `level` with its bass at `bass`.
    fn bands(level: f32, bass: f32) -> Vec<f32> {
        let rest = (level * 32. - bass * BASS as f32) / (32 - BASS) as f32;
        (0..32)
            .map(|band| if band < BASS { bass } else { rest.max(0.) })
            .collect()
    }

    /// Runs the ear over `song`, a level and bass for each moment, and says what it heard when.
    fn listen(seconds: f32, song: impl Fn(f32) -> (f32, f32)) -> Vec<(f32, Heard)> {
        let mut ear = Ear::default();
        let mut heard = Vec::new();
        let mut t = 0.;
        while t < seconds {
            let (level, bass) = song(t);
            if let Some(what) = ear.hear(&bands(level, bass), TICK) {
                heard.push((t, what));
            }
            t += TICK;
        }
        heard
    }

    fn drops(heard: &[(f32, Heard)]) -> Vec<f32> {
        heard
            .iter()
            .filter(|(_, what)| matches!(what, Heard::Drop(_)))
            .map(|(t, _)| *t)
            .collect()
    }

    /// A kick of the bass twice a second, from `from` on.
    fn kick(t: f32, from: f32) -> f32 {
        match t >= from {
            true => (1. - ((t - from) * 2.).fract() * 3.).max(0.) * 0.25,
            false => 0.,
        }
    }

    #[test]
    fn hears_the_drop_after_a_build_up_and_the_kicks_after_it() {
        // a verse, a build-up with the bass taken out, then the drop at 24 s
        let heard = listen(45., |t| match t {
            t if t < 16. => (0.28, 0.3),
            t if t < 24. => (0.3 + (t - 16.) * 0.01, 0.06),
            t => (0.62, 0.55 + kick(t, 24.)),
        });
        let drops = drops(&heard);
        assert_eq!(drops.len(), 1, "{heard:?}");
        assert!((24. ..24.4).contains(&drops[0]), "late: {drops:?}");
        let kicks = heard
            .iter()
            .filter(|(t, what)| *what == Heard::Kick && *t > 25.)
            .count();
        assert!(kicks >= 20, "{kicks} kicks in 20 s at two a second");
    }

    #[test]
    fn a_song_loud_from_the_start_or_swelling_slowly_has_no_drop() {
        let loud = listen(60., |t| (0.6 + 0.03 * (t * 1.7).sin(), 0.5 + kick(t, 0.)));
        assert!(drops(&loud).is_empty(), "{loud:?}");
        let swell = listen(60., |t| (0.15 + (t / 60.) * 0.6, 0.1 + (t / 60.) * 0.5));
        assert!(drops(&swell).is_empty(), "{swell:?}");
        // and a quiet song never calls a little rise a drop, though the rise is quick
        let quiet = listen(60., |t| {
            if (t % 10.) < 5. {
                (0.1, 0.1)
            } else {
                (0.14, 0.12)
            }
        });
        assert!(drops(&quiet).is_empty(), "{quiet:?}");
    }

    #[test]
    fn two_drops_need_time_between_them() {
        // drop, a short break, drop again 12 s later: the second is too soon
        let heard = listen(60., |t| match t {
            t if t < 15. => (0.25, 0.2),
            t if t < 22. => (0.65, 0.6),
            t if t < 27. => (0.25, 0.05),
            t if t < 40. => (0.65, 0.6),
            t if t < 47. => (0.25, 0.05),
            _ => (0.66, 0.6),
        });
        assert_eq!(drops(&heard).len(), 2, "{heard:?}");
    }
}
