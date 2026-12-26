//! Convolution reverb with a seeded synthetic impulse response.
//!
//! The `diffuse` response is Gaussian noise shaped in the short-time Fourier
//! domain so each frequency decays exponentially, with a 3 ms raised-cosine
//! onset, a width control, a 12 dB/octave low cut, energy normalization per
//! channel and a predelay. Its noise comes from this file's own generator
//! rather than numpy's, so a response is statistically equivalent to the
//! first (Python) engine's and not sample-identical (D40).
//!
//! The other spaces change what is made before the width, the low cut, the
//! normalization and the predelay, which every space has. A hall, a room, a
//! chamber and a plate are the same shaped noise with their own onset and
//! their own decay at each frequency (a hall's lows longer, a plate's
//! shorter and its top brighter), and for all but the plate early
//! reflections: taps at seeded times in the space's first milliseconds,
//! softened by a one-pole lowpass at the damping and given their share of
//! the energy. A spring is a loop of the round trip along a coil, a chain
//! of first-order allpasses in it that delays the lows of each trip more
//! than the highs, a lowpass at the damping and the feedback that falls 60
//! dB in the decay time; two coils for each channel, with a little hiss.
//! A gated response is lowpassed noise held for the decay time, falling 6
//! dB, then cut over 15 ms.
//!
//! The noise generator: SplitMix64 expands the reverb's `seed` into the state
//! of xoshiro256++, whose outputs make uniform doubles from their top 53 bits.
//! Each pair of uniforms (u1 in (0, 1], u2 in [0, 1)) gives two normals by
//! Box–Muller, `sqrt(-2 ln u1) * (cos, sin)(2 pi u2)`. Channel 0 is drawn in
//! full, then channel 1.
//!
//! The convolution is non-uniformly partitioned: the first 64 taps run as a
//! direct filter, then blocks of 64, 256, 1024, 4096 and 16384 frames run as
//! overlap-save FFT convolutions, each covering the part of the response that
//! starts at least its own block length in. A block's result is then not
//! needed before the block is complete, so the reverb adds no latency. Blocks
//! of 256 frames and more cover the response from two block lengths in and
//! spread their work over the block that follows, in 64-frame slices counted
//! on the reverb's own input, so the load is even and the output does not
//! depend on the caller's blocks.

use crate::biquad::{butter, Cascade};
use crate::envelope::Knob;
use crate::{Clock, Frame};
use aaw_model::ReverbSpace;
use realfft::num_complex::Complex64;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f64::consts::PI;
use std::sync::Arc;

/// `exp(-DECAY_60DB * t / rt60)` falls 60 dB at t = rt60.
const DECAY_60DB: f64 = 3.0 * std::f64::consts::LN_10;

/// What shapes an impulse response.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub space: ReverbSpace,
    pub decay_seconds: f64,
    pub predelay_ms: f64,
    pub damping_hz: f64,
    pub lowcut_hz: f64,
    pub width_percent: f64,
    pub seed: u64,
    pub rate: u32,
}

impl Shape {
    /// The shape as bits, for use as a key: equal keys give equal responses.
    pub fn key(&self) -> [u64; 8] {
        [
            ReverbSpace::NAMES.iter().position(|n| *n == self.space.as_str()).unwrap_or(0) as u64,
            self.decay_seconds.to_bits(),
            self.predelay_ms.to_bits(),
            self.damping_hz.to_bits(),
            self.lowcut_hz.to_bits(),
            self.width_percent.to_bits(),
            self.seed,
            self.rate as u64,
        ]
    }
}

struct Noise {
    s: [u64; 4],
    spare: Option<f64>,
}

impl Noise {
    fn new(seed: u64) -> Noise {
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            z ^ (z >> 31)
        };
        Noise {
            s: [next(), next(), next(), next()],
            spare: None,
        }
    }

    /// xoshiro256++.
    fn bits(&mut self) -> u64 {
        let s = &mut self.s;
        let result = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    fn uniform(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        if let Some(z) = self.spare.take() {
            return z;
        }
        let (u1, u2) = (1.0 - self.uniform(), self.uniform());
        let r = (-2.0 * u1.ln()).sqrt();
        self.spare = Some(r * (2.0 * PI * u2).sin());
        r * (2.0 * PI * u2).cos()
    }
}

/// Shapes noise so each frequency decays exponentially, in `rt60(f)`
/// seconds. A short-time Fourier transform with a periodic Hann window of
/// 1024 frames every 256, zero-padded at both ends, as `scipy.signal.stft`
/// and `istft` make it.
fn shape_decay(noise: &[f64], rate: f64, rt60: impl Fn(f64) -> f64) -> Vec<f64> {
    const SEGMENT: usize = 1024;
    const HOP: usize = 256;
    let length = noise.len();
    let mut padded = vec![0.0; SEGMENT / 2];
    padded.extend_from_slice(noise);
    padded.resize(padded.len() + SEGMENT / 2, 0.0);
    let extra = (HOP - (padded.len() - SEGMENT) % HOP) % HOP;
    padded.resize(padded.len() + extra, 0.0);
    let window: Vec<f64> = (0..SEGMENT).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / SEGMENT as f64).cos()).collect();
    let mut planner = RealFftPlanner::<f64>::new();
    let (forward, inverse) = (planner.plan_fft_forward(SEGMENT), planner.plan_fft_inverse(SEGMENT));
    let mut segment = vec![0.0; SEGMENT];
    let mut spectrum = forward.make_output_vec();
    let rates: Vec<f64> = (0..spectrum.len())
        .map(|k| {
            let freq = k as f64 * rate / SEGMENT as f64;
            -DECAY_60DB / rt60(freq)
        })
        .collect();
    let mut sum = vec![0.0; padded.len()];
    let mut norm = vec![0.0; padded.len()];
    for j in 0..(padded.len() - SEGMENT) / HOP + 1 {
        let at = j * HOP;
        for (i, s) in segment.iter_mut().enumerate() {
            *s = padded[at + i] * window[i];
        }
        forward.process(&mut segment, &mut spectrum).expect("segment length");
        let time = at as f64 / rate;
        for (bin, per_second) in spectrum.iter_mut().zip(&rates) {
            *bin *= (per_second * time).exp();
        }
        // The first and last bins of a real signal's spectrum are real.
        spectrum[0].im = 0.0;
        spectrum[SEGMENT / 2].im = 0.0;
        inverse.process(&mut spectrum, &mut segment).expect("segment length");
        for i in 0..SEGMENT {
            sum[at + i] += segment[i] / SEGMENT as f64 * window[i];
            norm[at + i] += window[i] * window[i];
        }
    }
    (0..length)
        .map(|i| {
            let at = SEGMENT / 2 + i;
            if norm[at] > 1e-10 { sum[at] / norm[at] } else { sum[at] }
        })
        .collect()
}

