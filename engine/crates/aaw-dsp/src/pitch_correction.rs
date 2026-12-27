//! Pitch correction: one voice's pitch heard, and moved to the nearest note
//! of a scale.
//!
//! **Hearing the pitch.** Every `HOP_S` the voice's period is found, by
//! YIN (de Cheveigné and Kawahara's difference function, normalized by its
//! mean so far) on the sum of the channels brought down to about 12 kHz,
//! then refined at the song's rate around the lag found. A window that is
//! too quiet, or whose best lag is not clearly periodic, is unvoiced: a
//! breath, a consonant, a rest.
//!
//! **Looking ahead.** The pitch is heard `LOOK_S` ahead of the frame being
//! played, so what is decided for a frame sees as far after it as before.
//! The note is the nearest of the scale to the median pitch of that span:
//! a median keeps the edge of a change of note where it is, and a span the
//! length of a vibrato's cycle takes the vibrato out. A note switches only
//! when the median is half a semitone nearer the next, so a voice between
//! two does not flip.
//!
//! **What it is moved to.** Within a note the pitch is split three ways:
//! its centre (its mean since the note began, over at most `CENTRE_S`), its
//! drift (the mean of the span around the frame, less the centre: the slow
//! wander) and its vibrato (what is left: what moves faster). The centre is
//! moved onto the note, the drift is kept by `drift_percent` and the vibrato
//! by `vibrato_percent`, and the correction that makes it so is reached with
//! a time constant of `speed_ms`, at 0 at once. Hard and fast, with neither
//! kept, the voice steps from note to note, the tuning heard as an effect;
//! slower, with both, the notes are only brought onto pitch.
//!
//! **Moving it.** The input goes through a delay that is read faster or
//! slower than it is written: read faster, its pitch goes up and the delay
//! shrinks, read between frames through a windowed sinc. When the delay has
//! moved a period or more from where it rests it jumps back by a whole
//! number of periods, the length that lines the two readings up best,
//! crossfaded, so for a voice the join is a period repeated or left out,
//! not heard. The formants move with the pitch, as
//! they do on a tape run faster: a semitone moves them 6%.
//!
//! The device is `latency(rate)` frames late, which the renderer makes up
//! for; the delay rests there, and goes back there over 4 ms once the voice
//! stops with nothing corrected. From there, with nothing to correct, it is
//! the input that late, bit for bit.

use crate::biquad::{butter, Cascade};
use crate::envelope::Knob;
use crate::{Clock, Frame};
use std::f64::consts::PI;

/// The lowest and highest pitches heard.
pub const FLOOR_HZ: f64 = 40.0;
pub const CEILING_HZ: f64 = 1500.0;

/// The rate the period is first found at.
const ANALYSIS_HZ: f64 = 12000.0;
/// How often the pitch is heard.
const HOP_S: f64 = 0.005;
/// How far ahead of the frame played the pitch is heard, and so how far
/// either side of it a note is judged.
pub const LOOK_S: f64 = 0.1;
/// YIN's threshold: a lag whose normalized difference is under it is a period.
const THRESHOLD: f64 = 0.15;
/// A window quieter than this, RMS, is unvoiced (-60 dBFS).
const GATE: f64 = 1e-3;
/// How long a note's centre is averaged over, once it has lasted that long.
const CENTRE_S: f64 = 0.4;
/// How much nearer another note the median must be to switch to it, as a
/// part of the two notes' distance: 0.2 is past 60% of the way there, a
/// semitone step sung 30 cents flat, and a vibrato across the middle holds.
const HYSTERESIS: f64 = 0.2;
/// How far from the pitch sung around it another pitch may be and still be
/// the same note's: a vibrato's whole swing, not the next note's.
const NEIGHBOUR: f64 = 0.9;
/// A pitch this far from the median is a mishearing, and the median is
/// taken for it, when no hop beside it agrees with it, or when it is about
/// an octave, a twelfth or two octaves away (YIN's half or double period)
/// for fewer than `BRIEF` hops; otherwise it is a short note.
const ASTRAY: f64 = 2.0;
/// Hops unvoiced before the correction lets go: a dropout of the detector
/// inside a note is held over.
const HOLD: usize = 3;
/// Hops (25 ms) a pitch an octave from the others must last to be a note.
const BRIEF: usize = 5;
/// How fast the correction lets go once a voice stops.
const RELEASE_S: f64 = 0.03;
/// How far from rest, in periods, the delay may be before it jumps back by
/// whole periods toward it: a jump leaves it within 0.4 of one.
const REACH: f64 = 0.6;
/// The most a pitch is moved, in semitones.
const MOST: f64 = 4.0;
/// The taps of the interpolation between frames, and the phases of its table.
const TAPS: usize = 16;
const PHASES: usize = 512;

/// A Kaiser-windowed sinc (beta 7, cut at 90% of half the rate) for each of
/// `PHASES + 1` points between frames: the taps for the frames from 7 before
/// to 8 after, each phase's summing to 1.
fn interpolation() -> Vec<[f64; TAPS]> {
    let half = (TAPS / 2) as f64;
    let (cut, beta) = (0.9, 7.0);
    let i0 = crate::resample::i0;
    (0..=PHASES)
        .map(|phase| {
            let t = phase as f64 / PHASES as f64;
            let mut taps: [f64; TAPS] = std::array::from_fn(|k| {
                let x = k as f64 - (half - 1.0) - t;
                let sinc = if x == 0.0 { 1.0 } else { (PI * cut * x).sin() / (PI * cut * x) };
                let r = (x / half).clamp(-1.0, 1.0);
                cut * sinc * i0(beta * (1.0 - r * r).sqrt()) / i0(beta)
            });
            let sum: f64 = taps.iter().sum();
            taps.iter_mut().for_each(|v| *v /= sum);
            taps
        })
        .collect()
}

/// The longest period, in frames.
fn longest(rate: f64) -> usize {
    (rate / FLOOR_HZ).ceil() as usize
}

/// The analysis rate's factor, and the frames of a hop.
fn steps(rate: f64) -> (usize, usize) {
    let factor = ((rate / ANALYSIS_HZ).round() as usize).max(1);
    let hop = ((HOP_S * rate / factor as f64).round() as usize).max(1);
    (factor, hop * factor)
}

/// Hops looked ahead.
fn ahead_hops() -> usize {
    (LOOK_S / HOP_S).round() as usize
}

/// Frames between the newest frame and the middle of the window heard: the
/// window reaches a longest period and a lag either side of its middle.
fn reach(rate: f64) -> usize {
    longest(rate) + steps(rate).0 + 16
}

/// Frames by which the device delays its input: the window heard, the hops
/// looked ahead and the one being played. The delay rests there, with room
/// for a period's jump either way.
pub fn latency(rate: f64) -> usize {
    reach(rate) + (ahead_hops() + 1) * steps(rate).1
}

/// The notes of a scale: which of the twelve pitch classes, C first.
pub fn classes(root: i64, degrees: &[i64]) -> [bool; 12] {
    let mut out = [false; 12];
    for d in degrees {
        out[(root + d).rem_euclid(12) as usize] = true;
    }
    out
}

/// The note of `notes` nearest `pitch`, in semitones from MIDI 0; halfway
/// between two goes down.
fn nearest(notes: &[bool; 12], pitch: f64) -> f64 {
    let base = pitch.round() as i64;
    let mut best: Option<i64> = None;
    for k in base - 7..=base + 7 {
        if notes[k.rem_euclid(12) as usize] && best.is_none_or(|b| (pitch - k as f64).abs() < (pitch - b as f64).abs()) {
            best = Some(k);
        }
    }
    best.map_or(pitch.round(), |b| b as f64)
}

