//! The amp: the signal driven by `gain_db` through a voicing's gain stages,
//! its tone knobs, a speaker cabinet, trimmed by `output_db` and mixed under
//! the dry signal.
//!
//! Each gain stage is a valve's curve, `tanh` moved off its middle so that
//! one side bends sooner than the other, which adds even harmonics with the
//! odd; scaled so that a small signal passes at its own level and the
//! harder side tops out at full scale. A stage turns the signal over, as a
//! valve does, so the next bends it the other way round; an odd count is
//! turned back at the end. Between the stages a coupling highpass takes the
//! offset the curve makes and a lowpass softens the top, as the voicing
//! has them.
//!
//! The stages run at four times the song's rate, eight for the lead's, the
//! input brought up by the clipper's interpolation kernel and the output
//! brought back through its decimation lowpass, so that the harmonics over
//! half the rate fold back little; the amp is `LATENCY` frames late, and the
//! dry signal it mixes under is delayed as far. The tone knobs, the voicing's own tone
//! and the cabinet are equalizer bands at the song's rate after that: the
//! knobs as lanes through a state-variable filter, a bell or a shelf at 0
//! dB passing the signal as it is.
//!
//! With `clean_below_hz`, a Linkwitz-Riley crossover of 24 dB per octave
//! keeps the amp above it and the dry signal below; the mix blends above the
//! crossover only. The amp's highpasses turn its low end round, so the dry
//! signal is first turned as far near the crossover, through up to two
//! first-order allpasses and a polarity fitted to the amp's own filters when
//! it is made, and the halves sum flat. Mixed straight under the amp
//! instead, the dry signal meets the low notes turned round and partly
//! cancels them.

use crate::biquad::Cascade;
use crate::clipper::{kernels, HALF};
use crate::envelope::{Knob, Param};
use crate::svf::{Shape, Svf};
use crate::utility::linkwitz_riley;
use crate::{Clock, Frame};
use aaw_model::{AmpCabinet, AmpVoicing, BandShape};
use realfft::num_complex::Complex64;
use std::f64::consts::PI;


/// Frames by which an amp delays its input: the kernels reach `HALF`
/// frames ahead, once up and once down.
pub const LATENCY: usize = 2 * HALF;

#[inline]
fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// One gain stage of a voicing: the gain into it in dB, its curve's offset,
/// and the coupling highpass and the lowpass after it in Hz.
#[derive(Clone, Copy, Debug)]
struct StageSpec {
    gain_db: f64,
    bias: f64,
    highpass_hz: f64,
    lowpass_hz: f64,
}

const fn stage(gain_db: f64, bias: f64, highpass_hz: f64, lowpass_hz: f64) -> StageSpec {
    StageSpec { gain_db, bias, highpass_hz, lowpass_hz }
}

const CLEAN: &[StageSpec] = &[stage(0.0, 0.1, 20.0, 14000.0)];
const CRUNCH: &[StageSpec] = &[stage(0.0, 0.15, 60.0, 14000.0), stage(12.0, 0.2, 20.0, 10000.0)];
const LEAD: &[StageSpec] = &[stage(6.0, 0.15, 150.0, 14000.0), stage(18.0, 0.2, 80.0, 9000.0), stage(12.0, 0.2, 20.0, 7500.0)];
const BASS: &[StageSpec] = &[stage(0.0, 0.25, 15.0, 10000.0)];

/// A band: its shape, frequency, gain, q and sections.
type Band = (BandShape, f64, f64, f64, usize);

/// A voicing: the highpass before the stages, the stages, where the bass,
/// middle and treble knobs turn, and its own tone with them at 0.
struct Voice {
    /// How many times the song's rate its stages run at.
    factor: usize,
    input_hz: f64,
    stages: &'static [StageSpec],
    knobs: [f64; 3],
    tone: &'static [Band],
}

fn voice(voicing: AmpVoicing) -> Voice {
    use BandShape::*;
    match voicing {
        AmpVoicing::Clean => Voice {
            factor: 4,
            input_hz: 30.0,
            stages: CLEAN,
            knobs: [100.0, 500.0, 2500.0],
            tone: &[(Bell, 500.0, -3.0, 0.8, 1), (HighShelf, 3000.0, 2.0, 0.71, 1)],
        },
        AmpVoicing::Crunch => Voice {
            factor: 4,
            input_hz: 60.0,
            stages: CRUNCH,
            knobs: [100.0, 700.0, 2500.0],
            tone: &[(Bell, 800.0, 2.0, 0.8, 1)],
        },
        // Three stages bend hard enough that four times folds back too much
        // of a high note: about -37 dB of it at 4 kHz, and -59 at eight.
        AmpVoicing::Lead => Voice {
            factor: 8,
            input_hz: 100.0,
            stages: LEAD,
            knobs: [100.0, 650.0, 2500.0],
            tone: &[(LowShelf, 120.0, 2.0, 0.71, 1), (Bell, 650.0, -4.0, 0.7, 1), (HighShelf, 3000.0, 2.0, 0.71, 1)],
        },
        AmpVoicing::Bass => Voice {
            factor: 4,
            input_hz: 25.0,
            stages: BASS,
            knobs: [80.0, 600.0, 2000.0],
            tone: &[(LowShelf, 80.0, 2.0, 0.71, 1), (Bell, 500.0, -2.0, 0.8, 1)],
        },
    }
}

