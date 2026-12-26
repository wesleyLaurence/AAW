//! The exciter: harmonics of a band of the signal, added to the signal.
//!
//! The band is what lies above `frequency_hz`, through a Butterworth
//! highpass of 24 dB per octave, or with `band: below` what lies under it,
//! through the lowpass. A pair of allpass chains a quarter turn apart
//! (Niemitalo's, within a degree from 25 Hz to the top) make it an analytic
//! signal, a point going round whose distance from the middle is the band's
//! level and whose angle is its phase. Its harmonics are that angle
//! multiplied, at that level: the 2nd to the 8th, each as loud against the
//! band as a curve driven by `drive_db` makes it from a sine, so a low drive
//! is nearly the 2nd alone and a high one a full series. `harmonics` picks
//! the curve's: even (a rectifier's, `sqrt(1 + (g x)^2) / g`), odd (`tanh`'s,
//! `tanh(g x) / tanh(g)`) or both added.
//!
//! Made so, the harmonics are a fixed share of the band whatever its level,
//! and none of what a curve also makes is there: no fundamental to turn the
//! band itself up or down, no offset, no difference tones under the notes.
//! A highpass at `frequency_hz` after them keeps what is added above it, so
//! that under `band: below` the low notes' upper harmonics are added over
//! them, heard as the note on a speaker that does not play it.
//!
//! The multiplied angle runs at four times the song's rate, the analytic
//! signal brought up by the clipper's interpolation kernel and the harmonics
//! brought back through its decimation lowpass, so that those of a high band
//! over half the rate fold back little; the exciter is `LATENCY` frames late
//! and the dry signal is delayed as far. `mix_percent` scales what is added:
//! the output is the dry signal and the harmonics times the mix.

use crate::biquad::{butter, Cascade};
use crate::clipper::{kernels, HALF};
use crate::envelope::Knob;
use crate::{Clock, Frame};
use aaw_model::{ExciterBand, ExciterHarmonics};
use std::f64::consts::PI;

/// Frames by which an exciter delays its input: the kernels reach `HALF`
/// frames ahead, once up and once down.
pub const LATENCY: usize = 2 * HALF;

/// How many times the song's rate the harmonics are made at.
const FACTOR: usize = 4;

/// The highest harmonic made.
const TOP: usize = 8;

/// The drive's range in dB, and the steps of the table of each drive's
/// harmonics.
pub const DRIVE_MAX: f64 = 24.0;
const STEP_DB: f64 = 0.25;

/// The allpass coefficients of the two chains (Olli Niemitalo's), each a
/// section `(a^2 - z^-2) / (1 - a^2 z^-2)`; the first chain is a frame later.
const FIRST: [f64; 4] = [0.6923878, 0.9360654322959, 0.9882295226860, 0.9987488452737];
const SECOND: [f64; 4] = [0.4021921162426, 0.8561710882420, 0.9722909545651, 0.9952884791278];

/// One chain of allpass sections in `z^-2`, for one channel: each section's
/// last two inputs and outputs.
#[derive(Clone, Copy, Debug, Default)]
struct Chain {
    x: [[f64; 2]; 4],
    y: [[f64; 2]; 4],
}

impl Chain {
    #[inline]
    fn tick(&mut self, coefficients: &[f64; 4], mut v: f64) -> f64 {
        for (i, a) in coefficients.iter().enumerate() {
            let a2 = a * a;
            let (x, y) = (&mut self.x[i], &mut self.y[i]);
            let out = a2 * (v + y[1]) - x[1];
            (x[1], x[0]) = (x[0], v);
            (y[1], y[0]) = (y[0], out);
            v = out;
        }
        v
    }
}

/// The two chains of a channel and the first's frame of delay.
#[derive(Clone, Copy, Debug, Default)]
struct Hilbert {
    first: Chain,
    second: Chain,
    late: f64,
}

impl Hilbert {
    /// The analytic signal of `x`: its real part and the quarter turn.
    #[inline]
    fn tick(&mut self, x: f64) -> [f64; 2] {
        let re = self.late;
        self.late = self.first.tick(&FIRST, x);
        [re, self.second.tick(&SECOND, x)]
    }
}