/// A raised-cosine rise over the first `onset` frames.
fn rise(x: &mut [f64], onset: usize) {
    let onset = onset.min(x.len());
    for (i, v) in x[..onset].iter_mut().enumerate() {
        *v *= 0.5 - 0.5 * (PI * i as f64 / onset as f64).cos();
    }
}

/// The diffuse response's two channels: every frequency decaying from a 3 ms
/// onset, its decay time falling as 1/f above the damping.
fn diffuse(shape: &Shape) -> [Vec<f64>; 2] {
    let rate = shape.rate as f64;
    // The undamped tail reaches -90 dB.
    let length = (1.5 * shape.decay_seconds * rate).round_ties_even() as usize;
    let mut noise = Noise::new(shape.seed);
    let rt60 = |freq: f64| shape.decay_seconds * (shape.damping_hz / freq.max(1.0)).min(1.0);
    [0; 2].map(|_| {
        let raw: Vec<f64> = (0..length).map(|_| noise.normal()).collect();
        let mut shaped = shape_decay(&raw, rate, rt60);
        rise(&mut shaped, (0.003 * rate).round_ties_even() as usize);
        shaped
    })
}

/// A hall's, a room's, a chamber's or a plate's: early reflections, where
/// they are and their share of the energy; the tail's onset; and its decay
/// time under 250 Hz and its damping, against the shape's.
struct Space {
    reflections: usize,
    first_ms: f64,
    last_ms: f64,
    share: f64,
    onset_ms: f64,
    bass_ratio: f64,
    brightness: f64,
}

const HALL: Space = Space { reflections: 10, first_ms: 12.0, last_ms: 80.0, share: 0.15, onset_ms: 60.0, bass_ratio: 1.3, brightness: 1.0 };
const ROOM: Space = Space { reflections: 18, first_ms: 1.5, last_ms: 30.0, share: 0.4, onset_ms: 5.0, bass_ratio: 1.0, brightness: 1.0 };
const CHAMBER: Space = Space { reflections: 12, first_ms: 4.0, last_ms: 45.0, share: 0.25, onset_ms: 20.0, bass_ratio: 0.8, brightness: 0.7 };
const PLATE: Space = Space { reflections: 0, first_ms: 0.0, last_ms: 0.0, share: 0.0, onset_ms: 0.5, bass_ratio: 0.6, brightness: 1.6 };

/// A channel's noise filtered by `sections`.
fn filtered(x: &[f64], sections: Vec<crate::biquad::Section>) -> Vec<f64> {
    let mut frames: Vec<Frame> = x.iter().map(|v| [*v, 0.0]).collect();
    Cascade::new(sections).process(&mut frames);
    frames.iter().map(|f| f[0]).collect()
}

/// A one-pole lowpass at `hz`, in place.
fn soften(x: &mut [f64], hz: f64, rate: f64) {
    let a = (-2.0 * PI * hz.min(0.45 * rate) / rate).exp();
    let mut y = 0.0;
    for v in x.iter_mut() {
        y = (1.0 - a) * *v + a * y;
        *v = y;
    }
}

fn energy(x: &[f64]) -> f64 {
    x.iter().map(|v| v * v).sum()
}

/// The two channels of a space made as shaped noise with early reflections.
fn space(shape: &Shape, space: &Space) -> [Vec<f64>; 2] {
    let rate = shape.rate as f64;
    let damping = shape.damping_hz * space.brightness;
    let rt60 = |freq: f64| {
        let x = freq / 250.0;
        shape.decay_seconds * (damping / freq.max(1.0)).min(1.0) * (1.0 + (space.bass_ratio - 1.0) / (1.0 + x * x))
    };
    let length = (1.5 * shape.decay_seconds * space.bass_ratio.max(1.0) * rate).round_ties_even() as usize;
    let mut noise = Noise::new(shape.seed);
    // The reflections' own draws, so the tail's are the same whatever they are.
    let mut taps = Noise::new(shape.seed ^ 0x5245_464C_4543_5453);
    [0; 2].map(|_| {
        let raw: Vec<f64> = (0..length).map(|_| noise.normal()).collect();
        let mut tail = shape_decay(&raw, rate, rt60);
        rise(&mut tail, (space.onset_ms / 1000.0 * rate).round().max(1.0) as usize);
        if space.reflections == 0 {
            return tail;
        }
        let mut early = vec![0.0; length];
        for _ in 0..space.reflections {
            // Later ones come closer together, as a room's do.
            let ms = space.first_ms + (space.last_ms - space.first_ms) * taps.uniform().powf(0.7);
            let at = ((ms / 1000.0 * rate).round() as usize).min(length - 1);
            let sign = if taps.uniform() < 0.5 { -1.0 } else { 1.0 };
            early[at] += sign * (0.5 + 0.5 * taps.uniform()) * (space.first_ms / ms).sqrt();
        }
        soften(&mut early, damping, rate);
        let scale = (space.share / (1.0 - space.share) * energy(&tail) / energy(&early)).sqrt();
        for (t, e) in tail.iter_mut().zip(&early) {
            *t += scale * e;
        }
        tail
    })
}