/// A cabinet's bands: a resonant highpass under the speaker's resonance, the
/// bump and the dip of its box, the cone's presence peak and a 24 dB/octave
/// lowpass over it; and the gain in dB after them that brings its loudest
/// frequency to 0 dB, so that a cabinet turns nothing up.
fn cabinet(cabinet: AmpCabinet) -> (&'static [Band], f64) {
    use BandShape::*;
    let bands: &'static [Band] = match cabinet {
        AmpCabinet::OneByTwelve => &[
            (Highpass, 90.0, 0.0, 1.0, 1),
            (Bell, 400.0, -2.0, 1.0, 1),
            (Bell, 2000.0, 3.0, 1.2, 1),
            (Lowpass, 5500.0, 0.0, 0.71, 2),
        ],
        AmpCabinet::TwoByTwelve => &[
            (Highpass, 80.0, 0.0, 1.1, 1),
            (Bell, 130.0, 2.0, 1.2, 1),
            (Bell, 500.0, -2.0, 1.0, 1),
            (Bell, 2500.0, 3.0, 1.4, 1),
            (Lowpass, 5000.0, 0.0, 0.8, 2),
        ],
        AmpCabinet::FourByTwelve => &[
            (Highpass, 75.0, 0.0, 1.0, 1),
            (Bell, 110.0, 2.0, 1.2, 1),
            (Bell, 450.0, -3.0, 1.0, 1),
            (Bell, 2800.0, 4.0, 1.5, 1),
            (Lowpass, 4800.0, 0.0, 0.9, 2),
        ],
        AmpCabinet::EightByTen => &[
            (Highpass, 45.0, 0.0, 1.2, 1),
            (Bell, 80.0, 2.0, 1.0, 1),
            (Bell, 400.0, -2.0, 0.9, 1),
            (Bell, 1800.0, 2.0, 1.2, 1),
            (Lowpass, 3800.0, 0.0, 0.8, 2),
        ],
        AmpCabinet::None | AmpCabinet::Matched => &[],
    };
    let trim = match cabinet {
        AmpCabinet::OneByTwelve => -2.93,
        AmpCabinet::TwoByTwelve => -3.51,
        AmpCabinet::FourByTwelve => -5.27,
        AmpCabinet::EightByTen => -3.84,
        AmpCabinet::None | AmpCabinet::Matched => 0.0,
    };
    (bands, trim)
}

/// A one-pole filter per channel: a lowpass, or a highpass as the input
/// less its lowpass.
#[derive(Clone, Copy, Debug)]
struct Pole {
    /// The lowpass's feedback, `exp(-2π f / rate)`.
    a: f64,
    state: [f64; 2],
}

impl Pole {
    fn new(hz: f64, rate: f64) -> Pole {
        Pole { a: (-2.0 * PI * hz / rate).exp(), state: [0.0; 2] }
    }

    #[inline]
    fn lowpass(&mut self, c: usize, x: f64) -> f64 {
        self.state[c] = x + self.a * (self.state[c] - x);
        self.state[c]
    }

    #[inline]
    fn highpass(&mut self, c: usize, x: f64) -> f64 {
        x - self.lowpass(c, x)
    }
}

/// A first-order allpass per channel, `(c + z⁻¹) / (1 + c z⁻¹)`.
#[derive(Clone, Copy, Debug)]
struct Allpass {
    c: f64,
    x1: [f64; 2],
    y1: [f64; 2],
}

impl Allpass {
    /// The allpass whose phase is a quarter turn back at `hz`.
    fn at(hz: f64, rate: f64) -> Allpass {
        let t = (PI * hz / rate).tan();
        Allpass { c: (t - 1.0) / (t + 1.0), x1: [0.0; 2], y1: [0.0; 2] }
    }

    fn response(&self, w: f64) -> Complex64 {
        let z1 = Complex64::from_polar(1.0, -w);
        (self.c + z1) / (1.0 + z1 * self.c)
    }

    #[inline]
    fn tick(&mut self, ch: usize, x: f64) -> f64 {
        let y = self.c * x + self.x1[ch] - self.c * self.y1[ch];
        self.x1[ch] = x;
        self.y1[ch] = y;
        y
    }
}