/// The 2nd to the `TOP`th harmonic of the curve `harmonics` names, driven by
/// `drive_db`, of a cosine at full scale: each the share of the band it is.
pub fn weights(harmonics: ExciterHarmonics, drive_db: f64) -> [f64; TOP - 1] {
    let g = 10f64.powf(drive_db / 20.0);
    let even = |x: f64| (1.0 + (g * x) * (g * x)).sqrt() / g;
    let odd = |x: f64| (g * x).tanh() / g.tanh();
    let curve = |x: f64| match harmonics {
        ExciterHarmonics::Even => even(x),
        ExciterHarmonics::Odd => odd(x),
        ExciterHarmonics::Both => even(x) + odd(x),
    };
    const POINTS: usize = 1024;
    let mut w = [0.0; TOP - 1];
    for i in 0..POINTS {
        let t = 2.0 * PI * (i as f64 + 0.5) / POINTS as f64;
        let y = curve(t.cos());
        for (k, wk) in w.iter_mut().enumerate() {
            *wk += y * ((k + 2) as f64 * t).cos();
        }
    }
    w.map(|wk| wk * 2.0 / POINTS as f64)
}

/// A frame of the analytic signal, both channels, and the drive it came
/// with.
#[derive(Clone, Copy, Debug)]
struct Held {
    z: [[f64; 2]; 2],
    drive: f64,
}

#[derive(Clone, Debug)]
pub struct Exciter {
    /// The highpass or the lowpass that takes the band.
    source: Cascade,
    hilbert: [Hilbert; 2],
    /// Each drive's harmonics, at `STEP_DB` from 0.
    table: Vec<[f64; TOP - 1]>,
    /// The interpolation kernel's phases after the first.
    up: Vec<f64>,
    /// The decimation kernel.
    down: Vec<f64>,
    /// The last frames of the analytic signal: a ring.
    input: Vec<Held>,
    /// The harmonics at the oversampled rate: a ring.
    over: Vec<Frame>,
    /// The last frames as they came in, for the dry signal: a ring.
    dry: Vec<Frame>,
    /// Frames taken in.
    frames: usize,
    /// The highpass on the harmonics.
    after: Cascade,
    pub drive: Knob,
    pub mix: Knob,
    values: [Vec<f64>; 2],
    added: Vec<Frame>,
}

impl Exciter {
    pub fn new(band: ExciterBand, frequency_hz: f64, harmonics: ExciterHarmonics, drive: Knob, mix: Knob, rate: f64, max_block: usize) -> Exciter {
        let (up, down) = kernels(FACTOR);
        let steps = (DRIVE_MAX / STEP_DB).round() as usize;
        // Under half the rate: a band over it is empty, and so is what it adds.
        let hz = frequency_hz.min(0.45 * rate);
        Exciter {
            source: Cascade::new(butter(4, hz, band == ExciterBand::Above, rate)),
            hilbert: [Hilbert::default(); 2],
            table: (0..=steps).map(|i| weights(harmonics, i as f64 * STEP_DB)).collect(),
            up,
            down,
            input: vec![Held { z: [[0.0; 2]; 2], drive: 0.0 }; (2 * HALF + 1).next_power_of_two()],
            over: vec![[0.0; 2]; (2 * HALF * FACTOR + FACTOR).next_power_of_two()],
            dry: vec![[0.0; 2]; (LATENCY + 1).next_power_of_two()],
            frames: 0,
            after: Cascade::new(butter(4, hz, true, rate)),
            drive,
            mix,
            values: [0; 2].map(|_| vec![0.0; max_block]),
            added: vec![[0.0; 2]; max_block],
        }
    }

    /// The harmonics' shares at a drive, between the table's steps.
    #[inline]
    fn shares(&self, drive_db: f64) -> [f64; TOP - 1] {
        let at = (drive_db.clamp(0.0, DRIVE_MAX) / STEP_DB).min((self.table.len() - 1) as f64);
        let i = (at.floor() as usize).min(self.table.len() - 2);
        let t = at - i as f64;
        let (a, b) = (&self.table[i], &self.table[i + 1]);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    }