/// Sections of the allpass chain in a spring's loop, and the frequency each
/// turns a quarter round at: under it a section delays by about `1 / (pi f)`,
/// 0.1 ms, and far over it hardly at all, so the lows of each trip come
/// about 10 ms after the highs, at every rate.
const COIL: usize = 100;
const COIL_HZ: f64 = 3200.0;

/// What delays a coil's loop beside its line, at `hz`: the chain of allpasses
/// with coefficient `c` and the one-pole lowpass with pole `lp`, in frames.
fn coil_delay(c: f64, lp: f64, hz: f64, rate: f64) -> f64 {
    let cos = (2.0 * PI * hz / rate).cos();
    let section = (1.0 - c * c) / (1.0 + c * c + 2.0 * c * cos);
    let lowpass = (lp * cos - lp * lp) / (1.0 - 2.0 * lp * cos + lp * lp);
    COIL as f64 * section + lowpass
}

/// A coil's response to an impulse: the loop of its round trip, `trip`
/// frames at 1 kHz, through the allpass chain and a lowpass at `damping_hz`,
/// fed back to fall 60 dB in `decay` seconds in the lows. The line is the
/// trip less what the chain and the lowpass delay at 1 kHz, so a trip there
/// takes `trip` frames; the lows take a little longer and the highs less.
/// The feedback is set by the loop's period at 0 Hz, where the lowpass
/// passes all of it, so the lows fall 60 dB in `decay`; each trip the
/// lowpass takes a little off the middle and more off the top, which fall
/// sooner, as the damping makes every space's top fall.
fn coil(trip: usize, decay: f64, damping_hz: f64, rate: f64, length: usize) -> Vec<f64> {
    let lp = (-2.0 * PI * damping_hz.min(0.45 * rate) / rate).exp();
    let t = (PI * COIL_HZ / rate).tan();
    let c = (t - 1.0) / (t + 1.0);
    let line_frames = (trip as f64 - coil_delay(c, lp, 1000.0, rate)).round().max(1.0) as usize;
    let period = line_frames as f64 + coil_delay(c, lp, 0.0, rate);
    let g = 10f64.powf(-3.0 * period / rate / decay);
    let mut line = vec![0.0; line_frames];
    let mut chain = [[0.0f64; 2]; COIL];
    let (mut y, mut w) = (0.0, 0);
    let mut out = vec![0.0; length];
    for (n, o) in out.iter_mut().enumerate() {
        let mut v = line[w];
        for s in chain.iter_mut() {
            let next = c * v + s[0] - c * s[1];
            (s[0], s[1]) = (v, next);
            v = next;
        }
        y = (1.0 - lp) * v + lp * y;
        *o = y;
        let impulse = if n == 0 { 1.0 } else { 0.0 };
        line[w] = impulse + g * y;
        w = (w + 1) % line_frames;
    }
    out
}

/// A spring tank's two channels, as the middle and the side the width
/// makes left and right of: two coils on each side, of seeded lengths near
/// 30 to 45 ms, with a hiss of a tenth of their energy, from 150 Hz to 5 kHz.
/// So at full width the left is its two coils, the right its own, and
/// narrowed every coil sounds in the middle.
fn spring(shape: &Shape) -> [Vec<f64>; 2] {
    let rate = shape.rate as f64;
    let length = (1.5 * shape.decay_seconds * rate).round_ties_even() as usize;
    let damping = shape.damping_hz.min(5000.0);
    let mut noise = Noise::new(shape.seed);
    let mut lengths = Noise::new(shape.seed ^ 0x5350_5249_4E47);
    let mut c = 0;
    let [left, right] = [0; 2].map(|_| {
        let mut out = vec![0.0; length];
        for ms in [[29.0, 37.0], [33.0, 43.0]][c] {
            let ms: f64 = ms + 4.0 * (lengths.uniform() - 0.5);
            let trip = (ms / 1000.0 * rate).round() as usize;
            for (o, v) in out.iter_mut().zip(coil(trip, shape.decay_seconds, damping, rate, length)) {
                *o += v;
            }
        }
        c += 1;
        let raw: Vec<f64> = (0..length).map(|_| noise.normal()).collect();
        // The hiss falls as the coils do at each frequency: the decay, and
        // what the loop's lowpass takes off each trip of about 35 ms.
        let lp = (-2.0 * PI * damping.min(0.45 * rate) / rate).exp();
        let mut hiss = shape_decay(&raw, rate, |freq| {
            let cos = (2.0 * PI * freq / rate).cos();
            let loss_db = -10.0 * ((1.0 - lp) * (1.0 - lp) / (1.0 - 2.0 * lp * cos + lp * lp)).log10();
            1.0 / (1.0 / shape.decay_seconds + loss_db / 60.0 / 0.035)
        });
        rise(&mut hiss, (0.003 * rate).round() as usize);
        let scale = (0.1 * energy(&out) / energy(&hiss)).sqrt();
        for (o, h) in out.iter_mut().zip(&hiss) {
            *o += scale * h;
        }
        let out = filtered(&out, butter(2, 150.0, true, rate));
        filtered(&out, butter(2, damping, false, rate))
    });
    let middle = left.iter().zip(&right).map(|(l, r)| 0.5 * (l + r)).collect();
    let side = left.iter().zip(&right).map(|(l, r)| 0.5 * (l - r)).collect();
    [middle, side]
}