/// What turns the dry signal as the amp turns its low end near a crossover
/// at `hz`: none, one first-order allpass with the polarity flipped, or two,
/// those of 96 corners from 5 Hz to four times the crossover that come
/// nearest the amp's phase `turn(f)` over two octaves either side, each
/// frequency counted by how much both halves of the crossover play it.
/// These are the turns of a highpass's lead, of no order, the second or the
/// fourth: each ends in phase high up, where the dry signal is blended with
/// the amp as it is, so a mix under 100 leaves the top alone.
fn aligned(hz: f64, rate: f64, mut turn: impl FnMut(f64) -> Complex64) -> (f64, Vec<Allpass>) {
    let points: Vec<(f64, f64, Complex64)> = (-16..=16)
        .map(|k| {
            let f = hz * 2f64.powf(k as f64 / 8.0);
            let r = (f / hz).powi(4);
            let u = turn(f);
            (r / ((1.0 + r) * (1.0 + r)), 2.0 * PI * f / rate, u / u.norm())
        })
        .collect();
    let top = (4.0 * hz).min(0.45 * rate);
    let corners: Vec<Allpass> = (0..96).map(|i| Allpass::at(5.0 * (top / 5.0).powf(i as f64 / 95.0), rate)).collect();
    let responses: Vec<Vec<Complex64>> = corners.iter().map(|a| points.iter().map(|p| a.response(p.1)).collect()).collect();
    let one = vec![Complex64::new(1.0, 0.0); points.len()];
    let error = |sign: f64, r: &dyn Fn(usize) -> Complex64| -> f64 { points.iter().enumerate().map(|(k, p)| p.0 * (p.2 - r(k) * sign).norm_sqr()).sum() };
    let mut best = (error(1.0, &|k| one[k]), 1.0, Vec::new());
    for i in 0..corners.len() {
        let e = error(-1.0, &|k| responses[i][k]);
        if e < best.0 {
            best = (e, -1.0, vec![i]);
        }
        for j in i..corners.len() {
            let e = error(1.0, &|k| responses[i][k] * responses[j][k]);
            if e < best.0 {
                best = (e, 1.0, vec![i, j]);
            }
        }
    }
    (best.1, best.2.iter().map(|i| corners[*i]).collect())
}

/// A gain stage as it runs: its gain, its curve's offset and the curve's
/// value there, and its two filters.
#[derive(Clone, Debug)]
struct Stage {
    gain: f64,
    bias: f64,
    rest: f64,
    highpass: Pole,
    lowpass: Pole,
}

impl Stage {
    /// The curve: `tanh` moved off its middle by the offset, through zero at
    /// zero with a slope of one there, and topping out at full scale on the
    /// side it bends sooner.
    #[inline]
    fn curve(&self, x: f64) -> f64 {
        let t = self.rest;
        ((x / (1.0 - t) + self.bias).tanh() - t) / (1.0 + t)
    }

    #[inline]
    fn run(&mut self, c: usize, x: f64) -> f64 {
        let y = -self.curve(x * self.gain);
        let y = self.highpass.highpass(c, y);
        self.lowpass.lowpass(c, y)
    }
}

/// An amp's filters and stages at `factor` times the song's rate: the
/// highpass before the stages, the stages, the knobs' bands, the voicing's
/// tone and the cabinet's as one state-variable filter, and the cabinet's
/// gain in dB.
fn parts(voicing: AmpVoicing, cabinet_choice: AmpCabinet, knobs: [Param; 3], rate: f64, factor: usize) -> (Pole, Vec<Stage>, Svf, f64) {
    let v = voice(voicing);
    let over_rate = rate * factor as f64;
    let stages: Vec<Stage> = v
        .stages
        .iter()
        .map(|s| Stage {
            gain: amplitude(s.gain_db),
            bias: s.bias,
            rest: s.bias.tanh(),
            highpass: Pole::new(s.highpass_hz, over_rate),
            lowpass: Pole::new(s.lowpass_hz, over_rate),
        })
        .collect();
    // The knobs, then the voicing's tone, then the cabinet.
    let [bass, mid, treble] = knobs;
    let mut bands: Vec<(BandShape, usize)> = vec![(BandShape::LowShelf, 1), (BandShape::Bell, 1), (BandShape::HighShelf, 1)];
    let mut params = vec![
        Param::fixed(v.knobs[0]),
        bass,
        Param::fixed(0.71),
        Param::fixed(v.knobs[1]),
        mid,
        Param::fixed(0.7),
        Param::fixed(v.knobs[2]),
        treble,
        Param::fixed(0.71),
    ];
    let (box_bands, box_trim) = cabinet(cabinet_choice.resolved(voicing));
    for &(shape, hz, db, q, sections) in v.tone.iter().chain(box_bands) {
        bands.push((shape, sections));
        params.extend([Param::fixed(hz), Param::fixed(db), Param::fixed(q)]);
    }
    (Pole::new(v.input_hz, over_rate), stages, Svf::new(Shape::Eq { bands }, params, rate), box_trim)
}

/// What turns the dry signal to meet the amp near a crossover at `hz`,
/// fitted to the amp's filters as a quiet signal meets them: the stages are
/// straight lines there, and their turns of the signal cancel.
fn alignment_of(hz: f64, rate: f64, factor: usize, before: &Pole, stages: &[Stage], tone: &mut Svf) -> (f64, Vec<Allpass>) {
    let over_rate = rate * factor as f64;
    aligned(hz, rate, |f| {
        let z1 = Complex64::from_polar(1.0, -2.0 * PI * f / over_rate);
        let highpass = |p: &Pole| (1.0 - z1) * p.a / (1.0 - z1 * p.a);
        let lowpass = |p: &Pole| Complex64::new(1.0 - p.a, 0.0) / (1.0 - z1 * p.a);
        let filters = stages.iter().fold(highpass(before), |h, s| h * highpass(&s.highpass) * lowpass(&s.lowpass));
        filters * tone.response(f)
    })
}