    /// Takes a frame of the band in and gives the harmonics of the frame
    /// `LATENCY` before it.
    #[inline]
    fn tick(&mut self, band: Frame, drive: f64) -> Frame {
        let n = self.frames;
        let (im, om) = (self.input.len() - 1, self.over.len() - 1);
        let z = [self.hilbert[0].tick(band[0]), self.hilbert[1].tick(band[1])];
        self.input[n & im] = Held { z, drive };
        self.frames = n.wrapping_add(1);
        // The analytic signal between the samples, as it was `HALF` frames ago.
        let middle = self.input[n.wrapping_sub(HALF) & im];
        let shares = self.shares(middle.drive);
        let first = n.wrapping_sub(2 * HALF - 1);
        let base = n.wrapping_mul(FACTOR);
        for phase in 0..FACTOR {
            let mut u = middle.z;
            if phase > 0 {
                u = [[0.0; 2]; 2];
                let taps = &self.up[(phase - 1) * 2 * HALF..phase * 2 * HALF];
                for (i, tap) in taps.iter().enumerate() {
                    let x = self.input[first.wrapping_add(i) & im].z;
                    for c in 0..2 {
                        u[c][0] += x[c][0] * tap;
                        u[c][1] += x[c][1] * tap;
                    }
                }
            }
            let mut y = [0.0; 2];
            for c in 0..2 {
                let [re, im] = u[c];
                let level = re.hypot(im);
                if level < 1e-30 {
                    continue;
                }
                // The angle multiplied: the unit point raised to each power.
                let (cr, ci) = (re / level, im / level);
                let (mut pr, mut pi) = (cr, ci);
                let mut sum = 0.0;
                for share in shares {
                    (pr, pi) = (pr * cr - pi * ci, pr * ci + pi * cr);
                    sum += share * pr;
                }
                y[c] = level * sum;
            }
            self.over[base.wrapping_add(phase) & om] = y;
        }
        // Brought back under half the song's rate, for the frame another
        // `HALF` back.
        let oldest = base.wrapping_sub(2 * HALF * FACTOR);
        let mut y = [0.0; 2];
        for (i, tap) in self.down.iter().enumerate() {
            let x = self.over[oldest.wrapping_add(i) & om];
            y[0] += x[0] * tap;
            y[1] += x[1] * tap;
        }
        y
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        // Taken out while the frames go through, and put back: no allocation.
        let mut values = std::mem::take(&mut self.values);
        let [drives, mixes] = &mut values;
        self.drive.fill(clock.frame, clock.step, &mut drives[..n]);
        self.mix.fill(clock.frame, clock.step, &mut mixes[..n]);
        let dm = self.dry.len() - 1;
        for i in 0..n {
            let band = self.source.tick(x[i]);
            self.added[i] = self.tick(band, drives[i]);
            // `tick` has counted this frame in.
            let at = self.frames.wrapping_sub(1);
            self.dry[at & dm] = x[i];
            x[i] = self.dry[at.wrapping_sub(LATENCY) & dm];
        }
        self.after.process(&mut self.added[..n]);
        for i in 0..n {
            let mix = mixes[i] / 100.0;
            if mix != 0.0 {
                x[i] = [x[i][0] + self.added[i][0] * mix, x[i][1] + self.added[i][1] * mix];
            }
        }
        self.values = values;
    }

