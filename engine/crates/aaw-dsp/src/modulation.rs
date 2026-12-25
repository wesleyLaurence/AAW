//! A tremolo, a phaser and a flanger, and the low-frequency oscillator they
//! share.
//!
//! The LFO's cycle starts at the top of every shape. In beats, its place is
//! the song's beat at the frame, so a cycle starts on beat 0 and every
//! `rate_beats` after it wherever the song is played from; in Hz it runs free
//! from the frames processed, as the chorus's sweep does. Either way a render
//! is the same bytes twice and does not depend on blocks.

use crate::chorus::read;
use crate::envelope::Knob;
use crate::synth::lfo_sample;
use crate::{Clock, Frame};
use aaw_model::{LfoShape, TempoMap};
use std::f64::consts::PI;
use std::sync::Arc;

/// The song's beat at each frame: the tempo map's steps as the frame each
/// starts on, its beat and its beats per frame.
#[derive(Clone, Debug, Default)]
pub struct Grid {
    steps: Vec<(i64, f64, f64)>,
}

impl Grid {
    pub fn new(map: &TempoMap, rate: i64) -> Grid {
        let steps = map
            .steps()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let at = if i == 0 { i64::MIN } else { map.frame(&s.beat, rate) };
                (at, s.beat_f64(), s.bpm / 60.0 / rate as f64)
            })
            .collect();
        Grid { steps }
    }

    /// The beat a timeline frame falls on.
    #[inline]
    pub fn beat(&self, frame: i64) -> f64 {
        let i = match self.steps.len() {
            0 => return 0.0,
            1 => 0,
            _ => self.steps.partition_point(|s| s.0 <= frame).saturating_sub(1),
        };
        let (at, beat, per_frame) = self.steps[i];
        let from = if i == 0 { 0 } else { at };
        beat + (frame - from) as f64 * per_frame
    }
}