/// What has been decided of the voice so far, for the hop being played.
#[derive(Clone, Copy, Debug)]
struct Track {
    voiced: bool,
    /// Hops unvoiced since it last was.
    quiet: usize,
    /// The note and the hop it began at.
    target: f64,
    start: usize,
    /// The correction wanted, and the one reached, in semitones.
    wanted: f64,
    applied: f64,
    /// The last period, in frames.
    period: f64,
}

/// A jump of the delay, crossfaded: where the reading it leaves was, and the
/// frames left of the fade.
#[derive(Clone, Copy, Debug)]
struct Fade {
    old: f64,
    left: usize,
    length: usize,
}

#[derive(Clone, Debug)]
pub struct PitchCorrection {
    rate: f64,
    notes: [bool; 12],
    latency: usize,
    longest: usize,
    reach: usize,
    /// The input: a ring.
    ring: Vec<Frame>,
    frames: usize,
    /// The interpolation's taps at each phase between frames.
    kernel: Vec<[f64; TAPS]>,
    /// The lowpass before the analysis rate, and that rate's factor.
    down: Cascade,
    factor: usize,
    /// The channels' sum at the analysis rate: a ring.
    mono: Vec<f64>,
    analysed: usize,
    /// Frames of a hop at the song's rate.
    hop: usize,
    /// The window and the lags at the analysis rate.
    window: usize,
    lags: (usize, usize),
    difference: Vec<f64>,
    /// Each hop's pitch in semitones (NaN unvoiced) and period: rings.
    pitches: Vec<f64>,
    periods: Vec<f64>,
    /// Each hop of the input's mean square, both channels at full band, as
    /// heard: a ring, and the sum of the hop being filled.
    levels: Vec<f64>,
    level: f64,
    hops: usize,
    /// Hops looked ahead, and that a centre is the mean of at most.
    ahead: usize,
    centre: usize,
    span: Vec<f64>,
    track: Track,
    /// The correction at the start and at the end of the hop being played.
    from: f64,
    to: f64,
    at: usize,
    /// The delay being read, in frames.
    delay: f64,
    fade: Option<Fade>,
    pub speed: Knob,
    pub vibrato: Knob,
    pub drift: Knob,
    values: [Vec<f64>; 3],
    /// Bypassed: it goes on hearing the voice, and plays its input at rest.
    bypassed: bool,
}

impl PitchCorrection {
    pub fn new(notes: [bool; 12], speed: Knob, vibrato: Knob, drift: Knob, bypassed: bool, rate: f64, max_block: usize) -> PitchCorrection {
        let (factor, hop) = steps(rate);
        let analysis = rate / factor as f64;
        let latency = latency(rate);
        let longest = longest(rate);
        let window = (analysis / FLOOR_HZ).ceil() as usize;
        let lags = ((analysis / CEILING_HZ).floor().max(2.0) as usize, (analysis / FLOOR_HZ).ceil() as usize);
        let ahead = ahead_hops();
        let centre = (CENTRE_S / HOP_S).round() as usize;
        PitchCorrection {
            rate,
            notes,
            latency,
            longest,
            reach: reach(rate),
            ring: vec![[0.0; 2]; (latency + 4 * longest + 64).next_power_of_two()],
            frames: 0,
            kernel: interpolation(),
            down: Cascade::new(butter(4, 0.4 * analysis, false, rate)),
            factor,
            // The analysis, and the joins' first search, which reads as far
            // back as the delay.
            mono: vec![0.0; (2 * (window + lags.1) + 16).max((latency + 2 * longest) / factor + 16).next_power_of_two()],
            analysed: 0,
            hop,
            window,
            lags,
            difference: vec![0.0; lags.1 + 2],
            pitches: vec![f64::NAN; (centre + 2 * ahead + 4).next_power_of_two()],
            periods: vec![0.0; (centre + 2 * ahead + 4).next_power_of_two()],
            levels: vec![0.0; ((latency + 2 * longest) / hop + 8).next_power_of_two()],
            level: 0.0,
            hops: 0,
            ahead,
            centre,
            span: Vec::with_capacity(2 * ahead + 1),
            track: Track { voiced: false, quiet: 0, target: 0.0, start: 0, wanted: 0.0, applied: 0.0, period: 0.0 },
            from: 0.0,
            to: 0.0,
            at: 0,
            delay: latency as f64,
            fade: None,
            speed,
            vibrato,
            drift,
            values: [0; 3].map(|_| vec![0.0; max_block]),
            bypassed,
        }
    }

    /// The channels' sum, halved, of the input frame `i`.
    #[inline]
    fn mid(&self, i: usize) -> f64 {
        let f = self.ring[i & (self.ring.len() - 1)];
        0.5 * (f[0] + f[1])
    }

    /// The period, at the analysis rate, of the window centred on analysis
    /// frame `centre`, or none if it is unvoiced.
    fn yin(&mut self, centre: usize) -> Option<f64> {
        let (n, (low, high)) = (self.window, self.lags);
        let mm = self.mono.len() - 1;
        let start = centre.wrapping_sub((n + high) / 2);
        let x = |j: usize| self.mono[start.wrapping_add(j) & mm];
        let energy: f64 = (0..n).map(|j| x(j) * x(j)).sum();
        if energy < GATE * GATE * n as f64 {
            return None;
        }
        let mut sum = 0.0;
        self.difference[0] = 1.0;
        for tau in 1..=high {
            let mut d = 0.0;
            for j in 0..n {
                let v = x(j) - x(j + tau);
                d += v * v;
            }
            sum += d;
            self.difference[tau] = if sum > 0.0 { d * tau as f64 / sum } else { 1.0 };
        }
        let d = &self.difference;
        let mut tau = (low..=high).find(|&t| d[t] < THRESHOLD)?;
        while tau < high && d[tau + 1] < d[tau] {
            tau += 1;
        }
        Some(tau as f64 + parabola(d[tau - 1], d[tau], d[tau.min(high - 1) + 1]))
    }

    /// The period near `guess` frames, at the song's rate, of the window
    /// centred on frame `centre`.
    fn refine(&self, centre: usize, guess: f64) -> f64 {
        let reach = self.factor + 1;
        let low = (guess.floor() as usize).saturating_sub(reach).max(2);
        let high = (guess.ceil() as usize + reach).min(self.longest + reach);
        let n = self.longest;
        let start = centre.wrapping_sub((n + high) / 2);
        let d = |l: usize| -> f64 {
            (0..n)
                .map(|j| {
                    let v = self.mid(start.wrapping_add(j)) - self.mid(start.wrapping_add(j + l));
                    v * v
                })
                .sum()
        };
        let (mut best, mut values) = (1, [f64::MAX; 3]);
        let mut window = [d(low - 1), d(low), 0.0];
        for l in low..=high {
            window[2] = d(l + 1);
            if window[1] < values[1] {
                (best, values) = (l, window);
            }
            window = [window[1], window[2], 0.0];
        }
        best as f64 + crest(-values[0], -values[1], -values[2], best as f64)
    }