/// The polarity and the allpasses' coefficients an amp with a crossover at
/// `clean_below_hz` turns its dry signal through, as bits: part of its
/// signature, so that a change of them, as a knob's moves them, fades to
/// the new amp rather than carrying the allpasses' state across.
pub fn alignment(voicing: AmpVoicing, cabinet_choice: AmpCabinet, clean_below_hz: Option<f64>, knobs: [Param; 3], rate: f64) -> Vec<u64> {
    let Some(hz) = clean_below_hz else { return Vec::new() };
    let factor = voice(voicing).factor;
    let (before, stages, mut tone, _) = parts(voicing, cabinet_choice, knobs, rate, factor);
    let (sign, passes) = alignment_of(hz, rate, factor, &before, &stages, &mut tone);
    std::iter::once(sign.to_bits()).chain(passes.iter().map(|a| a.c.to_bits())).collect()
}

#[derive(Clone, Debug)]
pub struct Amp {
    factor: usize,
    /// The interpolation kernel's phases after the first.
    up: Vec<f64>,
    /// The decimation kernel.
    down: Vec<f64>,
    /// The last frames driven in: a ring.
    input: Vec<Frame>,
    /// The last frames as they came in, for the dry signal: a ring.
    dry: Vec<Frame>,
    /// The stages' output at the oversampled rate: a ring.
    over: Vec<Frame>,
    /// Frames taken in.
    frames: usize,
    /// The highpass before the stages.
    before: Pole,
    stages: Vec<Stage>,
    /// 1, or -1 to turn an odd count of stages back.
    sign: f64,
    tone: Svf,
    /// The cabinet's gain, which brings its loudest frequency to 0 dB.
    box_gain: f64,
    /// The crossover, when `clean_below_hz` is given: the highpass on the
    /// blend, and the lowpass on the dry signal.
    crossover: Option<(Cascade, Cascade)>,
    /// The polarity and the allpasses that turn the dry signal as the amp
    /// turns its low end, with a crossover.
    align: (f64, Vec<Allpass>),
    pub gain: Knob,
    pub output: Knob,
    pub mix: Knob,
    values: [Vec<f64>; 3],
    wet: Vec<Frame>,
}