/// A value from -1 to 1 for a cycle of a sample-and-hold: the same for the
/// same cycle every time.
#[inline]
fn held(cycle: i64) -> f64 {
    let mut z = (cycle as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// The shape's value at `p` (0 to 1) of cycle `cycle`, with every cycle
/// starting at the shape's top.
#[inline]
fn value(shape: LfoShape, p: f64, cycle: i64) -> f64 {
    match shape {
        LfoShape::Sine | LfoShape::Triangle => lfo_sample(shape, (p + 0.25).fract(), 0.0),
        LfoShape::SampleHold => held(cycle),
        _ => lfo_sample(shape, p, 0.0),
    }
}

/// The time constant that rounds a square's and a saw's jumps.
const SMOOTH_MS: f64 = 1.0;

/// The LFO of a tremolo, a phaser or a flanger.
#[derive(Clone, Debug)]
pub struct Sweep {
    shape: LfoShape,
    /// Beats a cycle takes, when the rate is in beats.
    beats: Option<f64>,
    grid: Arc<Grid>,
    /// Where the left channel starts, and how far the right is behind it,
    /// in cycles.
    phase: f64,
    stereo: f64,
    pub rate_hz: Knob,
    /// The free-running place, in whole cycles and a fraction.
    whole: i64,
    frac: f64,
    /// Each channel's value, from 0 to 1, after the smoother; NaN before the
    /// first frame.
    smooth: [f64; 2],
    coef: f64,
    rate: f64,
    rates: Vec<f64>,
}

impl Sweep {
    #[allow(clippy::too_many_arguments)]
    pub fn new(shape: LfoShape, beats: Option<f64>, grid: Arc<Grid>, phase_percent: f64, stereo_degrees: f64, rate_hz: Knob, rate: f64, max_block: usize) -> Sweep {
        Sweep {
            shape,
            beats: beats.filter(|b| *b > 0.0),
            grid,
            phase: phase_percent / 100.0,
            stereo: stereo_degrees / 360.0,
            rate_hz,
            whole: 0,
            frac: 0.0,
            smooth: [f64::NAN; 2],
            coef: 1.0 - (-1000.0 / (SMOOTH_MS * rate)).exp(),
            rate,
            rates: vec![0.0; max_block],
        }
    }

    /// Each channel's value, from 0 at the LFO's lowest to 1 at its
    /// highest, for each frame of a block.
    pub fn fill(&mut self, clock: Clock, out: &mut [Frame]) {
        let n = out.len();
        let rates = &mut self.rates[..n];
        self.rate_hz.fill(clock.frame, clock.step, rates);
        for (i, o) in out.iter_mut().enumerate() {
            let t = match self.beats {
                Some(beats) => self.phase + self.grid.beat(clock.frame + i as i64 * clock.step) / beats,
                None => {
                    let t = self.whole as f64 + (self.frac + self.phase);
                    self.frac += rates[i] / self.rate;
                    if self.frac >= 1.0 {
                        let w = self.frac.floor();
                        self.whole += w as i64;
                        self.frac -= w;
                    }
                    t
                }
            };
            for (c, s) in self.smooth.iter_mut().enumerate() {
                let tc = t - c as f64 * self.stereo;
                let cycle = tc.floor();
                let u = 0.5 + 0.5 * value(self.shape, tc - cycle, cycle as i64);
                *s = if s.is_nan() { u } else { *s + self.coef * (u - *s) };
                o[c] = *s;
            }
        }
    }

    /// Goes on from `old`'s place; the rate glides to its own.
    pub fn take_over(&mut self, old: &Sweep) {
        self.whole = old.whole;
        self.frac = old.frac;
        self.smooth = old.smooth;
        self.rate_hz.take_over(&old.rate_hz);
    }
}

/// A tremolo: each channel's gain `1 - depth × (1 - u)`.
#[derive(Clone, Debug)]
pub struct Tremolo {
    pub sweep: Sweep,
    pub depth: Knob,
    values: (Vec<Frame>, Vec<f64>),
}

impl Tremolo {
    pub fn new(sweep: Sweep, depth: Knob, max_block: usize) -> Tremolo {
        Tremolo {
            sweep,
            depth,
            values: (vec![[0.0; 2]; max_block], vec![0.0; max_block]),
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        let (lfo, depths) = (&mut self.values.0[..n], &mut self.values.1[..n]);
        self.sweep.fill(clock, lfo);
        self.depth.fill(clock.frame, clock.step, depths);
        for i in 0..n {
            let depth = depths[i] / 100.0;
            for c in 0..2 {
                x[i][c] *= 1.0 - depth * (1.0 - lfo[i][c]);
            }
        }
    }

    pub fn take_over(&mut self, old: &mut Tremolo) {
        self.sweep.take_over(&old.sweep);
        self.depth.take_over(&old.depth);
    }
}

/// The most stages a phaser has.
pub const MAX_STAGES: usize = 12;

/// A phaser: first-order allpasses turned to `low × (high / low)^u`, the
/// last one's output fed back into the first, mixed under the dry signal.
#[derive(Clone, Debug)]
pub struct Phaser {
    pub sweep: Sweep,
    pub low: Knob,
    pub high: Knob,
    pub feedback: Knob,
    pub mix: Knob,
    stages: usize,
    /// Each stage's state and the last stage's output, by channel.
    state: [[f64; MAX_STAGES]; 2],
    last: [f64; 2],
    rate: f64,
    lfo: Vec<Frame>,
    values: [Vec<f64>; 4],
}

impl Phaser {
    #[allow(clippy::too_many_arguments)]
    pub fn new(sweep: Sweep, low: Knob, high: Knob, stages: usize, feedback: Knob, mix: Knob, rate: f64, max_block: usize) -> Phaser {
        Phaser {
            sweep,
            low,
            high,
            feedback,
            mix,
            stages: stages.clamp(1, MAX_STAGES),
            state: [[0.0; MAX_STAGES]; 2],
            last: [0.0; 2],
            rate,
            lfo: vec![[0.0; 2]; max_block],
            values: [0; 4].map(|_| vec![0.0; max_block]),
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        let lfo = &mut self.lfo[..n];
        self.sweep.fill(clock, lfo);
        let [lows, highs, feedbacks, mixes] = &mut self.values;
        self.low.fill(clock.frame, clock.step, &mut lows[..n]);
        self.high.fill(clock.frame, clock.step, &mut highs[..n]);
        self.feedback.fill(clock.frame, clock.step, &mut feedbacks[..n]);
        self.mix.fill(clock.frame, clock.step, &mut mixes[..n]);
        let top = 0.45 * self.rate;
        for i in 0..n {
            let (low, high) = (lows[i].max(1.0), highs[i].max(1.0));
            let feedback = feedbacks[i] / 100.0;
            let mix = mixes[i] / 100.0;
            for c in 0..2 {
                let f = (low * (high / low).powf(lfo[i][c])).min(top);
                let t = (PI * f / self.rate).tan();
                let a = (t - 1.0) / (t + 1.0);
                let dry = x[i][c];
                let mut s = dry + feedback * self.last[c];
                for z in &mut self.state[c][..self.stages] {
                    let y = a * s + *z;
                    *z = s - a * y;
                    s = y;
                }
                self.last[c] = s;
                x[i][c] = dry * (1.0 - mix) + s * mix;
            }
        }
    }

    /// Goes on from `old`'s stages, when it has as many, and its LFO.
    pub fn take_over(&mut self, old: &mut Phaser) {
        if old.stages == self.stages {
            self.state = old.state;
            self.last = old.last;
        }
        self.sweep.take_over(&old.sweep);
        self.low.take_over(&old.low);
        self.high.take_over(&old.high);
        self.feedback.take_over(&old.feedback);
        self.mix.take_over(&old.mix);
    }
}

/// The longest delay a flanger's line holds, in milliseconds.
const FLANGER_MS: f64 = 10.0 + 10.0;

/// A flanger: the line read `delay + depth × u` before the frame, written
/// with the input plus the feedback of what it read, mixed under the dry
/// signal.
#[derive(Clone, Debug)]
pub struct Flanger {
    pub sweep: Sweep,
    pub delay: Knob,
    pub depth: Knob,
    pub feedback: Knob,
    pub mix: Knob,
    line: Vec<Frame>,
    position: usize,
    rate: f64,
    lfo: Vec<Frame>,
    values: [Vec<f64>; 4],
}

impl Flanger {
    #[allow(clippy::too_many_arguments)]
    pub fn new(sweep: Sweep, delay: Knob, depth: Knob, feedback: Knob, mix: Knob, rate: f64, max_block: usize) -> Flanger {
        let frames = (FLANGER_MS / 1000.0 * rate).ceil() as usize + 3;
        Flanger {
            sweep,
            delay,
            depth,
            feedback,
            mix,
            line: vec![[0.0; 2]; frames],
            position: 0,
            rate,
            lfo: vec![[0.0; 2]; max_block],
            values: [0; 4].map(|_| vec![0.0; max_block]),
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        let lfo = &mut self.lfo[..n];
        self.sweep.fill(clock, lfo);
        let [delays, depths, feedbacks, mixes] = &mut self.values;
        self.delay.fill(clock.frame, clock.step, &mut delays[..n]);
        self.depth.fill(clock.frame, clock.step, &mut depths[..n]);
        self.feedback.fill(clock.frame, clock.step, &mut feedbacks[..n]);
        self.mix.fill(clock.frame, clock.step, &mut mixes[..n]);
        let per_ms = self.rate / 1000.0;
        let line = &mut self.line;
        let mut position = self.position;
        for i in 0..n {
            let feedback = feedbacks[i] / 100.0;
            let mix = mixes[i] / 100.0;
            let mut written = [0.0; 2];
            for c in 0..2 {
                let back = (delays[i] + depths[i] * lfo[i][c]) * per_ms;
                let wet = read(line, position, back, c);
                let dry = x[i][c];
                written[c] = dry + feedback * wet;
                x[i][c] = dry * (1.0 - mix) + wet * mix;
            }
            line[position] = written;
            position = (position + 1) % line.len();
        }
        self.position = position;
    }

    /// Goes on from `old`'s line and LFO; the knobs glide to their own.
    pub fn take_over(&mut self, old: &mut Flanger) {
        if old.line.len() == self.line.len() {
            std::mem::swap(&mut self.line, &mut old.line);
            self.position = old.position;
        }
        self.sweep.take_over(&old.sweep);
        self.delay.take_over(&old.delay);
        self.depth.take_over(&old.depth);
        self.feedback.take_over(&old.feedback);
        self.mix.take_over(&old.mix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Param;
    use num_rational::BigRational;
    use std::f64::consts::TAU;

    const RATE: f64 = 48000.0;

    fn clock(frame: i64) -> Clock {
        Clock { frame, step: 1, total: 1 << 40 }
    }

    fn knob(v: f64) -> Knob {
        Knob::new(Param::fixed(v), 240)
    }

    fn sweep(shape: LfoShape, beats: Option<f64>, map: &TempoMap, rate_hz: f64, stereo: f64) -> Sweep {
        Sweep::new(shape, beats, Arc::new(Grid::new(map, RATE as i64)), 0.0, stereo, knob(rate_hz), RATE, 4096)
    }

    fn tone(hz: f64, frames: usize) -> Vec<Frame> {
        (0..frames).map(|i| [(TAU * hz * i as f64 / RATE).sin(); 2]).collect()
    }

    /// Runs a block processor over `x` in blocks of `size` from frame 0.
    fn run(x: &mut [Frame], size: usize, mut f: impl FnMut(&mut [Frame], Clock)) {
        let mut at = 0;
        for chunk in x.chunks_mut(size) {
            f(chunk, clock(at));
            at += chunk.len() as i64;
        }
    }

    fn rms(x: &[Frame], c: usize) -> f64 {
        (x.iter().map(|f| f[c] * f[c]).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn a_tremolo_in_beats_is_loudest_on_the_beat_through_a_tempo_step() {
        // 120 bpm for 4 beats (96000 frames), then 60 bpm: a beat is 24000
        // frames, then 48000.
        let map = TempoMap::from_steps(vec![(BigRational::from_integer(0.into()), 120.0), (BigRational::from_integer(4.into()), 60.0)]);
        let ones = vec![[1.0, 1.0]; 96000 + 4 * 48000];
        let mut whole = ones.clone();
        let mut t = Tremolo::new(sweep(LfoShape::Sine, Some(1.0), &map, 4.0, 0.0), knob(100.0), 4096);
        run(&mut whole, 4096, |x, c| t.process(x, c));
        let mut pieces = ones.clone();
        let mut t = Tremolo::new(sweep(LfoShape::Sine, Some(1.0), &map, 4.0, 0.0), knob(100.0), 4096);
        run(&mut pieces, 333, |x, c| t.process(x, c));
        assert_eq!(whole, pieces);
        // On each beat it is all the way up, halfway between all the way
        // down, behind by the smoother's lag.
        for beat in [24000, 48000, 72000, 96000, 144000, 192000] {
            assert!(whole[beat + 48][0] > 0.99, "beat at {beat}: {}", whole[beat + 48][0]);
        }
        for half in [36000, 60000, 120000, 168000] {
            assert!(whole[half + 48][0] < 0.01, "between at {half}: {}", whole[half + 48][0]);
        }
        // At depth 0 it passes its input bit for bit.
        let input = tone(220.0, 20000);
        let mut x = input.clone();
        let mut t = Tremolo::new(sweep(LfoShape::Square, Some(1.0), &map, 4.0, 0.0), knob(0.0), 4096);
        run(&mut x, 4096, |x, c| t.process(x, c));
        assert_eq!(x, input);
    }

    #[test]
    fn at_180_degrees_the_sides_move_opposite_and_a_square_is_rounded() {
        let map = TempoMap::constant(120.0);
        let mut x = vec![[1.0, 1.0]; 48000];
        let mut t = Tremolo::new(sweep(LfoShape::Square, None, &map, 2.0, 180.0), knob(100.0), 4096);
        run(&mut x, 512, |x, c| t.process(x, c));
        // A square at 2 Hz: the left up for the first 12000 frames, the right
        // down, then the other way.
        assert!(x[6000][0] > 0.999 && x[6000][1] < 0.001, "{:?}", x[6000]);
        assert!(x[18000][0] < 0.001 && x[18000][1] > 0.999, "{:?}", x[18000]);
        // The jump at 12000 takes about a millisecond, not a frame.
        let steps = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f64::max);
        assert!(steps < 0.03, "{steps}");
        assert!(x[12000 + 48][0] > 0.2 && x[12000 + 48][0] < 0.5, "{}", x[12000 + 48][0]);
    }

    #[test]
    fn a_sample_and_hold_is_the_same_for_the_same_cycle() {
        let map = TempoMap::constant(120.0);
        let mut a = vec![[1.0, 1.0]; 96000];
        let mut b = a.clone();
        let mut t = Tremolo::new(sweep(LfoShape::SampleHold, Some(0.5), &map, 1.0, 0.0), knob(100.0), 4096);
        run(&mut a, 4096, |x, c| t.process(x, c));
        let mut t = Tremolo::new(sweep(LfoShape::SampleHold, Some(0.5), &map, 1.0, 0.0), knob(100.0), 4096);
        run(&mut b, 1000, |x, c| t.process(x, c));
        assert_eq!(a, b);
        // A level held through each eighth (12000 frames), not the same twice.
        let levels: Vec<f64> = (0..8).map(|k| a[k * 12000 + 6000][0]).collect();
        for k in 0..8 {
            assert!((a[k * 12000 + 9000][0] - levels[k]).abs() < 1e-9);
        }
        assert!(levels.windows(2).all(|w| (w[0] - w[1]).abs() > 1e-3), "{levels:?}");
    }

    #[test]
    fn a_phaser_held_at_a_frequency_nulls_it_and_dry_is_dry() {
        // Two stages turned to 1 kHz turn a 1 kHz tone half a cycle: at mix
        // 50 it is gone, while a tone far from it comes through.
        let map = TempoMap::constant(120.0);
        let phaser = |mix: f64| Phaser::new(sweep(LfoShape::Sine, None, &map, 0.5, 90.0), knob(1000.0), knob(1000.0), 2, knob(0.0), knob(mix), RATE, 4096);
        let mut x = tone(1000.0, 48000);
        let mut p = phaser(50.0);
        run(&mut x, 4096, |x, c| p.process(x, c));
        assert!(rms(&x[24000..], 0) < 1e-3, "{}", rms(&x[24000..], 0));
        let mut y = tone(100.0, 48000);
        let mut p = phaser(50.0);
        run(&mut y, 4096, |x, c| p.process(x, c));
        assert!(rms(&y[24000..], 0) > 0.6, "{}", rms(&y[24000..], 0));
        let input = tone(1000.0, 10000);
        let mut z = input.clone();
        let mut p = phaser(0.0);
        run(&mut z, 4096, |x, c| p.process(x, c));
        assert_eq!(z, input);
        // A sweep does not depend on blocks.
        let sweeping = || Phaser::new(sweep(LfoShape::Triangle, None, &map, 0.7, 90.0), knob(200.0), knob(4000.0), 6, knob(60.0), knob(50.0), RATE, 4096);
        let (mut a, mut b) = (tone(700.0, 48000), tone(700.0, 48000));
        let mut p = sweeping();
        run(&mut a, 4096, |x, c| p.process(x, c));
        let mut p = sweeping();
        run(&mut b, 777, |x, c| p.process(x, c));
        assert_eq!(a, b);
        assert!(a.iter().all(|f| f[0].is_finite() && f[0].abs() < 4.0));
    }

    #[test]
    fn a_flanger_held_at_a_delay_is_a_comb() {
        // A delay of 0.5 ms (24 frames) at mix 50 nulls 1 kHz, the first
        // notch, and passes 2 kHz.
        let map = TempoMap::constant(120.0);
        let flanger = |feedback: f64, mix: f64| Flanger::new(sweep(LfoShape::Sine, None, &map, 0.25, 90.0), knob(0.5), knob(0.0), knob(feedback), knob(mix), RATE, 4096);
        let mut x = tone(1000.0, 24000);
        let mut f = flanger(0.0, 50.0);
        run(&mut x, 4096, |x, c| f.process(x, c));
        assert!(rms(&x[1000..], 0) < 1e-9, "{}", rms(&x[1000..], 0));
        let mut y = tone(2000.0, 24000);
        let mut f = flanger(0.0, 50.0);
        run(&mut y, 4096, |x, c| f.process(x, c));
        assert!((rms(&y[1000..], 0) - 0.5f64.sqrt()).abs() < 1e-3, "{}", rms(&y[1000..], 0));
        // Positive feedback rings where the delay is whole cycles, three
        // times the input at 80; negative where it is half a cycle more,
        // twice the input, and turns the other down.
        let ring = |hz: f64, feedback: f64| {
            let mut x = tone(hz, 24000);
            let mut f = flanger(feedback, 50.0);
            run(&mut x, 4096, |x, c| f.process(x, c));
            rms(&x[12000..], 0) / 0.5f64.sqrt()
        };
        assert!((ring(2000.0, 80.0) - 3.0).abs() < 0.01, "{}", ring(2000.0, 80.0));
        assert!((ring(1000.0, -80.0) - 2.0).abs() < 0.01, "{}", ring(1000.0, -80.0));
        assert!(ring(2000.0, -80.0) < 0.8, "{}", ring(2000.0, -80.0));
        let input = tone(1000.0, 10000);
        let mut z = input.clone();
        let mut f = flanger(50.0, 0.0);
        run(&mut z, 4096, |x, c| f.process(x, c));
        assert_eq!(z, input);
        // A sweep, fed back, does not depend on blocks, and goes on from
        // another's state.
        let sweeping = || Flanger::new(sweep(LfoShape::Triangle, Some(2.0), &map, 0.25, 90.0), knob(1.0), knob(4.0), knob(70.0), knob(50.0), RATE, 4096);
        let (mut a, mut b) = (tone(500.0, 48000), tone(500.0, 48000));
        let mut f = sweeping();
        run(&mut a, 4096, |x, c| f.process(x, c));
        let mut f = sweeping();
        run(&mut b, 999, |x, c| f.process(x, c));
        assert_eq!(a, b);
        let mut c = tone(500.0, 48000);
        let mut f = sweeping();
        run(&mut c[..20000], 4096, |x, c| f.process(x, c));
        let mut g = sweeping();
        g.take_over(&mut f);
        let mut at = 20000;
        for chunk in c[20000..].chunks_mut(4096) {
            g.process(chunk, clock(at));
            at += chunk.len() as i64;
        }
        assert_eq!(a, c);
    }
}