/// A gated reverb's two channels: noise lowpassed at the damping, rising
/// over 2 ms, held for the decay time as it falls 6 dB, then cut over 15 ms.
fn gated(shape: &Shape) -> [Vec<f64>; 2] {
    let rate = shape.rate as f64;
    let hold = (shape.decay_seconds * rate).round() as usize;
    let fade = (0.015 * rate).round() as usize;
    let mut noise = Noise::new(shape.seed);
    [0; 2].map(|_| {
        let raw: Vec<f64> = (0..hold + fade).map(|_| noise.normal()).collect();
        let mut x = filtered(&raw, butter(2, shape.damping_hz.min(0.45 * rate), false, rate));
        rise(&mut x, (0.002 * rate).round() as usize);
        for (i, v) in x.iter_mut().enumerate() {
            let held = 10f64.powf(-6.0 / 20.0 * (i.min(hold) as f64 / hold as f64));
            let cut = if i < hold { 1.0 } else { 0.5 + 0.5 * (PI * (i - hold) as f64 / fade as f64).cos() };
            *v *= held * cut;
        }
        x
    })
}

/// The stereo impulse response of a shape, energy-normalized per channel.
pub fn impulse_response(shape: &Shape) -> Vec<Frame> {
    let rate = shape.rate as f64;
    let channels = match shape.space {
        ReverbSpace::Diffuse => diffuse(shape),
        ReverbSpace::Hall => space(shape, &HALL),
        ReverbSpace::Room => space(shape, &ROOM),
        ReverbSpace::Chamber => space(shape, &CHAMBER),
        ReverbSpace::Plate => space(shape, &PLATE),
        ReverbSpace::Spring => spring(shape),
        ReverbSpace::Gated => gated(shape),
    };
    let length = channels[0].len();
    let width = shape.width_percent / 100.0;
    let mut ir: Vec<Frame> = (0..length)
        .map(|i| [channels[0][i] + width * channels[1][i], channels[0][i] - width * channels[1][i]])
        .collect();
    Cascade::new(butter(2, shape.lowcut_hz, true, rate)).process(&mut ir);
    for c in 0..2 {
        let energy = ir.iter().map(|f| f[c] * f[c]).sum::<f64>().sqrt();
        if energy > 0.0 {
            for f in ir.iter_mut() {
                f[c] /= energy;
            }
        }
    }
    let predelay = (shape.predelay_ms * rate / 1000.0).round_ties_even() as usize;
    let mut out = vec![[0.0; 2]; predelay];
    out.extend(ir);
    out
}

/// Taps run as a direct filter, and the frames in a slice of spread work.
const HEAD: usize = 64;
/// Block lengths of the partition levels.
const BLOCKS: [usize; 5] = [64, 256, 1024, 4096, 16384];

/// Where a level's part of the response starts.
fn level_start(level: usize) -> usize {
    if level == 0 { BLOCKS[0] } else { 2 * BLOCKS[level] }
}

struct LevelKernel {
    block: usize,
    parts: usize,
    /// Per channel, each partition's spectrum: `parts` rows of `block + 1` bins.
    spectra: [Vec<Complex64>; 2],
    forward: Arc<dyn RealToComplex<f64>>,
    inverse: Arc<dyn ComplexToReal<f64>>,
}

/// An impulse response prepared for convolution. Shared by every reverb with
/// the same shape and kept between compiles.
pub struct Kernel {
    shape: Shape,
    /// The first taps, reversed, per channel; empty when they are all zero.
    head: [Vec<f64>; 2],
    levels: Vec<LevelKernel>,
    frames: usize,
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Kernel({:?}, {} frames)", self.shape, self.frames)
    }
}

impl Kernel {
    pub fn new(shape: Shape) -> Kernel {
        Kernel::from_response(shape, &impulse_response(&shape))
    }

    /// A kernel for any response; `shape` names it.
    pub fn from_response(shape: Shape, ir: &[Frame]) -> Kernel {
        let tap = |i: usize, c: usize| ir.get(i).map_or(0.0, |f| f[c]);
        let head: [Vec<f64>; 2] = [0, 1].map(|c| {
            let taps: Vec<f64> = (0..HEAD).rev().map(|i| tap(i, c)).collect();
            if taps.iter().all(|x| *x == 0.0) { Vec::new() } else { taps }
        });
        let mut planner = RealFftPlanner::<f64>::new();
        let mut levels = Vec::new();
        for (level, &block) in BLOCKS.iter().enumerate() {
            let start = level_start(level);
            if ir.len() <= start {
                break;
            }
            let end = BLOCKS.get(level + 1).map_or(ir.len(), |_| level_start(level + 1).min(ir.len()));
            let parts = (end - start).div_ceil(block);
            let forward = planner.plan_fft_forward(2 * block);
            let inverse = planner.plan_fft_inverse(2 * block);
            let spectra = [0, 1].map(|c| {
                let mut all = Vec::with_capacity(parts * (block + 1));
                let mut time = vec![0.0; 2 * block];
                let mut spectrum = forward.make_output_vec();
                for k in 0..parts {
                    time.fill(0.0);
                    for (i, t) in time[..block].iter_mut().enumerate() {
                        let at = start + k * block + i;
                        *t = if at < end { tap(at, c) } else { 0.0 };
                    }
                    forward.process(&mut time, &mut spectrum).expect("block length");
                    all.extend_from_slice(&spectrum);
                }
                all
            });
            levels.push(LevelKernel {
                block,
                parts,
                spectra,
                forward,
                inverse,
            });
        }
        Kernel {
            shape,
            head,
            levels,
            frames: ir.len(),
        }
    }

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// The response's length in frames.
    pub fn frames(&self) -> usize {
        self.frames
    }
}

struct LevelState {
    /// Spectra of the last `parts` input windows, newest at `newest`.
    line: Vec<Complex64>,
    newest: usize,
    /// The block being played and the one being computed.
    current: Vec<Frame>,
    result: Vec<Frame>,
    sums: [Vec<Complex64>; 2],
    done: usize,
    time: Vec<f64>,
    forward_scratch: Vec<Complex64>,
    inverse_scratch: Vec<Complex64>,
}