impl Amp {
    /// `knobs` are the bass, middle and treble in dB, as given or as lanes
    /// move them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        voicing: AmpVoicing,
        cabinet_choice: AmpCabinet,
        clean_below_hz: Option<f64>,
        gain: Knob,
        knobs: [Param; 3],
        output: Knob,
        mix: Knob,
        rate: f64,
        max_block: usize,
    ) -> Amp {
        let factor = voice(voicing).factor;
        Amp::oversampled(voicing, cabinet_choice, clean_below_hz, gain, knobs, output, mix, rate, max_block, factor)
    }

    /// An amp whose stages run at `factor` times the song's rate.
    #[allow(clippy::too_many_arguments)]
    fn oversampled(
        voicing: AmpVoicing,
        cabinet_choice: AmpCabinet,
        clean_below_hz: Option<f64>,
        gain: Knob,
        knobs: [Param; 3],
        output: Knob,
        mix: Knob,
        rate: f64,
        max_block: usize,
        factor: usize,
    ) -> Amp {
        let (before, stages, mut tone, box_trim) = parts(voicing, cabinet_choice, knobs, rate, factor);
        let sign = if stages.len() % 2 == 1 { -1.0 } else { 1.0 };
        let align = clean_below_hz.map_or((1.0, Vec::new()), |hz| alignment_of(hz, rate, factor, &before, &stages, &mut tone));
        let (up, down) = kernels(factor);
        Amp {
            factor,
            up,
            down,
            input: vec![[0.0; 2]; (2 * HALF + 1).next_power_of_two()],
            dry: vec![[0.0; 2]; (LATENCY + 1).next_power_of_two()],
            over: vec![[0.0; 2]; (2 * HALF * factor + factor).next_power_of_two()],
            frames: 0,
            before,
            stages,
            sign,
            tone,
            box_gain: amplitude(box_trim),
            // Another frequency is another signature, so the filters never
            // cross over from ones with other coefficients.
            crossover: clean_below_hz.map(|hz| (Cascade::new(linkwitz_riley(hz, true, rate)), Cascade::new(linkwitz_riley(hz, false, rate)))),
            align,
            gain,
            output,
            mix,
            values: [0; 3].map(|_| vec![0.0; max_block]),
            wet: vec![[0.0; 2]; max_block],
        }
    }

    /// Takes a driven frame in and gives the frame `LATENCY` before it
    /// through the stages.
    #[inline]
    fn tick(&mut self, driven: Frame) -> Frame {
        let (n, factor) = (self.frames, self.factor);
        let (im, om) = (self.input.len() - 1, self.over.len() - 1);
        self.input[n & im] = driven;
        self.frames = n.wrapping_add(1);
        // The input between the samples, as it was `HALF` frames ago.
        let middle = self.input[n.wrapping_sub(HALF) & im];
        let first = n.wrapping_sub(2 * HALF - 1);
        let base = n.wrapping_mul(factor);
        for phase in 0..factor {
            let mut u = middle;
            if phase > 0 {
                u = [0.0; 2];
                let taps = &self.up[(phase - 1) * 2 * HALF..phase * 2 * HALF];
                for (i, tap) in taps.iter().enumerate() {
                    let x = self.input[first.wrapping_add(i) & im];
                    u[0] += x[0] * tap;
                    u[1] += x[1] * tap;
                }
            }
            let mut y = [0.0; 2];
            for c in 0..2 {
                let mut s = self.before.highpass(c, u[c]);
                for stage in &mut self.stages {
                    s = stage.run(c, s);
                }
                y[c] = s * self.sign;
            }
            self.over[base.wrapping_add(phase) & om] = y;
        }
        // Brought back under half the song's rate, for the frame another
        // `HALF` back.
        let oldest = base.wrapping_sub(2 * HALF * factor);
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
        let [gains, outputs, mixes] = &mut values;
        self.gain.fill(clock.frame, clock.step, &mut gains[..n]);
        self.output.fill(clock.frame, clock.step, &mut outputs[..n]);
        self.mix.fill(clock.frame, clock.step, &mut mixes[..n]);
        let dm = self.dry.len() - 1;
        for i in 0..n {
            let g = amplitude(gains[i]);
            let wet = self.tick([x[i][0] * g, x[i][1] * g]);
            self.wet[i] = wet;
            // `tick` has counted this frame in.
            let at = self.frames.wrapping_sub(1);
            self.dry[at & dm] = x[i];
            x[i] = self.dry[at.wrapping_sub(LATENCY) & dm];
        }
        self.tone.process(&mut self.wet[..n], clock);
        for i in 0..n {
            let (trim, mix) = (amplitude(outputs[i]) * self.box_gain, mixes[i] / 100.0);
            let (mut dry, wet) = (x[i], [self.wet[i][0] * trim, self.wet[i][1] * trim]);
            if self.crossover.is_some() {
                let (sign, passes) = &mut self.align;
                for (c, d) in dry.iter_mut().enumerate() {
                    *d = passes.iter_mut().fold(*d * *sign, |v, a| a.tick(c, v));
                }
            }
            let blend = [dry[0] * (1.0 - mix) + wet[0] * mix, dry[1] * (1.0 - mix) + wet[1] * mix];
            x[i] = match &mut self.crossover {
                // The blend above the crossover and the dry signal below it:
                // the dry signal mixed in whole would meet the crossover's
                // sum half a turn round at its frequency and cancel there.
                Some((highpass, lowpass)) => {
                    let (high, low) = (highpass.tick(blend), lowpass.tick(dry));
                    [high[0] + low[0], high[1] + low[1]]
                }
                None => blend,
            };
        }
        self.values = values;
    }

    /// Continues from `old`, which has the same voicing and cabinet: its
    /// rings, stages and filters carry on and the knobs glide to their own
    /// values.
    pub fn take_over(&mut self, old: &mut Amp) {
        std::mem::swap(&mut self.input, &mut old.input);
        std::mem::swap(&mut self.dry, &mut old.dry);
        std::mem::swap(&mut self.over, &mut old.over);
        self.frames = old.frames;
        self.before.state = old.before.state;
        for (new, was) in self.stages.iter_mut().zip(&old.stages) {
            new.highpass.state = was.highpass.state;
            new.lowpass.state = was.lowpass.state;
        }
        self.tone.take_over(&old.tone);
        if let (Some((high, low)), Some((was_high, was_low))) = (&mut self.crossover, &old.crossover) {
            high.take_over(was_high);
            low.take_over(was_low);
        }
        // The same alignment, as the signature makes it: its allpasses ring on.
        let same = |a: &(f64, Vec<Allpass>), b: &(f64, Vec<Allpass>)| a.0 == b.0 && a.1.len() == b.1.len() && a.1.iter().zip(&b.1).all(|(x, y)| x.c == y.c);
        if same(&self.align, &old.align) {
            for (new, was) in self.align.1.iter_mut().zip(&old.align.1) {
                (new.x1, new.y1) = (was.x1, was.y1);
            }
        }
        self.gain.take_over(&old.gain);
        self.output.take_over(&old.output);
        self.mix.take_over(&old.mix);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use AmpCabinet::{EightByTen, FourByTwelve, None as Open, OneByTwelve, TwoByTwelve};
    use AmpVoicing::{Bass, Clean, Crunch, Lead};

    const RATE: f64 = 48000.0;

    fn clock() -> Clock {
        Clock { frame: 0, step: 1, total: 1 << 40 }
    }

    #[derive(Clone, Copy)]
    struct Set {
        voicing: AmpVoicing,
        cabinet: AmpCabinet,
        clean_below: Option<f64>,
        gain: f64,
        knobs: [f64; 3],
        output: f64,
        mix: f64,
    }

    fn set(voicing: AmpVoicing, cabinet: AmpCabinet, gain: f64) -> Set {
        Set { voicing, cabinet, clean_below: None, gain, knobs: [0.0; 3], output: 0.0, mix: 100.0 }
    }

    fn amp_at(s: &Set, factor: usize) -> Amp {
        let knob = |v: f64| Knob::new(Param::fixed(v), 240);
        Amp::oversampled(s.voicing, s.cabinet, s.clean_below, knob(s.gain), s.knobs.map(Param::fixed), knob(s.output), knob(s.mix), RATE, 4096, factor)
    }

    fn amp(s: &Set) -> Amp {
        amp_at(s, voice(s.voicing).factor)
    }

    fn sine(hz: f64, level: f64, frames: usize) -> Vec<Frame> {
        (0..frames).map(|i| [level * (2.0 * PI * hz * i as f64 / RATE).sin(); 2]).collect()
    }

    fn run(mut a: Amp, x: &[Frame]) -> Vec<Frame> {
        let mut y = x.to_vec();
        for chunk in y.chunks_mut(4096) {
            a.process(chunk, clock());
        }
        y
    }

    fn through(s: &Set, x: &[Frame]) -> Vec<Frame> {
        run(amp(s), x)
    }

    /// The amplitude of `hz` in the left channel of the last second of `x`.
    fn level(x: &[Frame], hz: f64) -> f64 {
        let x = &x[x.len() - RATE as usize..];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, f) in x.iter().enumerate() {
            let a = 2.0 * PI * hz * i as f64 / RATE;
            re += f[0] * a.cos();
            im += f[0] * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    /// The gain at `hz` of an amp with a quiet tone through it, in dB.
    fn response(s: &Set, hz: f64) -> f64 {
        db(level(&through(s, &sine(hz, 0.01, 96000)), hz) / 0.01)
    }

    /// What is not a harmonic of `hz` under 16 kHz in the last second of
    /// `x`, against the fundamental, in dB: what folded back.
    fn folded(x: &[Frame], hz: f64) -> f64 {
        let x = &x[x.len() - RATE as usize..];
        let n = x.len();
        let mut buf: Vec<f64> = x.iter().enumerate().map(|(i, f)| f[0] * (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())).collect();
        let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut buf, &mut spectrum).unwrap();
        // A bin a hertz: a harmonic's bins and their neighbours are its own.
        let (mut fundamental, mut rest) = (0.0, 0.0);
        for (k, c) in spectrum.iter().enumerate().take(16000).skip(20) {
            let k = k as f64;
            if (k - hz).abs() <= 3.0 {
                fundamental += c.norm_sqr();
            } else if ((k / hz).round() * hz - k).abs() > 3.0 {
                rest += c.norm_sqr();
            }
        }
        10.0 * (rest / fundamental).log10()
    }

    #[test]
    fn mixed_straight_low_notes_cancel_and_the_crossover_keeps_them_clean() {
        // The gain at `hz` against the dry signal, in dB.
        let at = |s: &Set, hz: f64, amplitude: f64| {
            let x = sine(hz, amplitude, 96000);
            db(level(&through(s, &x), hz) / level(&x, hz))
        };
        // A bass at half the amp: its 8x10's highpass and the amp's turn a
        // low E far round, so the dry signal mixed under it cancels it.
        let half = Set { mix: 50.0, ..set(Bass, AmpCabinet::Matched, 6.0) };
        assert!(at(&half, 41.0, 0.1) < -6.0 && at(&half, 31.0, 0.1) < -10.0, "{} {}", at(&half, 41.0, 0.1), at(&half, 31.0, 0.1));
        // Below a crossover at 100 Hz the dry signal plays instead, and the
        // low notes come through clean at their level.
        let split = Set { clean_below: Some(100.0), ..set(Bass, AmpCabinet::Matched, 6.0) };
        for hz in [31.0, 41.0, 55.0] {
            let g = at(&split, hz, 0.1);
            assert!(g.abs() < 1.0, "{hz} {g}");
        }
        // Driven, the amp's harmonics of a low E are over it.
        let y = through(&Set { gain: 24.0, ..split }, &sine(41.0, 0.1, 96000));
        assert!(level(&y, 123.0) > 0.01 * level(&y, 41.0), "{}", level(&y, 123.0));
        // With the amp as quiet as the dry signal, the halves sum flat across
        // it, and so they do with the amp mixed at half or not at all: the
        // mix blends above the crossover only.
        for mix in [100.0, 50.0, 0.0] {
            let quiet = Set { clean_below: Some(100.0), mix, ..set(Bass, Open, 0.0) };
            for hz in [50.0, 70.0, 100.0, 140.0, 200.0] {
                let g = at(&quiet, hz, 0.01);
                assert!(g.abs() < 1.0, "{mix} {hz} {g}");
            }
        }
        // At a mix of 0 it is the input through the crossover: at its level
        // at every frequency, the low end turned round.
        for hz in [41.0, 100.0, 1000.0] {
            let g = at(&Set { mix: 0.0, ..split }, hz, 0.3);
            assert!(g.abs() < 0.01, "{hz} {g}");
        }
    }

    #[test]
    fn the_crossover_sums_flat_through_every_voicing_and_cabinet() {
        // The gain at `hz` of a quiet tone against the dry signal, in dB.
        let at = |s: &Set, hz: f64| {
            let x = sine(hz, 0.001, 60000);
            db(level(&through(s, &x), hz) / level(&x, hz))
        };
        // The amp's highpasses turn its low end round near the crossover, a
        // guitar voicing's by up to half a turn and more; turned as far, the
        // dry half meets it in phase: the sum lies between the two halves'
        // levels, a dB either way, an octave either side of the crossover.
        for v in [Clean, Crunch, Lead, Bass] {
            for c in [AmpCabinet::Matched, Open, OneByTwelve, FourByTwelve] {
                for fc in [60.0, 100.0, 200.0] {
                    for hz in [fc / 2.0, fc / 2f64.sqrt(), fc, fc * 2f64.sqrt(), fc * 2.0] {
                        let sum = at(&Set { clean_below: Some(fc), ..set(v, c, 0.0) }, hz);
                        let wet = at(&set(v, c, 0.0), hz);
                        assert!(sum > wet.min(0.0) - 1.0 && sum < wet.max(0.0) + 1.0, "{v:?} {c:?} {fc} {hz}: {sum} {wet}");
                    }
                    // Over the crossover, a mix of 50 or 0 is as it is with no
                    // crossover, a dB either way: the dry signal blended there is
                    // turned only near the crossover.
                    for mix in [50.0, 0.0] {
                        for hz in [fc * 4.0, 1000.0, 3000.0] {
                            let with = at(&Set { clean_below: Some(fc), mix, ..set(v, c, 0.0) }, hz);
                            let without = at(&Set { mix, ..set(v, c, 0.0) }, hz);
                            assert!((with - without).abs() < 1.0, "{v:?} {c:?} {fc} mix {mix} {hz}: {with} {without}");
                        }
                    }
                    // At a mix of 0 the top is the input the way up it went in.
                    let x = sine(3000.0, 0.001, 20000);
                    let y = through(&Set { clean_below: Some(fc), mix: 0.0, ..set(v, c, 0.0) }, &x);
                    let follows: f64 = (10000..20000).map(|i| y[i][0] * x[i - LATENCY][0]).sum();
                    assert!(follows > 0.0, "{v:?} {c:?} {fc}");
                }
            }
        }
    }

    #[test]
    fn a_quiet_signal_comes_through_near_its_level_and_a_driven_one_near_full_scale() {
        // Clean and bass have headroom: a quiet tone with no gain comes
        // through within a dB or so of its level, the voicing's tone aside.
        for v in [Clean, Bass] {
            let g = response(&set(v, Open, 0.0), 200.0);
            assert!(g.abs() < 1.5, "{v:?} {g}");
        }
        // Driven, every voicing's top is near full scale before the cabinet
        // and the output trims it.
        for v in [Clean, Crunch, Lead, Bass] {
            let y = through(&set(v, Open, 36.0), &sine(200.0, 0.25, 96000));
            let top = db(level(&y, 200.0));
            assert!(top > -1.5 && top < 1.0, "{v:?} {top}");
            let quiet = through(&Set { output: -12.0, ..set(v, Open, 36.0) }, &sine(200.0, 0.25, 96000));
            assert!((db(level(&quiet, 200.0)) - top + 12.0).abs() < 0.01);
        }
    }

    #[test]
    fn gain_adds_harmonics_odd_and_even_and_lead_has_the_most() {
        let harmonics = |s: &Set| {
            let y = through(s, &sine(200.0, 0.25, 96000));
            let f = level(&y, 200.0);
            (db(level(&y, 400.0) / f), db(level(&y, 600.0) / f))
        };
        // Clean with no gain is nearly clean; the gain bends it.
        let (_, low) = harmonics(&set(Clean, Open, 0.0));
        let (_, high) = harmonics(&set(Clean, Open, 24.0));
        assert!(low < -40.0 && high > -16.0, "{low} {high}");
        // The curves are asymmetric: a bass pushed in has as much second
        // harmonic as third.
        let (second, third) = harmonics(&set(Bass, Open, 12.0));
        assert!(second > -26.0 && (second - third).abs() < 6.0, "{second} {third}");
        // With no gain of its own, lead is as distorted as clean pushed hard.
        let (_, lead) = harmonics(&set(Lead, Open, 0.0));
        assert!(lead > -16.0, "{lead}");
    }

    /// A cabinet's gain at each hertz up to 24 kHz, in dB: a tiny impulse
    /// through a clean amp with it against one without, the stages as good
    /// as straight that quietly.
    fn cabinet_response(c: AmpCabinet) -> Vec<f64> {
        let spectrum = |c: AmpCabinet| {
            let mut x = vec![[0.0; 2]; RATE as usize];
            x[100] = [1e-6; 2];
            let mut y: Vec<f64> = through(&set(Clean, c, 0.0), &x).iter().map(|f| f[0]).collect();
            let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(y.len());
            let mut out = fft.make_output_vec();
            fft.process(&mut y, &mut out).unwrap();
            out
        };
        let (with, without) = (spectrum(c), spectrum(Open));
        with.iter().zip(&without).map(|(a, b)| 20.0 * (a.norm() / b.norm()).log10()).collect()
    }

    #[test]
    fn the_cabinet_turns_nothing_up_and_cuts_the_lows_and_the_top() {
        for c in [OneByTwelve, TwoByTwelve, FourByTwelve, EightByTen] {
            let at = cabinet_response(c);
            // Its loudest frequency is at 0 dB.
            let loudest = at[30..10000].iter().copied().fold(f64::MIN, f64::max);
            assert!(loudest.abs() < 0.05, "{c:?} {loudest}");
            let (low, middle, top) = (at[40], at[1000], at[12000]);
            assert!(middle < -2.0 && middle > -7.0 && top < -30.0, "{c:?} {middle} {top}");
            // A guitar cabinet has little under 70 Hz; the bass cabinet keeps it.
            if c == EightByTen {
                assert!(low > -5.0, "{low}");
            } else {
                assert!(low < -10.0, "{c:?} {low}");
            }
        }
        // Matched is the voicing's own.
        let matched = |v: AmpVoicing| AmpCabinet::Matched.resolved(v);
        assert_eq!([Clean, Crunch, Lead, Bass].map(matched), [OneByTwelve, FourByTwelve, FourByTwelve, EightByTen]);
        assert_eq!(through(&set(Bass, AmpCabinet::Matched, 6.0), &sine(80.0, 0.2, 9000)), through(&set(Bass, EightByTen, 6.0), &sine(80.0, 0.2, 9000)));
    }

    #[test]
    fn the_knobs_turn_their_bands_and_at_zero_change_nothing() {
        let flat = set(Clean, Open, 0.0);
        let turned = |knobs: [f64; 3], hz: f64| response(&Set { knobs, ..flat }, hz) - response(&flat, hz);
        let bass = turned([6.0, 0.0, 0.0], 50.0);
        let mid = turned([0.0, 6.0, 0.0], 500.0);
        let treble = turned([0.0, 0.0, 6.0], 8000.0);
        assert!(bass > 4.5 && mid > 5.5 && treble > 4.5, "{bass} {mid} {treble}");
        assert!(turned([-6.0, 0.0, 0.0], 50.0) < -4.5);
        // Each leaves the others' frequencies nearly alone.
        assert!(turned([6.0, 0.0, 0.0], 5000.0).abs() < 0.3 && turned([0.0, 0.0, 6.0], 100.0).abs() < 0.3);
    }

    #[test]
    fn oversampled_the_harmonics_fold_back_little() {
        let driven = |v: AmpVoicing, hz: f64, factor: usize| folded(&run(amp_at(&set(v, Open, 24.0), factor), &sine(hz, 0.25, 96000)), hz);
        // At the song's rate a high note driven hard folds back loud.
        assert!(driven(Crunch, 2777.0, 1) > -25.0);
        // As each voicing runs, what folds back is 55 dB or more under the note.
        for (v, hz) in [(Clean, 2777.0), (Crunch, 2777.0), (Crunch, 4321.0), (Bass, 2777.0), (Lead, 1234.0), (Lead, 4321.0)] {
            let f = driven(v, hz, voice(v).factor);
            assert!(f < -55.0, "{v:?} {hz} {f}");
        }
    }

    #[test]
    fn it_is_late_by_its_latency_keeps_the_polarity_and_is_silent_in_silence() {
        // A mix of 0 is the input, late by the latency, bit for bit.
        let x = sine(440.0, 0.5, 5000);
        let y = through(&Set { mix: 0.0, ..set(Lead, FourByTwelve, 40.0) }, &x);
        assert_eq!(&y[LATENCY..], &x[..x.len() - LATENCY]);
        assert!(y[..LATENCY].iter().all(|f| *f == [0.0; 2]));
        // Wet, quiet noise comes out the way up it went in, an odd count of
        // stages turned back, and lines up with the dry signal: the output
        // follows the input most closely `LATENCY` frames later, or one more
        // where the filters of two stages hold it back a little.
        let mut seed = 7u64;
        let noise: Vec<Frame> = (0..48000)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                [0.001 * ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5); 2]
            })
            .collect();
        for v in [Clean, Crunch, Lead, Bass] {
            let y = through(&set(v, Open, 0.0), &noise);
            let follows = |lag: usize| (8000..48000).map(|i| y[i][0] * noise[i - lag][0]).sum::<f64>();
            let best = (0..64).max_by(|a, b| follows(*a).abs().total_cmp(&follows(*b).abs())).unwrap();
            assert!((LATENCY..=LATENCY + 1).contains(&best) && follows(best) > 0.0, "{v:?} {best} {}", follows(best));
        }
        assert!(through(&set(Lead, FourByTwelve, 60.0), &[[0.0; 2]; 9000]).iter().all(|f| *f == [0.0; 2]));
    }

    #[test]
    fn the_amp_does_not_depend_on_blocks_and_takes_over() {
        let x: Vec<Frame> = sine(220.0, 0.6, 30000).iter().enumerate().map(|(i, f)| [f[0] * (1.0 + (i % 7000) as f64 / 7000.0) / 2.0, f[1] * 0.3]).collect();
        let s = Set { knobs: [3.0, -2.0, 4.0], output: -6.0, mix: 70.0, ..set(Lead, TwoByTwelve, 18.0) };
        let whole = through(&s, &x);
        let mut pieces = x.clone();
        let mut a = amp(&s);
        let (mut at, mut size) = (0, 1);
        while at < pieces.len() {
            let n = size.min(pieces.len() - at);
            a.process(&mut pieces[at..at + n], clock());
            at += n;
            size = size * 5 % 997 + 1;
        }
        assert_eq!(whole, pieces);
        // One that takes over from another goes on as it would have.
        let mut halves = x.clone();
        let mut first = amp(&s);
        for chunk in halves[..12288].chunks_mut(4096) {
            first.process(chunk, clock());
        }
        let mut second = amp(&s);
        second.take_over(&mut first);
        for chunk in halves[12288..].chunks_mut(4096) {
            second.process(chunk, clock());
        }
        assert_eq!(whole, halves);
    }
}