    /// Continues from `old`, which has the same band, frequency and
    /// harmonics: its filters and rings carry on and the knobs glide.
    pub fn take_over(&mut self, old: &mut Exciter) {
        self.source.take_over(&old.source);
        self.after.take_over(&old.after);
        self.hilbert = old.hilbert;
        std::mem::swap(&mut self.input, &mut old.input);
        std::mem::swap(&mut self.over, &mut old.over);
        std::mem::swap(&mut self.dry, &mut old.dry);
        self.frames = old.frames;
        self.drive.take_over(&old.drive);
        self.mix.take_over(&old.mix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Param;
    use ExciterBand::{Above, Below};
    use ExciterHarmonics::{Both, Even, Odd};

    const RATE: f64 = 48000.0;

    fn clock() -> Clock {
        Clock { frame: 0, step: 1, total: 1 << 40 }
    }

    fn exciter(band: ExciterBand, hz: f64, harmonics: ExciterHarmonics, drive: f64, mix: f64) -> Exciter {
        let knob = |v: f64| Knob::new(Param::fixed(v), 240);
        Exciter::new(band, hz, harmonics, knob(drive), knob(mix), RATE, 4096)
    }

    fn sine(hz: f64, level: f64, frames: usize) -> Vec<Frame> {
        (0..frames).map(|i| [level * (2.0 * PI * hz * i as f64 / RATE).sin(); 2]).collect()
    }

    fn run(e: &mut Exciter, x: &[Frame]) -> Vec<Frame> {
        let mut y = x.to_vec();
        for block in y.chunks_mut(512) {
            e.process(block, clock());
        }
        y
    }

    /// The amplitude of `hz` in the left channel of `y` from `from` on, by
    /// correlation with a sine and a cosine over whole cycles.
    fn amplitude_at(y: &[Frame], hz: f64, from: usize) -> f64 {
        let cycles = ((y.len() - from) as f64 * hz / RATE).floor();
        let n = (cycles * RATE / hz).round() as usize;
        let (mut s, mut c) = (0.0, 0.0);
        for (i, f) in y[from..from + n].iter().enumerate() {
            let t = 2.0 * PI * hz * i as f64 / RATE;
            s += f[0] * t.sin();
            c += f[0] * t.cos();
        }
        2.0 * s.hypot(c) / n as f64
    }

    fn db(x: f64) -> f64 {
        20.0 * x.max(1e-12).log10()
    }

    #[test]
    fn the_two_chains_are_a_quarter_turn_apart_across_the_band() {
        for hz in [30.0, 100.0, 1000.0, 5000.0, 15000.0, 20000.0] {
            let mut h = Hilbert::default();
            let frames = 48000;
            let (mut cross, mut re2, mut im2) = (0.0, 0.0, 0.0);
            for i in 0..frames {
                let [re, im] = h.tick((2.0 * PI * hz * i as f64 / RATE).sin());
                if i >= frames / 2 {
                    cross += re * im;
                    re2 += re * re;
                    im2 += im * im;
                }
            }
            // Uncorrelated and as loud: a quarter turn apart.
            let angle = (cross / (re2 * im2).sqrt()).acos().to_degrees();
            assert!((angle - 90.0).abs() < 1.0, "{hz} Hz: {angle} degrees");
            assert!((re2 / im2 - 1.0).abs() < 0.01, "{hz} Hz: {}", re2 / im2);
        }
    }

    #[test]
    fn a_sine_gets_the_curves_harmonics_and_keeps_its_own_level() {
        let frames = 48000;
        for (harmonics, drive) in [(Even, 6.0), (Odd, 12.0), (Both, 24.0)] {
            let w = weights(harmonics, drive);
            let mut e = exciter(Above, 1000.0, harmonics, drive, 100.0);
            let y = run(&mut e, &sine(3000.0, 0.25, frames));
            let from = 12000;
            // The fundamental is the input's, through the delay alone.
            let fundamental = amplitude_at(&y, 3000.0, from);
            assert!((db(fundamental) - db(0.25)).abs() < 0.05, "{harmonics:?}: {}", db(fundamental));
            // Each harmonic under the top is the curve's share of the band's
            // level, whatever the level.
            // The 7th, 21 kHz, is where the decimation lowpass begins to bend.
            for k in 2..=6usize {
                let got = amplitude_at(&y, 3000.0 * k as f64, from);
                let want = w[k - 2].abs() * 0.25;
                if want > 1e-4 {
                    assert!((db(got) - db(want)).abs() < 0.5, "{harmonics:?} {k}: {} vs {}", db(got), db(want));
                } else {
                    assert!(got < 1e-4 + 0.02 * want.max(1e-4), "{harmonics:?} {k}: {got}");
                }
            }
        }
    }

    #[test]
    fn the_harmonics_are_a_share_of_the_band_whatever_its_level() {
        let share = |level: f64| {
            let mut e = exciter(Above, 1000.0, Both, 12.0, 100.0);
            let y = run(&mut e, &sine(2000.0, level, 24000));
            amplitude_at(&y, 4000.0, 8000) / level
        };
        let (loud, quiet) = (share(0.5), share(0.005));
        assert!((db(loud) - db(quiet)).abs() < 0.1, "{} vs {}", db(loud), db(quiet));
    }

    #[test]
    fn nothing_is_added_under_the_frequency_nor_from_under_it() {
        // Two notes above the frequency add no difference tone under it.
        let frames = 48000;
        let x: Vec<Frame> = sine(3000.0, 0.2, frames).iter().zip(sine(3500.0, 0.2, frames)).map(|(a, b)| [a[0] + b[0]; 2]).collect();
        let mut e = exciter(Above, 2000.0, Both, 24.0, 100.0);
        let y = run(&mut e, &x);
        let late = |hz: f64| amplitude_at(&y, hz, 12000);
        assert!(db(late(500.0)) < -80.0, "{}", db(late(500.0)));
        assert!(db(late(6500.0)) > -30.0, "{}", db(late(6500.0)));
        // A note under the frequency is passed as it is, with nothing added.
        let mut e = exciter(Above, 2000.0, Both, 24.0, 100.0);
        let low = sine(200.0, 0.5, frames);
        let y = run(&mut e, &low);
        for (i, f) in y.iter().enumerate().skip(12000) {
            let d = f[0] - low[i - LATENCY][0];
            assert!(d.abs() < 1e-3, "{i}: {d}");
        }
    }

    #[test]
    fn below_a_bass_is_heard_by_its_upper_harmonics() {
        let frames = 96000;
        let mut e = exciter(Below, 120.0, Both, 12.0, 100.0);
        let y = run(&mut e, &sine(50.0, 0.5, frames));
        let at = |hz: f64| amplitude_at(&y, hz, 48000);
        // The fundamental is the input's and the harmonics over the
        // frequency are there; the octave, under it, is partly taken.
        assert!((db(at(50.0)) - db(0.5)).abs() < 0.05, "{}", db(at(50.0)));
        let w = weights(Both, 12.0);
        for k in [3usize, 4, 5] {
            assert!(db(at(50.0 * k as f64)) > db(w[k - 2].abs() * 0.5) - 3.0, "{k}: {}", db(at(50.0 * k as f64)));
        }
        assert!(db(at(100.0)) < db(w[0].abs() * 0.5) - 4.0, "{}", db(at(100.0)));
    }

    #[test]
    fn at_mix_0_it_is_the_input_late_by_its_latency_and_silence_stays_silent() {
        let x = sine(5000.0, 0.7, 6000);
        let mut e = exciter(Above, 3000.0, Both, 24.0, 0.0);
        let y = run(&mut e, &x);
        for i in 0..x.len() {
            let want = if i >= LATENCY { x[i - LATENCY] } else { [0.0; 2] };
            assert_eq!(y[i], want, "{i}");
        }
        let mut e = exciter(Below, 100.0, Both, 24.0, 100.0);
        assert!(run(&mut e, &vec![[0.0; 2]; 4000]).iter().all(|f| *f == [0.0; 2]));
    }

    #[test]
    fn the_output_does_not_depend_on_blocks_and_the_channels_are_their_own() {
        let frames = 9000;
        let x: Vec<Frame> = (0..frames)
            .map(|i| {
                let t = i as f64 / RATE;
                [0.4 * (2.0 * PI * 4100.0 * t).sin(), 0.3 * (2.0 * PI * 7300.0 * t).sin()]
            })
            .collect();
        let whole = run(&mut exciter(Above, 3000.0, Both, 12.0, 60.0), &x);
        let mut cut = x.clone();
        let mut e = exciter(Above, 3000.0, Both, 12.0, 60.0);
        let mut at = 0;
        for size in [1usize, 7, 300, 4096, 13].iter().cycle() {
            if at >= frames {
                break;
            }
            let end = (at + size).min(frames);
            e.process(&mut cut[at..end], Clock { frame: at as i64, step: 1, total: 1 << 40 });
            at = end;
        }
        assert_eq!(whole, cut);
        // The left's harmonics are the left's own: a silent right stays so.
        let left: Vec<Frame> = x.iter().map(|f| [f[0], 0.0]).collect();
        let y = run(&mut exciter(Above, 3000.0, Both, 12.0, 60.0), &left);
        assert!(y.iter().all(|f| f[1] == 0.0));
        assert!(db(amplitude_at(&y, 8200.0, 3000)) > -40.0);
    }

    #[test]
    fn oversampled_a_high_band_folds_back_little() {
        // The 3rd of 11 kHz is 33 kHz, over half the rate: made at the song's
        // rate it would fold to 15 kHz.
        let mut e = exciter(Above, 6000.0, Odd, 24.0, 100.0);
        let y = run(&mut e, &sine(11000.0, 0.5, 48000));
        let folded = amplitude_at(&y, 15000.0, 12000);
        let made = weights(Odd, 24.0)[1].abs() * 0.5;
        assert!(db(folded) < db(made) - 50.0, "{} vs {}", db(folded), db(made));
    }

    #[test]
    fn a_drive_lane_glides_the_harmonics() {
        let w = |d: f64| weights(Both, d);
        // Each share grows or holds with the drive, and the table between its
        // steps is close to the curve.
        let mut e = exciter(Above, 1000.0, Both, 0.0, 100.0);
        for d in [0.1, 3.3, 11.9, 23.95] {
            let s = e.shares(d);
            for k in 0..TOP - 1 {
                assert!((s[k] - w(d)[k]).abs() < 2e-3, "{d} {k}: {} vs {}", s[k], w(d)[k]);
            }
        }
        assert!(w(24.0)[1].abs() > w(0.0)[1].abs());
        let y = run(&mut e, &sine(3000.0, 0.25, 4800));
        assert!(y.iter().all(|f| f[0].is_finite()));
    }
}