/// A convolution in progress: the input's history and each level's work.
pub struct Convolver {
    kernel: Arc<Kernel>,
    /// The mono input, in a ring as long as the largest transform.
    input: Vec<f64>,
    /// The last `HEAD` inputs, twice, so the direct filter reads a straight run.
    recent: Vec<f64>,
    count: u64,
    levels: Vec<LevelState>,
}

impl Convolver {
    pub fn new(kernel: Arc<Kernel>) -> Convolver {
        Convolver::staggered(kernel, 0)
    }

    /// A convolver whose blocks end `slices` slices of work away from those of
    /// one made with `new`. The convolution is the same; several reverbs given
    /// different numbers do their transforms at different times, which keeps
    /// the load of any one callback down.
    pub fn staggered(kernel: Arc<Kernel>, slices: usize) -> Convolver {
        let levels: Vec<LevelState> = kernel
            .levels
            .iter()
            .map(|k| LevelState {
                line: vec![Complex64::new(0.0, 0.0); k.parts * (k.block + 1)],
                newest: 0,
                current: vec![[0.0; 2]; k.block],
                result: vec![[0.0; 2]; k.block],
                sums: [0, 1].map(|_| vec![Complex64::new(0.0, 0.0); k.block + 1]),
                done: 0,
                time: vec![0.0; 2 * k.block],
                forward_scratch: k.forward.make_scratch_vec(),
                inverse_scratch: k.inverse.make_scratch_vec(),
            })
            .collect();
        let ring = kernel.levels.last().map_or(2 * HEAD, |k| 2 * k.block);
        Convolver {
            input: vec![0.0; ring],
            recent: vec![0.0; 2 * HEAD],
            count: (slices * HEAD) as u64,
            levels,
            kernel,
        }
    }

    pub fn kernel(&self) -> &Arc<Kernel> {
        &self.kernel
    }

    /// The wet frame for one more input frame.
    #[inline]
    pub fn tick(&mut self, x: f64) -> Frame {
        let ring = self.input.len();
        let at = (self.count % ring as u64) as usize;
        self.input[at] = x;
        let p = (self.count % HEAD as u64) as usize;
        self.recent[p] = x;
        self.recent[p + HEAD] = x;
        let mut wet = [0.0; 2];
        for c in 0..2 {
            let head = &self.kernel.head[c];
            if !head.is_empty() {
                let run = &self.recent[p + 1..p + 1 + HEAD];
                wet[c] = head.iter().zip(run).map(|(h, x)| h * x).sum();
            }
        }
        for (k, s) in self.kernel.levels.iter().zip(&self.levels) {
            let f = s.current[(self.count % k.block as u64) as usize];
            wet[0] += f[0];
            wet[1] += f[1];
        }
        self.count += 1;
        if self.count % HEAD as u64 == 0 {
            self.boundary();
        }
        wet
    }

    /// The work due each `HEAD` frames of input.
    fn boundary(&mut self) {
        let kernel = self.kernel.clone();
        for (level, k) in kernel.levels.iter().enumerate() {
            let phase = (self.count % k.block as u64) as usize / HEAD;
            let slices = k.block / HEAD;
            if slices == 1 {
                // The first level's block is needed at once.
                self.transform(level, k);
                self.accumulate(level, k, k.parts);
                self.invert(level, k, 0);
                self.invert(level, k, 1);
                let s = &mut self.levels[level];
                std::mem::swap(&mut s.current, &mut s.result);
            } else if phase == 0 {
                let s = &mut self.levels[level];
                std::mem::swap(&mut s.current, &mut s.result);
                self.transform(level, k);
            } else if phase == slices - 2 {
                self.invert(level, k, 0);
            } else if phase == slices - 1 {
                self.invert(level, k, 1);
            } else {
                self.accumulate(level, k, (k.parts * phase).div_ceil(slices - 3));
            }
        }
    }

    /// Takes the spectrum of the last two blocks of input into the level's line.
    fn transform(&mut self, level: usize, k: &LevelKernel) {
        let ring = self.input.len();
        let s = &mut self.levels[level];
        let n = 2 * k.block;
        let start = ((self.count + ring as u64 - n as u64 % ring as u64) % ring as u64) as usize;
        for (i, t) in s.time.iter_mut().enumerate() {
            *t = self.input[(start + i) % ring];
        }
        s.newest = (s.newest + 1) % k.parts;
        let bins = k.block + 1;
        let slot = &mut s.line[s.newest * bins..(s.newest + 1) * bins];
        let _ = k.forward.process_with_scratch(&mut s.time, slot, &mut s.forward_scratch);
        for sum in &mut s.sums {
            sum.fill(Complex64::new(0.0, 0.0));
        }
        s.done = 0;
    }

    /// Adds partitions' products to the sums until `target` are done.
    fn accumulate(&mut self, level: usize, k: &LevelKernel, target: usize) {
        let s = &mut self.levels[level];
        let bins = k.block + 1;
        while s.done < target.min(k.parts) {
            let part = s.done;
            let window = (s.newest + k.parts - part) % k.parts;
            let x = &s.line[window * bins..(window + 1) * bins];
            for c in 0..2 {
                let h = &k.spectra[c][part * bins..(part + 1) * bins];
                for ((sum, x), h) in s.sums[c].iter_mut().zip(x).zip(h) {
                    *sum += x * h;
                }
            }
            s.done += 1;
        }
    }

    /// Turns a channel's sum into its half of the next block.
    fn invert(&mut self, level: usize, k: &LevelKernel, channel: usize) {
        self.accumulate(level, k, k.parts);
        let s = &mut self.levels[level];
        let sum = &mut s.sums[channel];
        sum[0].im = 0.0;
        sum[k.block].im = 0.0;
        let _ = k.inverse.process_with_scratch(sum, &mut s.time, &mut s.inverse_scratch);
        let scale = 1.0 / (2 * k.block) as f64;
        for (out, t) in s.result.iter_mut().zip(&s.time[k.block..]) {
            out[channel] = t * scale;
        }
    }
}