    /// Hears the newest hop's pitch, and decides the correction for the
    /// hop `ahead` before it, at the end of the hop to be played.
    fn analyse(&mut self, speed_ms: f64, vibrato: f64, drift: f64) {
        let hop_s = self.hop as f64 / self.rate;
        let centre = (self.frames - 1).wrapping_sub(self.reach);
        let lag = self.yin(self.analysed.wrapping_sub(1).wrapping_sub(self.reach / self.factor));
        let period = lag.map(|l| self.refine(centre, l * self.factor as f64)).filter(|p| p.is_finite() && *p > 1.0);
        let pm = self.pitches.len() - 1;
        let k = self.hops;
        self.hops += 1;
        self.pitches[k & pm] = period.map_or(f64::NAN, |p| 69.0 + 12.0 * (self.rate / p / 440.0).log2());
        self.periods[k & pm] = period.unwrap_or(0.0);
        let Some(c) = k.checked_sub(self.ahead) else { return };
        let pitch = |j: usize| self.pitches[j & pm];
        self.span.clear();
        for j in c.saturating_sub(self.ahead)..=k {
            if !pitch(j).is_nan() {
                self.span.push(pitch(j));
            }
        }
        let now = pitch(c);
        let t = &mut self.track;
        if now.is_nan() || self.span.is_empty() {
            t.quiet += 1;
            if t.quiet > HOLD {
                t.voiced = false;
                t.wanted = 0.0;
                // The next note's period is its own: no join until it has one.
                t.period = 0.0;
            }
        } else {
            self.span.sort_unstable_by(f64::total_cmp);
            let whole = self.span[self.span.len() / 2];
            // The hops in a row, this one among them, that agree with it.
            let agrees = |j: usize| (pitch(j) - now).abs() < 1.0;
            let first = c.saturating_sub(self.ahead);
            let before = (1..=c - first).take_while(|i| agrees(c - i)).count();
            let after = (1..=k - c).take_while(|i| agrees(c + i)).count();
            let astray = misheard((now - whole).abs(), 1 + before + after);
            let now = if astray { whole } else { now };
            // The median of the span's pitches near this one: a vibrato's
            // whole swing, but not the notes either side of a short one,
            // which then stands as a note of its own.
            let low = self.span.partition_point(|p| *p < now - NEIGHBOUR);
            let high = self.span.partition_point(|p| *p <= now + NEIGHBOUR);
            let median = if high > low { self.span[(low + high) / 2] } else { now };
            let next = nearest(&self.notes, median);
            // A note the scale no longer has (it changed while playing) gives way at once.
            let kept = self.notes[(t.target as i64).rem_euclid(12) as usize];
            if !t.voiced || !kept || (next != t.target && (median - next).abs() + HYSTERESIS * (next - t.target).abs() < (median - t.target).abs()) {
                t.target = next;
                t.start = c;
            }
            t.voiced = true;
            t.quiet = 0;
            // A mishearing's period is not the voice's: the joins keep the last.
            // One a whole number of times shorter than the last, an octave up
            // or a mishearing that passed for one, keeps that multiple of it,
            // the longer: either way a whole number of the voice's periods.
            let p = self.periods[c & pm];
            if !astray && p > 0.0 {
                let times = (t.period / p).round();
                t.period = if (2.0..=4.0).contains(&times) && (t.period / p / times - 1.0).abs() < 0.03 { p * times } else { p };
            }
            // The note's own pitches: from its start, near what is sung. Its
            // centre counts those nearer still, a usual vibrato's swing, so
            // that a slide into the note is not averaged into where it sits.
            let mean = |from: usize, near: f64| {
                let (mut sum, mut n) = (0.0, 0);
                for j in from.max(t.start)..=k {
                    let p = pitch(j);
                    if (p - median).abs() <= near {
                        sum += p;
                        n += 1;
                    }
                }
                if n == 0 { now } else { sum / n as f64 }
            };
            let slow = mean(c.saturating_sub(self.ahead), NEIGHBOUR);
            let middle = mean(c.saturating_sub(self.centre), NEIGHBOUR / 2.0);
            let out = t.target + drift * (slow - middle) + vibrato * (now - slow);
            t.wanted = (out - now).clamp(-MOST, MOST);
        }
        // Once the voice stops the correction lets go at once, whatever the
        // speed, so that breaths and consonants pass as they came.
        let tau = if t.voiced { speed_ms / 1000.0 } else { RELEASE_S };
        t.applied = if tau <= 0.0 { t.wanted } else { t.applied + (1.0 - (-hop_s / tau).exp()) * (t.wanted - t.applied) };
        // Let go of the last hundredth of a cent once the voice has stopped,
        // so that the delay can go back to rest.
        if !t.voiced && t.applied.abs() < 1e-4 {
            t.applied = 0.0;
        }
        // Bypassed, none is applied, so that turned back on the correction
        // comes in at its speed.
        if self.bypassed {
            self.track.applied = 0.0;
        }
    }

    /// The input `delay` frames before the newest, between frames.
    #[inline]
    fn read(&self, delay: f64) -> Frame {
        let rm = self.ring.len() - 1;
        let pos = (self.frames - 1) as f64 - delay;
        let i = pos.floor();
        let t = pos - i;
        // Before the ring has filled, a frame before the first: through i64,
        // so that it wraps into the ring's silence rather than stopping at 0.
        let i = i as i64 as usize;
        if t == 0.0 {
            return self.ring[i & rm];
        }
        let at = t * PHASES as f64;
        let phase = (at as usize).min(PHASES - 1);
        let w = at - phase as f64;
        let (a, b) = (&self.kernel[phase], &self.kernel[phase + 1]);
        let first = i.wrapping_sub(TAPS / 2 - 1);
        let mut out = [0.0; 2];
        for k in 0..TAPS {
            let tap = a[k] + (b[k] - a[k]) * w;
            let f = self.ring[first.wrapping_add(k) & rm];
            out[0] += f[0] * tap;
            out[1] += f[1] * tap;
        }
        out
    }

    /// Whether all the input the fade back to rest would play, from the
    /// reading at the delay and the one at rest, `off` apart, is under the
    /// gate: every hop it touches, as heard.
    fn hushed(&self, off: f64) -> bool {
        let fade = (0.004 * self.rate).round() as usize;
        let rest = self.latency;
        let (far, near) = (rest + off.max(0.0).ceil() as usize, rest.saturating_sub((-off).max(0.0).ceil() as usize));
        let (oldest, newest) = (self.frames.wrapping_sub(far + 1), self.frames.wrapping_sub(near + 1) + fade);
        // A hop being filled is not yet heard.
        if newest / self.hop >= self.frames / self.hop {
            return false;
        }
        let lm = self.levels.len() - 1;
        (oldest / self.hop..=newest / self.hop).all(|h| self.levels[h & lm] < GATE * GATE)
    }