/// Mono-in, stereo-out convolution with a kernel, mixed with the input.
pub struct Reverb {
    convolver: Convolver,
    pub mix: Knob,
    mixes: Vec<f64>,
}

impl Reverb {
    /// `stagger` sets this reverb's work apart from that of others; see
    /// `Convolver::staggered`.
    pub fn new(kernel: Arc<Kernel>, mix: Knob, max_block: usize, stagger: usize) -> Reverb {
        Reverb {
            convolver: Convolver::staggered(kernel, stagger),
            mix,
            mixes: vec![0.0; max_block],
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        self.mix.fill(clock.frame, clock.step, &mut self.mixes[..n]);
        for (frame, mix) in x.iter_mut().zip(&self.mixes[..n]) {
            let mix = mix / 100.0;
            let wet = self.convolver.tick((frame[0] + frame[1]) / 2.0);
            *frame = [frame[0] * (1.0 - mix) + wet[0] * mix, frame[1] * (1.0 - mix) + wet[1] * mix];
        }
    }

    /// Continues `old`'s tail, when it has the same response.
    pub fn take_over(&mut self, old: &mut Reverb) {
        if old.convolver.kernel.shape.key() != self.convolver.kernel.shape.key() {
            return;
        }
        std::mem::swap(&mut self.convolver, &mut old.convolver);
        self.mix.take_over(&old.mix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Param;

    fn shape() -> Shape {
        Shape {
            space: ReverbSpace::Diffuse,
            decay_seconds: 1.5,
            predelay_ms: 10.0,
            damping_hz: 6000.0,
            lowcut_hz: 100.0,
            width_percent: 100.0,
            seed: 0,
            rate: 48000,
        }
    }

    /// Seconds to fall 60 dB, from the slope of the backward-integrated energy
    /// between -5 and -35 dB, in the band between two frequencies.
    fn decay_time(ir: &[Frame], low: f64, high: f64) -> f64 {
        let mut band: Vec<Frame> = ir.to_vec();
        Cascade::new(butter(4, low, true, 48000.0)).process(&mut band);
        Cascade::new(butter(4, high, false, 48000.0)).process(&mut band);
        let mut energy: Vec<f64> = band.iter().map(|f| f[0] * f[0]).collect();
        for i in (0..energy.len() - 1).rev() {
            energy[i] += energy[i + 1];
        }
        let db = |i: usize| 10.0 * (energy[i] / energy[0]).log10();
        let first = (0..energy.len()).find(|i| db(*i) <= -5.0).unwrap();
        let last = (0..energy.len()).find(|i| db(*i) <= -35.0).unwrap();
        (last - first) as f64 / 48000.0 * 2.0
    }

    #[test]
    fn the_response_has_its_decay_damping_predelay_and_energy() {
        let s = Shape {
            decay_seconds: 2.0,
            predelay_ms: 20.0,
            damping_hz: 3000.0,
            ..shape()
        };
        let ir = impulse_response(&s);
        assert_eq!(ir.len(), 960 + 144000);
        let mid = decay_time(&ir, 700.0, 1400.0);
        assert!((mid / 2.0 - 1.0).abs() < 0.1, "{mid}");
        // Above the damping frequency the decay time falls as 1/f.
        assert!(decay_time(&ir, 8000.0, 12000.0) < 0.5 * mid);
        assert!(ir[..960].iter().all(|f| *f == [0.0; 2]));
        assert!(ir[960..1500].iter().any(|f| f[0].abs() > 1e-3));
        for c in 0..2 {
            let energy: f64 = ir.iter().map(|f| f[c] * f[c]).sum();
            assert!((energy - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn the_response_is_seeded_and_width_decorrelates() {
        let a = impulse_response(&shape());
        assert_eq!(a, impulse_response(&shape()));
        assert_ne!(a, impulse_response(&Shape { seed: 1, ..shape() }));
        let dot = |x: &[Frame]| x.iter().map(|f| f[0] * f[1]).sum::<f64>();
        assert!(dot(&a).abs() < 0.1, "{}", dot(&a));
        let mono = impulse_response(&Shape {
            width_percent: 0.0,
            ..shape()
        });
        assert!(mono.iter().all(|f| f[0] == f[1]));
    }

    #[test]
    fn the_low_cut_removes_low_end() {
        let low = |hz: f64| {
            let ir = impulse_response(&Shape { lowcut_hz: hz, ..shape() });
            let mut band = ir.clone();
            Cascade::new(butter(4, 80.0, false, 48000.0)).process(&mut band);
            band.iter().map(|f| f[0] * f[0]).sum::<f64>()
        };
        assert!(low(400.0) < low(20.0) / 30.0);
    }

    /// A response that exercises every level, and its exact convolution with a
    /// few impulses.
    fn random_response(frames: usize) -> Vec<Frame> {
        let mut noise = Noise::new(3);
        (0..frames).map(|i| [noise.normal() * (-(i as f64) / 30000.0).exp(), noise.normal()]).collect()
    }

    #[test]
    fn the_convolution_is_exact_and_adds_no_latency() {
        let ir = random_response(70000);
        let kernel = Arc::new(Kernel::from_response(shape(), &ir));
        assert_eq!(kernel.levels.len(), 5);
        let impulses = [(0usize, 1.0), (1, -0.5), (63, 0.25), (64, 2.0), (5000, -1.5), (40000, 0.75), (41000, 1.0)];
        let n = 120000;
        let mut input = vec![0.0; n];
        for (at, gain) in impulses {
            input[at] = gain;
        }
        // Wherever its blocks fall on the input.
        for stagger in [0, 37, 255] {
            let mut convolver = Convolver::staggered(kernel.clone(), stagger);
            let wet: Vec<Frame> = input.iter().map(|x| convolver.tick(*x)).collect();
            let mut worst = 0.0f64;
            for (i, w) in wet.iter().enumerate() {
                for c in 0..2 {
                    let expected: f64 = impulses.iter().filter(|(at, _)| *at <= i && i - at < ir.len()).map(|(at, gain)| gain * ir[i - at][c]).sum();
                    worst = worst.max((w[c] - expected).abs());
                }
            }
            assert!(worst < 1e-12, "stagger {stagger}: {worst}");
        }
    }

    #[test]
    fn the_reverb_does_not_depend_on_blocks_and_a_dry_mix_is_the_input() {
        let kernel = Arc::new(Kernel::new(Shape {
            decay_seconds: 0.4,
            predelay_ms: 0.0,
            ..shape()
        }));
        let mut noise = Noise::new(8);
        let x: Vec<Frame> = (0..30000).map(|_| [noise.normal() * 0.1, noise.normal() * 0.1]).collect();
        let clock = Clock {
            frame: 0,
            step: 1,
            total: 1 << 40,
        };
        let reverb = |mix: f64| Reverb::new(kernel.clone(), Knob::new(Param::fixed(mix), 240), 4096, 0);
        let mut whole = x.clone();
        let mut r = reverb(40.0);
        for chunk in whole.chunks_mut(4096) {
            r.process(chunk, clock);
        }
        let mut pieces = x.clone();
        let mut r = reverb(40.0);
        let (mut at, mut size) = (0, 1);
        while at < pieces.len() {
            let n = size.min(pieces.len() - at);
            r.process(&mut pieces[at..at + n], clock);
            at += n;
            size = size * 3 % 1021 + 1;
        }
        assert_eq!(whole, pieces);
        assert!(whole.iter().zip(&x).any(|(a, b)| a != b));
        let mut dry = x.clone();
        reverb(0.0).process(&mut dry[..4096], clock);
        assert_eq!(&dry[..4096], &x[..4096]);
    }

    #[test]
    fn steady_noise_keeps_its_level() {
        let kernel = Arc::new(Kernel::new(Shape {
            decay_seconds: 1.0,
            ..shape()
        }));
        let mut noise = Noise::new(5);
        let mut convolver = Convolver::new(kernel);
        let (mut dry, mut wet) = (0.0, 0.0);
        for i in 0..4 * 48000 {
            let x = noise.normal() * 0.1;
            let w = convolver.tick(x);
            if i >= 2 * 48000 {
                dry += x * x;
                wet += w[0] * w[0];
            }
        }
        let db = 10.0 * (wet / dry).log10();
        assert!(db.abs() < 0.5, "{db} dB");
    }

    fn spaced(space: ReverbSpace, decay_seconds: f64) -> Vec<Frame> {
        impulse_response(&Shape { space, decay_seconds, predelay_ms: 0.0, ..shape() })
    }

    /// The share of a channel's energy in its first `ms`.
    fn early_share(ir: &[Frame], ms: f64) -> f64 {
        let at = (ms * 48.0) as usize;
        ir[..at].iter().map(|f| f[0] * f[0]).sum::<f64>() / ir.iter().map(|f| f[0] * f[0]).sum::<f64>()
    }

    #[test]
    fn each_space_decays_in_its_time_and_is_seeded_and_normalized() {
        use ReverbSpace::*;
        for space in [Hall, Room, Chamber, Plate] {
            let ir = spaced(space, 2.0);
            let mid = decay_time(&ir, 700.0, 1400.0);
            assert!((mid / 2.0 - 1.0).abs() < 0.1, "{space:?}: {mid}");
        }
        // A spring's decay is its lows', in every length; its middle falls a
        // little sooner, its top much sooner.
        for decay in [1.0, 4.0, 8.0] {
            let ir = spaced(Spring, decay);
            let (low, mid, top) = (decay_time(&ir, 150.0, 400.0), decay_time(&ir, 700.0, 1400.0), decay_time(&ir, 3000.0, 4500.0));
            assert!((low / decay - 1.0).abs() < 0.1, "{decay}: lows {low}");
            assert!(mid < low && mid > 0.6 * decay, "{decay}: middle {mid}");
            assert!(top < mid, "{decay}: top {top} against {mid}");
        }
        for space in ReverbSpace::NAMES.iter().skip(1).map(|_| ()).zip([Hall, Room, Chamber, Plate, Spring, Gated]).map(|(_, s)| s) {
            let a = spaced(space, 1.0);
            assert_eq!(a, spaced(space, 1.0), "{space:?}");
            assert_ne!(a, impulse_response(&Shape { space, decay_seconds: 1.0, predelay_ms: 0.0, seed: 1, ..shape() }), "{space:?}");
            for c in 0..2 {
                let energy: f64 = a.iter().map(|f| f[c] * f[c]).sum();
                assert!((energy - 1.0).abs() < 1e-9, "{space:?}");
            }
            // The two channels are their own.
            let dot = a.iter().map(|f| f[0] * f[1]).sum::<f64>();
            assert!(dot.abs() < 0.3, "{space:?}: {dot}");
        }
        // Each space is another response.
        assert_ne!(spaced(Hall, 1.0), spaced(Diffuse, 1.0));
        assert_ne!(spaced(Room, 1.0), spaced(Chamber, 1.0));
    }

    #[test]
    fn a_room_answers_at_once_and_a_hall_builds() {
        use ReverbSpace::*;
        let (room, hall, plate) = (spaced(Room, 1.0), spaced(Hall, 2.0), spaced(Plate, 2.0));
        // A room's reflections are a large share of it in its first 30 ms; a
        // hall has little in its first 10, and a plate is dense from the start.
        assert!(early_share(&room, 30.0) > 0.4, "{}", early_share(&room, 30.0));
        assert!(early_share(&hall, 10.0) < 0.003, "{}", early_share(&hall, 10.0));
        assert!(early_share(&plate, 10.0) > 3.0 * early_share(&hall, 10.0));
        // The reflections are taps standing out of the noise: the room's
        // loudest frame in its first 30 ms is far over the tail's level there.
        let peak = room[..1440].iter().map(|f| f[0].abs()).fold(0.0, f64::max);
        let rms = (room[2400..4800].iter().map(|f| f[0] * f[0]).sum::<f64>() / 2400.0).sqrt();
        assert!(peak > 6.0 * rms, "{peak} {rms}");
    }

    #[test]
    fn a_halls_lows_last_longer_and_a_plates_shorter() {
        use ReverbSpace::*;
        let ratio = |space| {
            let ir = spaced(space, 2.0);
            decay_time(&ir, 100.0, 200.0) / decay_time(&ir, 700.0, 1400.0)
        };
        assert!(ratio(Hall) > 1.15, "{}", ratio(Hall));
        assert!(ratio(Plate) < 0.8, "{}", ratio(Plate));
        assert!((ratio(Diffuse) - 1.0).abs() < 0.12, "{}", ratio(Diffuse));
        // A plate is brighter than a chamber, at the same damping.
        let top = |space| decay_time(&spaced(space, 2.0), 6000.0, 9000.0);
        assert!(top(Plate) > 1.3 * top(Chamber), "{} {}", top(Plate), top(Chamber));
    }

    #[test]
    fn a_gated_response_holds_then_stops() {
        let ir = spaced(ReverbSpace::Gated, 0.3);
        // Held for 0.3 s and cut over 15 ms, then nothing.
        assert_eq!(ir.len(), 14400 + 720);
        // Its level in each 50 ms of the hold is within 7 dB of the first.
        let level = |from: usize| ir[from..from + 2400].iter().map(|f| f[0] * f[0]).sum::<f64>();
        for at in [2400, 4800, 7200, 9600, 12000] {
            let db = 10.0 * (level(at) / level(0)).log10();
            assert!(db > -7.0 && db < 1.0, "{at}: {db}");
        }
        assert!(ir[14400 + 700..].iter().all(|f| f[0].abs() < 1e-3 * level(0).sqrt()));
    }

    #[test]
    fn a_coils_trip_is_its_length_at_1_khz_and_its_spread_the_same_at_every_rate() {
        // Where in its first echo a band's energy is, on average, in ms.
        let centre = |rate: f64, trip_ms: f64, low: f64, high: f64| {
            let trip = (trip_ms / 1000.0 * rate).round() as usize;
            let mut band: Vec<Frame> = coil(trip, 2.0, 5000.0, rate, 3 * trip).into_iter().map(|v| [v, 0.0]).collect();
            Cascade::new(butter(4, low, true, rate)).process(&mut band);
            Cascade::new(butter(4, high, false, rate)).process(&mut band);
            // The first echo, from half a trip to a trip and a half.
            let part = &band[trip / 2..3 * trip / 2];
            let e: f64 = part.iter().map(|f| f[0] * f[0]).sum();
            (trip / 2) as f64 / rate * 1000.0 + part.iter().enumerate().map(|(i, f)| i as f64 * f[0] * f[0]).sum::<f64>() / e / rate * 1000.0
        };
        for rate in [44100.0, 48000.0, 96000.0] {
            // The middle comes round in the trip, so the feedback is right for it.
            let middle = centre(rate, 30.0, 800.0, 1250.0);
            assert!((middle - 30.0).abs() < 1.5, "{rate}: {middle} ms");
            // The lows trail the highs by about 8 ms, whatever the rate.
            let spread = centre(rate, 30.0, 200.0, 400.0) - centre(rate, 30.0, 2500.0, 4000.0);
            assert!(spread > 6.0 && spread < 10.0, "{rate}: {spread} ms");
        }
    }

    #[test]
    fn a_dark_long_spring_still_dies_away() {
        // At the lowest damping the feedback that makes up the lowpass's loss
        // is held under 1, and the tail falls.
        let ir = impulse_response(&Shape { space: ReverbSpace::Spring, decay_seconds: 4.0, damping_hz: 500.0, predelay_ms: 0.0, ..shape() });
        assert!(ir.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
        let last: f64 = ir[ir.len() - 4800..].iter().map(|f| f[0] * f[0]).sum();
        assert!(last < 1e-6, "{last}");
    }

    #[test]
    fn a_narrow_spring_keeps_all_four_coils() {
        // Mono, a spring is both sides' coils; the 43 ms one is the right's,
        // and only its first echo is between 40.5 and 45.5 ms at 1 kHz.
        let at = |width: f64, c: usize, from: f64, to: f64| {
            let mut band = impulse_response(&Shape { space: ReverbSpace::Spring, decay_seconds: 2.0, predelay_ms: 0.0, width_percent: width, ..shape() });
            Cascade::new(butter(4, 800.0, true, 48000.0)).process(&mut band);
            Cascade::new(butter(4, 1250.0, false, 48000.0)).process(&mut band);
            band[(from * 48.0) as usize..(to * 48.0) as usize].iter().map(|f| f[c] * f[c]).sum::<f64>() / (to - from)
        };
        assert!(at(0.0, 0, 40.5, 45.5) > 5.0 * at(0.0, 0, 46.0, 52.0));
        // At full width it is the right's alone.
        assert!(at(100.0, 1, 40.5, 45.5) > 5.0 * at(100.0, 0, 40.5, 45.5));
    }

    #[test]
    fn a_spring_waits_for_its_first_echo() {
        let ir = spaced(ReverbSpace::Spring, 2.0);
        // The shortest trip is 27 ms at 1 kHz and its highs come about 9 ms
        // sooner: before 15 ms there is only the hiss.
        let between = |from: f64, to: f64| ir[(from * 48.0) as usize..(to * 48.0) as usize].iter().map(|f| f[0] * f[0]).sum::<f64>();
        assert!(between(0.0, 15.0) < 0.1 * between(27.0, 67.0), "{} {}", between(0.0, 15.0), between(27.0, 67.0));
    }
}