    /// The jump near `guess` frames that lines the input read at `delay` up
    /// best with the input read at `delay - jump`, over `span`: first among
    /// the analysis rate's lags, then the best whole frame near that, then
    /// between frames. Its work is about two correlations of the analysis
    /// rate's whole search and a few at the song's rate, whatever the period.
    fn jump(&self, delay: f64, guess: f64, period: f64, span: usize) -> f64 {
        let reach = ((0.05 * period).round() as i64).max(2);
        let from = (self.frames - 1).wrapping_sub(delay.round() as usize);
        let score = |j: i64| {
            let to = from.wrapping_add_signed(j as isize);
            let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
            // What the fade is about to play from each reading.
            for k in 0..span {
                let a = self.mid(from.wrapping_add(k));
                let b = self.mid(to.wrapping_add(k));
                ab += a * b;
                aa += a * a;
                bb += b * b;
            }
            if aa > 0.0 && bb > 0.0 { ab / (aa * bb).sqrt() } else { 0.0 }
        };
        let centre = guess.round() as i64;
        let f = self.factor as i64;
        let start = if reach <= 2 * f {
            // A short search: every frame of it.
            let mut best = (f64::NEG_INFINITY, centre);
            for j in (centre - reach..=centre + reach).filter(|j| *j != 0) {
                let s = score(j);
                if s > best.0 {
                    best = (s, j);
                }
            }
            best.1
        } else {
            // The analysis rate's lags, its frames a factor apart: the input
            // frame `i` is its frame `(i + 1) / factor - 1`.
            let mm = self.mono.len() - 1;
            let a0 = ((from.wrapping_add(1)) / self.factor).wrapping_sub(1);
            let n = (span / self.factor).max(1);
            let coarse = |l: i64| {
                let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
                for k in 0..n {
                    let a = self.mono[a0.wrapping_add(k) & mm];
                    let b = self.mono[a0.wrapping_add_signed(l as isize).wrapping_add(k) & mm];
                    ab += a * b;
                    aa += a * a;
                    bb += b * b;
                }
                if aa > 0.0 && bb > 0.0 { ab / (aa * bb).sqrt() } else { 0.0 }
            };
            let mut best = (f64::NEG_INFINITY, centre / f);
            for l in ((centre - reach) / f..=(centre + reach) / f).filter(|l| *l != 0) {
                let s = coarse(l);
                if s > best.0 {
                    best = (s, l);
                }
            }
            best.1 * f
        };
        // Up the correlation to its peak at the song's rate, within a factor
        // of the first search's lag.
        let (mut j, mut here) = (start, score(start));
        let near = |j: i64| j != 0 && (j - start).abs() <= f;
        loop {
            let up = if near(j + 1) { score(j + 1) } else { f64::NEG_INFINITY };
            let down = if near(j - 1) { score(j - 1) } else { f64::NEG_INFINITY };
            if up > here && up >= down {
                (j, here) = (j + 1, up);
            } else if down > here {
                (j, here) = (j - 1, down);
            } else {
                break;
            }
        }
        // The peak of the correlation, between frames.
        if j - 1 != 0 && j + 1 != 0 {
            j as f64 + crest(score(j - 1), here, score(j + 1), period)
        } else {
            j as f64
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        let mut values = std::mem::take(&mut self.values);
        let [speeds, vibratos, drifts] = &mut values;
        // A hop's correction is played the latency later, and made up for:
        // the lanes are read at the time of what is played.
        let heard = clock.earlier(self.latency);
        self.speed.fill(heard.frame, heard.step, &mut speeds[..n]);
        self.vibrato.fill(heard.frame, heard.step, &mut vibratos[..n]);
        self.drift.fill(heard.frame, heard.step, &mut drifts[..n]);
        let (rm, mm) = (self.ring.len() - 1, self.mono.len() - 1);
        let rest = self.latency as f64;
        for i in 0..n {
            let input = x[i];
            self.ring[self.frames & rm] = input;
            self.frames = self.frames.wrapping_add(1);
            self.level += 0.5 * (input[0] * input[0] + input[1] * input[1]);
            if self.frames % self.hop == 0 {
                let lm = self.levels.len() - 1;
                self.levels[(self.frames / self.hop - 1) & lm] = self.level / self.hop as f64;
                self.level = 0.0;
            }
            let low = self.down.tick([0.5 * (input[0] + input[1]), 0.0])[0];
            if self.frames % self.factor == 0 {
                self.mono[self.analysed & mm] = low;
                self.analysed = self.analysed.wrapping_add(1);
            }
            if self.frames % self.hop == 0 {
                self.analyse(speeds[i].max(0.0), vibratos[i].clamp(0.0, 100.0) / 100.0, drifts[i].clamp(0.0, 100.0) / 100.0);
                self.from = self.to;
                self.to = if self.bypassed { 0.0 } else { self.track.applied };
                if self.bypassed {
                    self.from = 0.0;
                }
                self.at = 0;
            }
            self.at += 1;
            let c = self.from + (self.to - self.from) * (self.at as f64 / self.hop as f64);
            let ratio = if c == 0.0 { 1.0 } else { (c / 12.0).exp2() };
            x[i] = match self.fade {
                None => self.read(self.delay),
                Some(f) => {
                    let w = 0.5 - 0.5 * (PI * (f.length - f.left) as f64 / f.length as f64).cos();
                    let (old, new) = (self.read(f.old), self.read(self.delay));
                    [old[0] + (new[0] - old[0]) * w, old[1] + (new[1] - old[1]) * w]
                }
            };
            self.delay += 1.0 - ratio;
            if let Some(f) = &mut self.fade {
                f.old += 1.0 - ratio;
                f.left -= 1;
                if f.left == 0 {
                    self.fade = None;
                }
            }
            let period = if self.track.period > 0.0 { self.track.period } else { 0.01 * self.rate };
            let limit = (REACH * period).max(0.004 * self.rate);
            let off = self.delay - rest;
            let still = self.bypassed || (self.from == 0.0 && self.to == 0.0);
            if self.fade.is_none() && self.track.voiced && self.track.period > 0.0 && off.abs() > limit {
                // Toward rest by whole periods, lined up on the voice: while
                // it corrects, and bypassed, while the voice goes on.
                let length = (period.clamp(0.004 * self.rate, self.longest as f64).round() as usize).max(1);
                let guess = (off / period).round() * period;
                let jump = self.jump(self.delay, guess, period, length);
                self.fade = Some(Fade { old: self.delay, left: length, length });
                self.delay -= jump;
            } else if self.fade.is_none() && off != 0.0 && !self.track.voiced && still && self.hushed(off) {
                // Nothing being corrected, and quiet: the rest of a period
                // back to rest, a jump not heard in silence, and from there
                // the input as it came.
                let length = (0.004 * self.rate).round() as usize;
                self.fade = Some(Fade { old: self.delay, left: length, length });
                self.delay = rest;
            }
        }
        self.values = values;
    }

    /// Continues from `old`, the same effect, its scale perhaps another: what
    /// it heard and the delay it reads carry on, the knobs glide, and the
    /// notes are this one's from the next hop on.
    pub fn take_over(&mut self, old: &mut PitchCorrection) {
        // At another rate (the session's changed while playing) what it heard
        // is counted in other frames: this one starts afresh.
        if old.rate != self.rate {
            return;
        }
        std::mem::swap(&mut self.ring, &mut old.ring);
        std::mem::swap(&mut self.mono, &mut old.mono);
        std::mem::swap(&mut self.pitches, &mut old.pitches);
        std::mem::swap(&mut self.periods, &mut old.periods);
        std::mem::swap(&mut self.levels, &mut old.levels);
        self.level = old.level;
        self.down.take_over(&old.down);
        self.frames = old.frames;
        self.analysed = old.analysed;
        self.hops = old.hops;
        self.track = old.track;
        self.from = old.from;
        self.to = old.to;
        self.at = old.at;
        self.delay = old.delay;
        self.fade = old.fade;
        self.speed.take_over(&old.speed);
        self.vibrato.take_over(&old.vibrato);
        self.drift.take_over(&old.drift);
        // Bypassed, what the old one was correcting is let go at once.
        if self.bypassed {
            (self.from, self.to) = (0.0, 0.0);
        }
    }
}

/// Whether a pitch `far` semitones from the span's median, `run` hops in a
/// row agreeing with it, is a mishearing: further than `ASTRAY` and alone,
/// or about an octave, a twelfth or two octaves away (YIN's half or double
/// period) and shorter than `BRIEF`.
fn misheard(far: f64, run: usize) -> bool {
    let octave = [12.0, 19.02, 24.0].iter().any(|o| (far - o).abs() < 1.0);
    far > ASTRAY && (run < 2 || (octave && run < BRIEF))
}

/// Where the most of three values a frame apart lies, from the middle one,
/// for a curve that is a cosine of `period` frames near its top: exact for
/// a sine, where a parabola is off by a few thousandths of a frame at a
/// short period, enough to be heard at a join.
fn crest(a: f64, b: f64, c: f64, period: f64) -> f64 {
    let w = 2.0 * PI / period.max(3.0);
    let (x, y) = ((c - a) * (1.0 - w.cos()), (2.0 * b - a - c) * w.sin());
    if y <= 0.0 {
        return parabola(-a, -b, -c);
    }
    ((x / y).atan() / w).clamp(-0.5, 0.5)
}

/// Where the least of three equally spaced values lies, from the middle one.
fn parabola(a: f64, b: f64, c: f64) -> f64 {
    let den = a - 2.0 * b + c;
    if den.abs() < 1e-12 {
        0.0
    } else {
        (0.5 * (a - c) / den).clamp(-0.5, 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{Envelope, Param};
    use std::sync::Arc;

    const RATE: f64 = 48000.0;
    const CHROMATIC: [i64; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

    fn clock() -> Clock {
        Clock { frame: 0, step: 1, total: 1 << 40 }
    }

    fn knob(v: f64) -> Knob {
        Knob::new(Param::fixed(v), 0)
    }

    fn device(notes: [bool; 12], speed: f64, vibrato: f64, drift: f64) -> PitchCorrection {
        PitchCorrection::new(notes, knob(speed), knob(vibrato), knob(drift), false, RATE, 512)
    }

    fn run(d: &mut PitchCorrection, x: &[Frame], block: usize) -> Vec<Frame> {
        let mut out = x.to_vec();
        for chunk in out.chunks_mut(block) {
            d.process(chunk, clock());
        }
        out
    }

    /// A voice-like tone: a fundamental following `pitch` (semitones from
    /// MIDI 0, a function of seconds) and its next five harmonics, falling.
    fn voice(pitch: impl Fn(f64) -> f64, seconds: f64) -> Vec<Frame> {
        let mut phase = 0.0;
        (0..(seconds * RATE) as usize)
            .map(|i| {
                let hz = 440.0 * ((pitch(i as f64 / RATE) - 69.0) / 12.0).exp2();
                phase += 2.0 * PI * hz / RATE;
                let v: f64 = (1..=6).map(|k| (k as f64 * phase).sin() / k as f64).sum::<f64>() * 0.2;
                [v, v]
            })
            .collect()
    }

    /// The pitch in semitones of `y` around frame `at`, by a YIN of its own
    /// (not the device's): the first lag whose normalized difference dips
    /// under 0.1.
    fn pitch_at(y: &[Frame], at: usize) -> f64 {
        let n = 2048;
        let start = at - n / 2;
        let d = |l: usize| -> f64 { (0..n).map(|j| (y[start + j][0] - y[start + j + l][0]).powi(2)).sum() };
        let mut ds = vec![1.0; 1302];
        let mut sum = 0.0;
        for l in 1..1302 {
            let v = d(l);
            sum += v;
            ds[l] = v * l as f64 / sum;
        }
        let mut l = (25..1300).find(|&l| ds[l] < 0.1).expect("a period");
        while ds[l + 1] < ds[l] {
            l += 1;
        }
        let p = l as f64 + parabola(ds[l - 1], ds[l], ds[l + 1]);
        69.0 + 12.0 * (RATE / p / 440.0).log2()
    }

    fn chromatic() -> [bool; 12] {
        classes(0, &CHROMATIC)
    }

    #[test]
    fn silence_and_a_click_pass_late_by_the_latency_bit_for_bit() {
        let mut x = vec![[0.0; 2]; 20000];
        // The first frame too: before the ring has filled, what is read is silence.
        x[0] = [0.3, 0.3];
        x[3000] = [0.7, -0.2];
        x[9000] = [0.1, 0.0];
        let mut d = device(chromatic(), 0.0, 0.0, 0.0);
        let y = run(&mut d, &x, 333);
        let l = latency(RATE);
        for i in 0..x.len() {
            let want = if i >= l { x[i - l] } else { [0.0; 2] };
            assert_eq!(y[i], want, "frame {i}");
        }
    }

    #[test]
    fn a_sharp_note_is_brought_onto_its_note() {
        for (note, cents) in [(69.0, 30.0), (57.0, -40.0), (45.0, 25.0), (76.0, -20.0), (33.0, 35.0)] {
            let x = voice(|_| note + cents / 100.0, 1.5);
            let mut d = device(chromatic(), 0.0, 0.0, 0.0);
            let y = run(&mut d, &x, 512);
            let got = pitch_at(&y, 60000);
            assert!((got - note).abs() < 0.03, "note {note} {cents:+} cents: {got}");
        }
    }

    #[test]
    fn a_note_in_tune_stays() {
        let x = voice(|_| 64.0, 1.0);
        let mut d = device(chromatic(), 20.0, 100.0, 100.0);
        let y = run(&mut d, &x, 512);
        assert!((pitch_at(&y, 30000) - 64.0).abs() < 0.02);
    }

    #[test]
    fn a_scale_picks_the_nearest_of_its_notes() {
        // C major: a C# 10 cents sharp is nearer D than C.
        let major = classes(0, &[0, 2, 4, 5, 7, 9, 11]);
        let x = voice(|_| 61.1, 1.5);
        let y = run(&mut device(major, 0.0, 0.0, 0.0), &x, 512);
        assert!((pitch_at(&y, 60000) - 62.0).abs() < 0.03);
        // D major's root moved: the same pitch is C#.
        let d_major = classes(2, &[0, 2, 4, 5, 7, 9, 11]);
        let y = run(&mut device(d_major, 0.0, 0.0, 0.0), &x, 512);
        assert!((pitch_at(&y, 60000) - 61.0).abs() < 0.03);
    }

    #[test]
    fn the_speed_is_how_fast_the_note_is_reached() {
        // A tone 40 cents flat: at 0 ms on the note at once; at 200 ms part way
        // after 100 ms, and there after a second.
        let x = voice(|_| 68.6, 2.0);
        let onset = latency(RATE) + (0.06 * RATE) as usize;
        let at = |speed: f64, after: f64| {
            let y = run(&mut device(chromatic(), speed, 0.0, 0.0), &x, 512);
            pitch_at(&y, onset + (after * RATE) as usize)
        };
        assert!((at(0.0, 0.1) - 69.0).abs() < 0.03);
        let part = at(200.0, 0.1);
        assert!(part > 68.65 && part < 68.9, "{part}");
        assert!((at(200.0, 1.3) - 69.0).abs() < 0.03);
    }

    /// A pitch track of `y`, every 10 ms from 0.4 s on.
    fn track(y: &[Frame]) -> Vec<f64> {
        (((0.4 * RATE) as usize)..y.len() - 4000).step_by(480).map(|i| pitch_at(y, i)).collect()
    }

    fn mean(v: &[f64]) -> f64 {
        v.iter().sum::<f64>() / v.len() as f64
    }

    fn depth(v: &[f64]) -> f64 {
        let m = mean(v);
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt() * 2f64.sqrt()
    }

    #[test]
    fn vibrato_is_kept_or_flattened() {
        // An A 20 cents sharp with a 5.5 Hz vibrato of 40 cents.
        let x = voice(|t| 69.2 + 0.4 * (2.0 * PI * 5.5 * t).sin(), 3.0);
        let kept = track(&run(&mut device(chromatic(), 0.0, 100.0, 100.0), &x, 512));
        assert!((mean(&kept) - 69.0).abs() < 0.05, "{}", mean(&kept));
        assert!((depth(&kept) - 0.4).abs() < 0.08, "{}", depth(&kept));
        let flat = track(&run(&mut device(chromatic(), 0.0, 0.0, 100.0), &x, 512));
        assert!((mean(&flat) - 69.0).abs() < 0.05, "{}", mean(&flat));
        assert!(depth(&flat) < 0.08, "{}", depth(&flat));
    }

    #[test]
    fn drift_is_kept_or_held_on_the_note() {
        // A 0.6 Hz wander of 30 cents around an A.
        let x = voice(|t| 69.0 + 0.3 * (2.0 * PI * 0.6 * t).sin(), 4.0);
        let kept = track(&run(&mut device(chromatic(), 0.0, 100.0, 100.0), &x, 512));
        assert!(depth(&kept) > 0.15, "{}", depth(&kept));
        let held = track(&run(&mut device(chromatic(), 0.0, 100.0, 0.0), &x, 512));
        assert!(depth(&held) < 0.06, "{}", depth(&held));
        assert!((mean(&held) - 69.0).abs() < 0.05);
    }

    #[test]
    fn a_vibrato_across_the_middle_does_not_flip_notes() {
        // Centred halfway between A and A#, with 30 cents of vibrato: it holds
        // the note it picks, at the vibrato's peaks and troughs alike.
        let x = voice(|t| 69.5 + 0.3 * (2.0 * PI * 5.0 * t).sin(), 3.0);
        let y = track(&run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512));
        let first = y[0].round();
        assert!(y.iter().all(|p| (p - first).abs() < 0.1), "{y:?}");
    }

    #[test]
    fn it_does_not_depend_on_the_blocks() {
        let x = voice(|t| 66.3 + 0.5 * (2.0 * PI * 5.0 * t).sin() + if t > 0.7 { 2.0 } else { 0.0 }, 1.5);
        let a = run(&mut device(chromatic(), 10.0, 50.0, 50.0), &x, 512);
        let b = run(&mut device(chromatic(), 10.0, 50.0, 50.0), &x, 37);
        assert_eq!(a, b);
    }

    #[test]
    fn a_silent_channel_stays_silent() {
        let x: Vec<Frame> = voice(|_| 69.3, 1.0).into_iter().map(|f| [f[0], 0.0]).collect();
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        assert!(y.iter().all(|f| f[1] == 0.0));
    }

    #[test]
    fn a_change_of_note_moves_the_target() {
        // A sung line: A sharp, then a whole tone up, B flat.
        let x = voice(|t| if t < 1.0 { 69.25 } else { 70.8 }, 2.0);
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        assert!((pitch_at(&y, 30000) - 69.0).abs() < 0.03);
        assert!((pitch_at(&y, 80000) - 71.0).abs() < 0.03);
    }

    #[test]
    fn a_held_note_moved_is_a_clean_tone_through_its_joins() {
        // A sine sharp or flat of its note, moved: every 50 ms is the sine at
        // the note, with what else there is 60 dB under it.
        for (note, cents) in [(45.0, -45.0), (57.0, 30.0), (69.0, 45.0), (81.0, 20.0), (88.0, -35.0)] {
            let hz = 440.0 * ((note - 69.0) / 12.0f64).exp2();
            let f = hz * 2f64.powf(cents / 1200.0);
            let x: Vec<Frame> = (0..(3.0 * RATE) as usize).map(|i| [0.3 * (2.0 * PI * f * i as f64 / RATE).sin(); 2]).collect();
            let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
            for start in (((0.6 * RATE) as usize)..y.len() - 2400).step_by(2400) {
                let w = |i: usize| 2.0 * PI * hz * i as f64 / RATE;
                let (mut ss, mut cc, mut sc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for i in start..start + 2400 {
                    let (s, c) = w(i).sin_cos();
                    (ss, cc, sc, ys, yc) = (ss + s * s, cc + c * c, sc + s * c, ys + y[i][0] * s, yc + y[i][0] * c);
                }
                let det = ss * cc - sc * sc;
                let (p, q) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
                let (mut e, mut r) = (0.0, 0.0);
                for i in start..start + 2400 {
                    let (s, c) = w(i).sin_cos();
                    e += y[i][0] * y[i][0];
                    r += (y[i][0] - p * s - q * c).powi(2);
                }
                assert!(10.0 * (r / e).log10() < -60.0, "{hz} Hz at {start}: {} dB", 10.0 * (r / e).log10());
            }
        }
    }

    #[test]
    fn a_slide_to_the_next_note_neither_dips_before_it_nor_overshoots() {
        // A 20 cents sharp, sliding over 60 ms at 1 s to B 20 cents sharp,
        // with the shape kept: the output is A until the slide, B after it,
        // and between them.
        let x = voice(|t| 69.2 + 2.0 * ((t - 1.0) / 0.06).clamp(0.0, 1.0), 2.5);
        let y = run(&mut device(chromatic(), 0.0, 100.0, 100.0), &x, 512);
        let l = latency(RATE);
        for ms in (500..1900).step_by(10) {
            let p = pitch_at(&y, l + ms * 48);
            let (lo, hi) = if ms < 990 { (68.95, 69.05) } else if ms > 1150 { (70.95, 71.05) } else { (68.95, 71.05) };
            assert!(p > lo && p < hi, "at {ms} ms: {p}");
        }
    }

    #[test]
    fn a_device_that_takes_over_carries_on_as_the_one_it_replaces() {
        let x = voice(|t| 66.3 + 0.4 * (2.0 * PI * 5.0 * t).sin(), 2.0);
        let whole = run(&mut device(chromatic(), 10.0, 50.0, 50.0), &x, 512);
        let mut first = device(chromatic(), 10.0, 50.0, 50.0);
        let half = 48000;
        let mut a = run(&mut first, &x[..half], 512);
        let mut second = device(chromatic(), 10.0, 50.0, 50.0);
        second.take_over(&mut first);
        a.extend(run(&mut second, &x[half..], 512));
        assert_eq!(a, whole);
    }

    #[test]
    fn after_a_corrected_note_it_goes_back_to_rest_and_the_input_as_it_came() {
        // A sharp A for a second, moved, then silence and a click: the click is
        // the input late by the latency, bit for bit, as are the frames round it.
        let mut x = voice(|_| 69.3, 1.0);
        x.extend(vec![[0.0; 2]; 48000]);
        x[72000] = [0.5, -0.25];
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        let l = latency(RATE);
        for i in 70000..x.len() - l {
            assert_eq!(y[i + l], x[i], "frame {i}");
        }
    }

    #[test]
    fn a_change_of_scale_while_playing_carries_on_with_no_gap() {
        // A C# 10 cents sharp, chromatic, then C major takes over: no frame of
        // the 130 ms after is silent, and the note goes to D.
        let x = voice(|_| 61.1, 2.5);
        let mut first = device(chromatic(), 0.0, 0.0, 0.0);
        let half = 48000;
        let mut y = run(&mut first, &x[..half], 512);
        let mut second = device(classes(0, &[0, 2, 4, 5, 7, 9, 11]), 0.0, 0.0, 0.0);
        second.take_over(&mut first);
        y.extend(run(&mut second, &x[half..], 512));
        assert!((pitch_at(&y, 30000) - 61.0).abs() < 0.03);
        let after = &y[half..half + latency(RATE)];
        let level = (after.iter().map(|f| f[0] * f[0]).sum::<f64>() / after.len() as f64).sqrt();
        assert!(level > 0.1, "{level}");
        assert!((pitch_at(&y, 100000) - 62.0).abs() < 0.03);
    }

    #[test]
    fn a_short_note_between_two_others_is_a_note_of_its_own() {
        // C, a D of 60 ms sung in tune, C, all hard: the D stays a D.
        let x = voice(|t| if (1.0..1.06).contains(&t) { 62.0 } else { 60.1 }, 2.0);
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        let l = latency(RATE);
        // A window shorter than the note, in its middle.
        let at = l + (1.03 * RATE) as usize;
        let short: Vec<Frame> = y[at - 1000..at + 2400].to_vec();
        assert!((pitch_at(&short, 1024) - 62.0).abs() < 0.1, "{}", pitch_at(&short, 1024));
        assert!((pitch_at(&y, l + (0.5 * RATE) as usize) - 60.0).abs() < 0.03);
    }

    #[test]
    fn a_note_far_from_its_target_keeps_its_vibrato() {
        // C major, a note 80 cents over D with 40 cents of vibrato, its swing
        // past 1.2 semitones from D, at the defaults: moved onto D with its
        // vibrato as it was.
        let major = classes(0, &[0, 2, 4, 5, 7, 9, 11]);
        let x = voice(|t| 62.8 + 0.4 * (2.0 * PI * 5.5 * t).sin(), 3.0);
        let y = track(&run(&mut device(major, 20.0, 100.0, 50.0), &x, 512));
        assert!((mean(&y) - 62.0).abs() < 0.05, "{}", mean(&y));
        assert!((depth(&y) - 0.4).abs() < 0.08, "{}", depth(&y));
    }

    #[test]
    fn at_a_slow_speed_it_still_lets_go_at_once_when_the_voice_stops() {
        // speed_ms 1000: a click 300 ms after the voice is the input as it came.
        let mut x = voice(|_| 69.3, 1.0);
        x.extend(vec![[0.0; 2]; 48000]);
        x[62400] = [0.5, -0.25];
        let y = run(&mut device(chromatic(), 1000.0, 0.0, 0.0), &x, 512);
        let l = latency(RATE);
        for i in 61000..x.len() - l {
            assert_eq!(y[i + l], x[i], "frame {i}");
        }
    }

    #[test]
    fn a_short_note_a_leap_away_is_tuned_as_itself() {
        // A held C with a G of 60 ms 30 cents sharp in it, hard: the G is a G.
        let x = voice(|t| if (1.0..1.06).contains(&t) { 67.3 } else { 60.1 }, 2.0);
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        let at = latency(RATE) + (1.03 * RATE) as usize;
        let short: Vec<Frame> = y[at - 1000..at + 2400].to_vec();
        assert!((pitch_at(&short, 1024) - 67.0).abs() < 0.1, "{}", pitch_at(&short, 1024));
    }

    #[test]
    fn bypassed_it_plays_its_input_at_rest_and_turned_back_on_carries_on() {
        let x = voice(|_| 69.3, 3.0);
        let l = latency(RATE);
        // Bypassed: the input as it came, late by the latency.
        let mut off = PitchCorrection::new(chromatic(), knob(0.0), knob(0.0), knob(0.0), true, RATE, 512);
        let mut y = run(&mut off, &x[..96000], 512);
        for i in l..96000 {
            assert_eq!(y[i], x[i - l], "frame {i}");
        }
        // Turned on: no gap, and on the note.
        let mut on = device(chromatic(), 0.0, 0.0, 0.0);
        on.take_over(&mut off);
        y.extend(run(&mut on, &x[96000..], 512));
        let level = |a: &[Frame]| (a.iter().map(|f| f[0] * f[0]).sum::<f64>() / a.len() as f64).sqrt();
        assert!((level(&y[96000..96000 + l]) - level(&x[..l])).abs() < 0.01);
        assert!((pitch_at(&y, 96000 + 24000) - 69.0).abs() < 0.03);
        // Bypassed again, taking over: the voice at its pitch, within half a
        // period of rest while it goes on, and back at rest at the next quiet,
        // from there the input as it came.
        let mut again = PitchCorrection::new(chromatic(), knob(0.0), knob(0.0), knob(0.0), true, RATE, 512);
        again.take_over(&mut on);
        let mut rest: Vec<Frame> = x[..24000].to_vec();
        rest.extend(vec![[0.0; 2]; 48000]);
        rest[50000] = [0.5, -0.25];
        let z = run(&mut again, &rest, 512);
        assert!((pitch_at(&z, 12000) - 69.3).abs() < 0.03);
        for i in 24000 + l + 4800..rest.len() {
            assert_eq!(z[i], rest[i - l], "frame {i}");
        }
    }

    #[test]
    fn an_octave_is_a_mishearing_only_while_it_is_brief() {
        // An octave, a twelfth or two octaves away for under 25 ms: misheard.
        assert!(misheard(12.1, 3) && misheard(11.4, 4) && misheard(19.0, 2) && misheard(24.3, 4));
        // As long as a note: a note, an octave bass line's.
        assert!(!misheard(12.1, 5) && !misheard(12.0, 21));
        // A leap of a fifth with a hop beside it agreeing is a short note; alone, a mishearing.
        assert!(!misheard(7.0, 2) && misheard(7.0, 1));
        // Near the median it is the note.
        assert!(!misheard(1.5, 1));
    }

    #[test]
    fn while_the_voice_goes_on_it_stays_within_0_6_of_a_period_of_rest() {
        // A bass at 41 Hz moved 40 cents for a while, then held in tune: where
        // the delay is left, for each length of the correction, is brought
        // back toward rest by whole periods while the note sounds.
        let period = RATE / (440.0 * ((28.0 - 69.0) / 12.0f64).exp2());
        for k in 0..8 {
            let until = 0.7 + 0.08 * k as f64;
            let x = voice(|t| if t < until { 28.4 } else { 28.0 }, until + 1.5);
            let mut d = device(chromatic(), 0.0, 100.0, 100.0);
            run(&mut d, &x, 512);
            let off = d.delay - latency(RATE) as f64;
            assert!(off.abs() <= 0.6 * period + 1.0, "after {until} s: {off} from rest, a period {period}");
        }
    }

    #[test]
    fn bypassed_in_the_middle_of_a_note_it_goes_back_by_whole_periods() {
        // A sine 40 cents sharp of 110 Hz, moved, then bypassed while it goes
        // on: every 50 ms after is the sine as it came, nothing 50 dB over the rest.
        let f = 110.0 * 2f64.powf(40.0 / 1200.0);
        let x: Vec<Frame> = (0..(3.0 * RATE) as usize).map(|i| [0.3 * (2.0 * PI * f * i as f64 / RATE).sin(); 2]).collect();
        let half = (1.37 * RATE) as usize;
        let mut on = device(chromatic(), 0.0, 0.0, 0.0);
        let mut y = run(&mut on, &x[..half], 512);
        assert!((on.delay - latency(RATE) as f64).abs() > 10.0, "the test wants the delay off rest");
        let mut off = PitchCorrection::new(chromatic(), knob(0.0), knob(0.0), knob(0.0), true, RATE, 512);
        off.take_over(&mut on);
        y.extend(run(&mut off, &x[half..], 512));
        // From the takeover on: the input is the one sine throughout.
        for start in (half..y.len() - 2400).step_by(2400) {
            let w = |i: usize| 2.0 * PI * f * i as f64 / RATE;
            let (mut ss, mut cc, mut sc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for i in start..start + 2400 {
                let (s, c) = w(i).sin_cos();
                (ss, cc, sc, ys, yc) = (ss + s * s, cc + c * c, sc + s * c, ys + y[i][0] * s, yc + y[i][0] * c);
            }
            let det = ss * cc - sc * sc;
            let (p, q) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
            let (mut e, mut r) = (0.0, 0.0);
            for i in start..start + 2400 {
                let (s, c) = w(i).sin_cos();
                e += y[i][0] * y[i][0];
                r += (y[i][0] - p * s - q * c).powi(2);
            }
            assert!(10.0 * (r / e).log10() < -50.0, "at {start}: {} dB", 10.0 * (r / e).log10());
        }
    }

    #[test]
    fn an_octave_bass_line_is_tuned_note_by_note() {
        // A short low note and a long high one an octave up, over and over,
        // the low 30 cents sharp and the high 30 flat, hard: the low one, the
        // fewer in the span, is a note and not a mishearing of the high.
        let x = voice(|t| if t % 0.24 < 0.08 { 45.3 } else { 56.7 }, 2.4);
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        let l = latency(RATE);
        for n in 3..9 {
            let low = l + ((n as f64 * 0.24 + 0.04) * RATE) as usize;
            let high = l + ((n as f64 * 0.24 + 0.16) * RATE) as usize;
            let (a, b) = (pitch_at(&y, low - 400), pitch_at(&y, high - 140));
            // Where the notes change, about 15 ms is heard as no pitch and
            // keeps the correction before it: a few cents of the short note,
            // where taken for the high one it was moved the wrong way, 60.
            assert!((a - 45.0).abs() < 0.15 && (b - 57.0).abs() < 0.05, "{n}: {a} and {b}");
        }
    }

    #[test]
    fn a_lane_is_heard_where_it_is_drawn() {
        // Speed held slow until 1.2 s, then hard: the note 40 cents sharp from
        // 1 s is barely moved just before 1.2 s, and on its note after.
        let speed = Arc::new(Envelope::steps(vec![0, (1.2 * RATE) as i64], vec![1000.0, 0.0]));
        let mut d = PitchCorrection::new(chromatic(), Knob::new(Param::new(1000.0, Some(&speed)), 0), knob(0.0), knob(0.0), false, RATE, 512);
        let x = voice(|_| 69.4, 2.0);
        let mut x: Vec<Frame> = x.into_iter().enumerate().map(|(i, f)| if i < RATE as usize { [0.0; 2] } else { f }).collect();
        for (b, chunk) in x.chunks_mut(512).enumerate() {
            d.process(chunk, Clock { frame: (b * 512) as i64, step: 1, total: 1 << 40 });
        }
        let l = latency(RATE);
        let before = pitch_at(&x, l + (1.15 * RATE) as usize);
        let after = pitch_at(&x, l + (1.3 * RATE) as usize);
        assert!(before > 69.3, "{before}");
        assert!((after - 69.0).abs() < 0.03, "{after}");
    }

    #[test]
    fn it_goes_back_to_rest_only_when_all_it_would_play_is_quiet() {
        // A corrected note, a gap of 10 ms, then a sound under the gate as the
        // analysis hears it (the channels opposed) but not as heard: no going
        // back under it, so the gap's edges are the only joins.
        let mut d = device(chromatic(), 0.0, 0.0, 0.0);
        let note = voice(|_| 57.4, 1.0);
        run(&mut d, &note, 512);
        let off = d.delay - latency(RATE) as f64;
        assert!(off.abs() > 10.0, "the test wants the delay off rest: {off}");
        let mut x = vec![[0.0; 2]; 480];
        x.extend((0..48000).map(|i| {
            let v = 0.1 * (2.0 * PI * 3000.0 * i as f64 / RATE).sin();
            [v, -v]
        }));
        run(&mut d, &x, 512);
        let off = d.delay - latency(RATE) as f64;
        assert!(off.abs() > 10.0, "went back to rest under a sound");
        assert!(!d.hushed(off));
        // Silence long enough: back to rest.
        run(&mut d, &vec![[0.0; 2]; 24000], 512);
        assert_eq!(d.delay, latency(RATE) as f64);
    }

    #[test]
    fn a_join_found_coarse_then_fine_is_the_best_frame_by_frame() {
        // The search at the analysis rate, then up to the peak at the song's,
        // finds the lag the whole search frame by frame finds, at 41, 82 and
        // 165 Hz, where the reach is wider than the analysis rate's step.
        for note in [28.4, 40.4, 52.4] {
            let x = voice(|_| note, 1.0);
            let mut d = device(chromatic(), 100.0, 100.0, 100.0);
            run(&mut d, &x, 512);
            let period = d.track.period;
            let span = period.round() as usize;
            let reach = (0.05 * period).round() as i64;
            assert!(reach > 2 * d.factor as i64);
            let from = (d.frames - 1).wrapping_sub(d.delay.round() as usize);
            let score = |j: i64| {
                let to = from.wrapping_add_signed(j as isize);
                let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
                for k in 0..span {
                    let (a, b) = (d.mid(from + k), d.mid(to.wrapping_add(k)));
                    (ab, aa, bb) = (ab + a * b, aa + a * a, bb + b * b);
                }
                ab / (aa * bb).sqrt()
            };
            let centre = period.round() as i64;
            let best = (centre - reach..=centre + reach).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap();
            let found = d.jump(d.delay, period, period, span);
            assert!((found - best as f64).abs() < 1.0, "{note}: {found} against {best}");
        }
    }

    #[test]
    fn a_new_note_joins_only_by_its_own_period() {
        // A corrected note, then a noise floor at -40 dBFS, unvoiced but not
        // quiet enough to go back to rest: the old note's period is let go,
        // and nothing joins until the next note has one of its own.
        let mut d = device(chromatic(), 0.0, 0.0, 0.0);
        run(&mut d, &voice(|_| 57.4, 1.0), 512);
        assert!(d.track.period > 0.0);
        let mut seed = 1u64;
        let noise: Vec<Frame> = (0..9600)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let v = 0.017 * ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5);
                [v, v]
            })
            .collect();
        run(&mut d, &noise, 512);
        assert!(!d.track.voiced);
        assert_eq!(d.track.period, 0.0);
    }

    #[test]
    fn turned_back_on_in_a_note_it_comes_in_at_its_speed() {
        // Bypassed on a note 40 cents sharp, then on at a speed of 500 ms:
        // 50 ms on it has moved only a little of the way.
        let x = voice(|_| 69.4, 3.0);
        let mut off = PitchCorrection::new(chromatic(), knob(500.0), knob(100.0), knob(100.0), true, RATE, 512);
        let mut y = run(&mut off, &x[..48000], 512);
        let mut on = device(chromatic(), 500.0, 100.0, 100.0);
        on.take_over(&mut off);
        y.extend(run(&mut on, &x[48000..], 512));
        // Its output is the new one's from the switch on.
        let soon = pitch_at(&y, 48000 + 2400);
        assert!(soon > 69.3, "{soon}");
        assert!((pitch_at(&y, 48000 + 86400) - 69.0).abs() < 0.05);
    }

    #[test]
    fn a_semitone_step_sung_a_little_off_is_the_next_note() {
        // C, then C# sung 30 cents flat, hard: the C# is a C#.
        let x = voice(|t| if t < 1.0 { 60.0 } else { 60.7 }, 2.0);
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        assert!((pitch_at(&y, latency(RATE) + (1.5 * RATE) as usize) - 61.0).abs() < 0.03);
        // And down: C#, then C sung 30 cents sharp.
        let x = voice(|t| if t < 1.0 { 61.0 } else { 60.3 }, 2.0);
        let y = run(&mut device(chromatic(), 0.0, 0.0, 0.0), &x, 512);
        assert!((pitch_at(&y, latency(RATE) + (1.5 * RATE) as usize) - 60.0).abs() < 0.03);
    }

    #[test]
    fn at_another_rate_it_starts_afresh() {
        let mut old = device(chromatic(), 0.0, 0.0, 0.0);
        run(&mut old, &voice(|_| 57.4, 1.0), 512);
        let mut new = PitchCorrection::new(chromatic(), knob(0.0), knob(0.0), knob(0.0), false, 2.0 * RATE, 512);
        let ring = new.ring.len();
        new.take_over(&mut old);
        assert_eq!((new.ring.len(), new.frames, new.delay), (ring, 0, latency(2.0 * RATE) as f64));
    }
}
