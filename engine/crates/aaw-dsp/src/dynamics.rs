//! The compressor, the de-esser, the gate, an equalizer's dynamic bands and
//! the limiter.

use crate::biquad::{butter, Cascade};
use crate::envelope::Knob;
use crate::gauge::{peak, Hopper};
use crate::svf::{band_tuning, Trap, Tuning};
use crate::truepeak::{Between, REACH};
use aaw_model::{BandShape, CompressorCharacter};
use crate::{Clock, Frame};

/// Limiter smoothing sums fixed-point dB, so sums do not depend on blocks.
const FIXED: f64 = (1u64 << 24) as f64;

/// How far under its ceiling a limiter on a true peak aims. Where the gain
/// moves across the samples a point between them is read from, the point
/// comes out a little off the gain times what it was: on noise far over the
/// ceiling by up to 0.001 dB with a look-ahead of 3 ms and 0.004 with 1 ms.
pub const TRUE_PEAK_MARGIN_DB: f64 = 0.01;

/// The louder channel in dB; negative infinity for silence.
#[inline]
fn peak_db(f: Frame) -> f64 {
    20.0 * f[0].abs().max(f[1].abs()).log10()
}

/// How much a device took off over some frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reduction {
    pub max: f64,
    pub sum: f64,
    pub over_1db: u64,
    pub frames: u64,
}

impl Reduction {
    #[inline]
    fn add(&mut self, db: f64) {
        self.max = self.max.max(db);
        self.sum += db;
        self.over_1db += u64::from(db > 1.0);
        self.frames += 1;
    }

    /// Takes in what another stretch of frames measured.
    fn join(&mut self, other: &Reduction) {
        self.max = self.max.max(other.max);
        self.sum += other.sum;
        self.over_1db += other.over_1db;
        self.frames += other.frames;
    }

    pub fn mean(&self) -> f64 {
        self.sum / self.frames.max(1) as f64
    }

    pub fn fraction_over_1db(&self) -> f64 {
        self.over_1db as f64 / self.frames.max(1) as f64
    }
}

/// A device's gain reduction over the output frames inside the session:
/// the whole of it, and each stretch between the edges a render asked for,
/// from which a section's is read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reductions {
    pub whole: Reduction,
    /// Timeline frames, rising, and the reduction between each and the next.
    edges: Vec<i64>,
    parts: Vec<Reduction>,
    /// The stretch the last frame fell in or after.
    at: usize,
}

impl Reductions {
    /// Measures each stretch between these timeline frames apart as well, in
    /// whatever order they come. A render asks before it starts; nothing
    /// played live does.
    pub fn split(&mut self, edges: &[i64]) {
        self.edges = edges.to_vec();
        self.edges.sort_unstable();
        self.edges.dedup();
        self.parts = vec![Reduction::default(); self.edges.len().saturating_sub(1)];
        self.at = 0;
    }

    #[inline]
    pub(crate) fn record(&mut self, db: f64, output_frame: i64, clock: &Clock) {
        if clock.step == 1 && output_frame >= 0 && output_frame < clock.total {
            self.whole.add(db);
            if !self.parts.is_empty() {
                if output_frame < self.edges[self.at] {
                    self.at = 0;
                }
                while self.at + 1 < self.parts.len() && output_frame >= self.edges[self.at + 1] {
                    self.at += 1;
                }
                if output_frame >= self.edges[self.at] && output_frame < self.edges[self.at + 1] {
                    self.parts[self.at].add(db);
                }
            }
        }
    }

    /// The reduction over the frames from `start` to `end`, both of them
    /// edges given to `split`.
    pub fn within(&self, start: i64, end: i64) -> Reduction {
        let mut out = Reduction::default();
        for (part, edges) in self.parts.iter().zip(self.edges.windows(2)) {
            if edges[0] >= start && edges[1] <= end {
                out.join(part);
            }
        }
        out
    }
}

/// `y[n] = max(x[n], decay * y[n-1])`: reduction falls by a factor of e each
/// release time.
#[derive(Clone, Copy, Debug)]
struct ReleaseHold {
    decay: f64,
    held: f64,
}

impl ReleaseHold {
    fn new(release_frames: f64) -> ReleaseHold {
        ReleaseHold {
            decay: (-1.0 / release_frames.max(1e-9)).exp(),
            held: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        self.held = x.max(self.held * self.decay);
        self.held
    }
}

/// The static settings of a compressor.
#[derive(Clone, Copy, Debug)]
pub struct CompressorSettings {
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub knee_db: f64,
    /// A second-order Butterworth highpass on what the detector hears.
    pub detector_highpass_hz: Option<f64>,
    pub character: CompressorCharacter,
}

/// What a VCA character's RMS detector averages over.
const RMS_MS: f64 = 10.0;
/// An opto character's slow stage: the share of the reduction it can hold,
/// how long it takes to build up to it while compressing, and how many times
/// slower than `release_ms` it lets go.
const OPTO_SHARE: f64 = 0.5;
const OPTO_CHARGE_MS: f64 = 1000.0;
const OPTO_SLOW: f64 = 25.0;
/// Over how many dB past the threshold a vari-mu's ratio rises toward its own:
/// it is 63% of the way there this far over, 86% twice as far.
const VARI_MU_WIDTH_DB: f64 = 4.0;
/// Where the DC blocker after the even harmonics sits.
const COLOR_DC_HZ: f64 = 10.0;
/// How fast the compressed signal's peak, which the color is measured
/// against when it is over the threshold, falls back.
const COLOR_RELEASE_MS: f64 = 150.0;

/// A character's harmonics, as amounts of an even and an odd curve on the
/// compressed signal measured against the larger of the threshold and its
/// own peak: with nothing taken off, and what each dB taken off adds, up to
/// 20.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Color {
    even: f64,
    even_per_db: f64,
    odd: f64,
    odd_per_db: f64,
}

impl Color {
    fn of(character: CompressorCharacter) -> Option<Color> {
        match character {
            CompressorCharacter::Clean | CompressorCharacter::Vca => None,
            CompressorCharacter::Fet => Some(Color { even: 0.016, even_per_db: 0.0032, odd: 0.05, odd_per_db: 0.022 }),
            CompressorCharacter::Opto => Some(Color { even: 0.016, even_per_db: 0.0008, odd: 0.0, odd_per_db: 0.0 }),
            CompressorCharacter::VariMu => Some(Color { even: 0.03, even_per_db: 0.006, odd: 0.005, odd_per_db: 0.001 }),
        }
    }
}

/// Stereo-linked compressor: soft-knee static curve, release hold, attack
/// pole. With a key, the key's level sets the reduction. The detector hears
/// through its highpass when it has one; the mix blends the compressed signal
/// with the input. Its character changes the detector (an RMS one for a VCA),
/// the curve (a vari-mu's ratio rises with the level), the release (an opto's
/// slows the longer it compressed) and adds color: even and odd harmonics of
/// the compressed signal, against the threshold so they do not depend on the
/// level the track sits at, growing with the reduction. Clean and VCA have no
/// color, and clean is the compressor it was before characters.
#[derive(Clone, Debug)]
pub struct Compressor {
    character: CompressorCharacter,
    slope: f64,
    knee: f64,
    alpha: f64,
    hold: ReleaseHold,
    /// The attack pole's state.
    z: f64,
    detector: Option<Cascade>,
    /// A VCA's mean square of each channel, and its pole.
    mean_square: [f64; 2],
    rms_pole: f64,
    /// An opto's slow stage, how fast it builds and how fast it lets go.
    slow: f64,
    charge: f64,
    slow_decay: f64,
    color: Option<Color>,
    /// The compressed signal's peak, held and falling by `env_decay`.
    env: f64,
    env_decay: f64,
    /// The DC blocker's pole, and its last input and output per channel.
    dc_pole: f64,
    dc_in: [f64; 2],
    dc_out: [f64; 2],
    pub threshold: Knob,
    pub makeup: Knob,
    pub mix: Knob,
    thresholds: Vec<f64>,
    makeups: Vec<f64>,
    mixes: Vec<f64>,
    pub reduction: Reductions,
    /// The hops its panel draws, when it is watched.
    pub hopper: Hopper,
}

impl Compressor {
    pub fn new(s: CompressorSettings, threshold: Knob, makeup: Knob, mix: Knob, rate: f64, max_block: usize) -> Compressor {
        let attack = s.attack_ms * rate / 1000.0;
        let pole = |ms: f64| (-1000.0 / (ms * rate)).exp();
        Compressor {
            character: s.character,
            slope: 1.0 - 1.0 / s.ratio,
            knee: s.knee_db,
            alpha: if attack > 0.0 { (-1.0 / attack).exp() } else { 0.0 },
            hold: ReleaseHold::new(s.release_ms * rate / 1000.0),
            z: 0.0,
            detector: s.detector_highpass_hz.map(|hz| Cascade::new(butter(2, hz, true, rate))),
            mean_square: [0.0; 2],
            rms_pole: pole(RMS_MS),
            slow: 0.0,
            charge: 1.0 - pole(OPTO_CHARGE_MS),
            slow_decay: pole(OPTO_SLOW * s.release_ms),
            color: Color::of(s.character),
            env: 0.0,
            env_decay: pole(COLOR_RELEASE_MS),
            dc_pole: (-2.0 * std::f64::consts::PI * COLOR_DC_HZ / rate).exp(),
            dc_in: [0.0; 2],
            dc_out: [0.0; 2],
            threshold,
            makeup,
            mix,
            thresholds: vec![0.0; max_block],
            makeups: vec![0.0; max_block],
            mixes: vec![0.0; max_block],
            reduction: Reductions::default(),
            hopper: Hopper::default(),
        }
    }

    #[inline]
    fn curve(&self, level: f64, threshold: f64) -> f64 {
        if !level.is_finite() {
            return 0.0;
        }
        let over = level - threshold;
        if self.character == CompressorCharacter::VariMu {
            // The slope rises from none at the threshold toward the ratio's,
            // as 1 - exp(-over / width): the knee is its own.
            let w = VARI_MU_WIDTH_DB;
            return if over > 0.0 { self.slope * (over - w * (1.0 - (-over / w).exp())) } else { 0.0 };
        }
        let mut r = if over > 0.0 { over * self.slope } else { 0.0 };
        if self.knee > 0.0 && over.abs() <= self.knee / 2.0 {
            let x = over + self.knee / 2.0;
            r = self.slope * (x * x) / (2.0 * self.knee);
        }
        r
    }

    /// The level the detector reads: the louder channel's sample peak, or
    /// for a VCA the louder channel's mean square over `RMS_MS`, each
    /// channel's its own so that a wide stereo signal reads as either side
    /// does, read so that a steady sine is at its peak as the peak detector
    /// reads it.
    #[inline]
    fn level(&mut self, heard: Frame) -> f64 {
        if self.character == CompressorCharacter::Vca {
            for (ms, x) in self.mean_square.iter_mut().zip(heard) {
                *ms = x * x + self.rms_pole * (*ms - x * x);
            }
            10.0 * (2.0 * self.mean_square[0].max(self.mean_square[1])).log10()
        } else {
            peak_db(heard)
        }
    }

    pub fn process(&mut self, x: &mut [Frame], key: Option<&[Frame]>, clock: Clock) {
        let n = x.len();
        self.threshold.fill(clock.frame, clock.step, &mut self.thresholds[..n]);
        self.makeup.fill(clock.frame, clock.step, &mut self.makeups[..n]);
        self.mix.fill(clock.frame, clock.step, &mut self.mixes[..n]);
        let watched = self.hopper.on(&clock);
        for i in 0..n {
            let mut heard = key.map_or(x[i], |k| k[i]);
            if let Some(d) = &mut self.detector {
                heard = d.tick(heard);
            }
            let level = self.level(heard);
            let mut reduction = self.hold.tick(self.curve(level, self.thresholds[i]));
            if self.character == CompressorCharacter::Opto {
                // The cell holds part of what it took off for longer the
                // longer it took it off: a short peak lets go at the release,
                // a long passage over the threshold slowly.
                let target = OPTO_SHARE * reduction;
                self.slow = if target > self.slow { self.slow + (target - self.slow) * self.charge } else { self.slow * self.slow_decay };
                reduction = reduction.max(self.slow);
            }
            if self.alpha != 0.0 {
                reduction = (1.0 - self.alpha) * reduction + self.z;
                self.z = self.alpha * reduction;
            }
            self.reduction.record(reduction, clock.frame + i as i64 * clock.step, &clock);
            let gain = 10f64.powf((self.makeups[i] - reduction) / 20.0);
            let mix = self.mixes[i] / 100.0;
            match self.color {
                None => {
                    // The input and the compressed signal summed, as one
                    // gain: the compressor has no latency. At 100 it is the
                    // gain exactly.
                    let gain = 1.0 - mix + mix * gain;
                    x[i] = [x[i][0] * gain, x[i][1] * gain];
                }
                Some(c) => {
                    // The compressed signal against the threshold after
                    // makeup, or against its own peak when that is higher:
                    // under the threshold the color fades with the level,
                    // and over it, or with a key, the curves never reach past
                    // 1, so they color it and do not turn it down.
                    let wet = [x[i][0] * gain, x[i][1] * gain];
                    self.env = peak(wet).max(self.env * self.env_decay);
                    let reference = 10f64.powf((self.thresholds[i] + self.makeups[i]) / 20.0).max(self.env);
                    let db = reduction.clamp(0.0, 20.0);
                    let (even, odd) = (c.even + c.even_per_db * db, c.odd + c.odd_per_db * db);
                    for ch in 0..2 {
                        let u = wet[ch] / reference;
                        let e = even * u * u / (1.0 + u * u);
                        let blocked = e - self.dc_in[ch] + self.dc_pole * self.dc_out[ch];
                        self.dc_in[ch] = e;
                        self.dc_out[ch] = blocked;
                        let wet = reference * (u + blocked - odd * (u - u.tanh()));
                        x[i][ch] = (1.0 - mix) * x[i][ch] + mix * wet;
                    }
                }
            }
            if watched {
                self.hopper.add(peak(heard), peak(x[i]), reduction, self.thresholds[i]);
            }
        }
    }

    /// Continues from `old`'s detector state; the levels glide to their own.
    pub fn take_over(&mut self, old: &Compressor) {
        self.hold.held = old.hold.held;
        self.z = old.z;
        self.mean_square = old.mean_square;
        self.slow = old.slow;
        self.env = old.env;
        self.dc_in = old.dc_in;
        self.dc_out = old.dc_out;
        if let (Some(new), Some(was)) = (&mut self.detector, &old.detector) {
            new.take_over(was);
        }
        self.threshold.take_over(&old.threshold);
        self.makeup.take_over(&old.makeup);
        self.mix.take_over(&old.mix);
    }
}

/// A de-esser's attack and release: the compressor's detector, fast enough
/// for an ess's first milliseconds, and back within a few tens of
/// milliseconds so the vowel after it keeps its top.
const DE_ESSER_ATTACK_MS: f64 = 1.0;
const DE_ESSER_RELEASE_MS: f64 = 30.0;

/// The static settings of a de-esser.
#[derive(Clone, Copy, Debug)]
pub struct DeEsserSettings {
    pub frequency_hz: f64,
    /// The top alone, as a high shelf, or the whole signal.
    pub split: bool,
    /// What the detector hears in place of the output.
    pub listen: bool,
}

/// A high shelf whose gain may move every sample: Simper's trapezoidal
/// state-variable filter, whose two states stay near signal level as the
/// gain moves. At 0 dB it passes its input exactly, whatever its state.
#[derive(Clone, Debug)]
struct Shelf {
    /// `tan(pi f / rate)`.
    tan: f64,
    /// The gain in dB it is tuned for, and its tuning (g, k, m0, m1, m2).
    db: f64,
    tuning: [f64; 5],
    /// The two integrator states, per channel.
    state: [[f64; 2]; 2],
}

impl Shelf {
    fn new(frequency_hz: f64, rate: f64) -> Shelf {
        let tan = (std::f64::consts::PI * frequency_hz.min(rate * 0.45) / rate).tan();
        let mut shelf = Shelf { tan, db: f64::NAN, tuning: [0.0; 5], state: [[0.0; 2]; 2] };
        shelf.tune(0.0);
        shelf
    }

    #[inline]
    fn tune(&mut self, db: f64) {
        if db == self.db {
            return;
        }
        self.db = db;
        let a = 10f64.powf(db / 40.0);
        let k = std::f64::consts::SQRT_2;
        self.tuning = [self.tan * a.sqrt(), k, a * a, k * (1.0 - a) * a, 1.0 - a * a];
    }

    #[inline]
    fn tick(&mut self, x: Frame) -> Frame {
        let [g, k, m0, m1, m2] = self.tuning;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * g * a1);
        let mut y = [0.0; 2];
        for c in 0..2 {
            let [ic1, ic2] = self.state[c];
            let v3 = x[c] - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            self.state[c] = [2.0 * v1 - ic1, 2.0 * v2 - ic2];
            y[c] = if m1 == 0.0 && m2 == 0.0 { x[c] } else { m0 * x[c] + m1 * v1 + m2 * v2 };
        }
        y
    }
}

/// A de-esser: the signal over `frequency_hz`, through a fourth-order
/// Butterworth highpass, heard by the compressor's stereo-linked peak
/// detector against the threshold, and what passes it turned down, by the
/// range at most: the band held at the threshold up to there. Split, the
/// reduction is a high shelf's whose middle is `frequency_hz`; wide, it is
/// the whole signal's. With no latency; a signal that never reaches the
/// threshold passes bit for bit.
#[derive(Clone, Debug)]
pub struct DeEsser {
    settings: DeEsserSettings,
    detector: Cascade,
    shelf: Shelf,
    alpha: f64,
    hold: ReleaseHold,
    /// The attack pole's state.
    z: f64,
    pub threshold: Knob,
    pub range: Knob,
    thresholds: Vec<f64>,
    ranges: Vec<f64>,
    pub reduction: Reductions,
    /// The hops its panel draws, when it is watched.
    pub hopper: Hopper,
}

impl DeEsser {
    pub fn new(settings: DeEsserSettings, threshold: Knob, range: Knob, rate: f64, max_block: usize) -> DeEsser {
        DeEsser {
            settings,
            detector: Cascade::new(butter(4, settings.frequency_hz.min(rate * 0.45), true, rate)),
            shelf: Shelf::new(settings.frequency_hz, rate),
            alpha: (-1000.0 / (DE_ESSER_ATTACK_MS * rate)).exp(),
            hold: ReleaseHold::new(DE_ESSER_RELEASE_MS * rate / 1000.0),
            z: 0.0,
            threshold,
            range,
            thresholds: vec![0.0; max_block],
            ranges: vec![0.0; max_block],
            reduction: Reductions::default(),
            hopper: Hopper::default(),
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        self.threshold.fill(clock.frame, clock.step, &mut self.thresholds[..n]);
        self.range.fill(clock.frame, clock.step, &mut self.ranges[..n]);
        let watched = self.hopper.on(&clock);
        for i in 0..n {
            let band = self.detector.tick(x[i]);
            let level = peak_db(band);
            let over = if level.is_finite() { (level - self.thresholds[i]).clamp(0.0, self.ranges[i].max(0.0)) } else { 0.0 };
            let held = self.hold.tick(over);
            let reduction = (1.0 - self.alpha) * held + self.z;
            self.z = self.alpha * reduction;
            self.reduction.record(reduction, clock.frame + i as i64 * clock.step, &clock);
            let out = if self.settings.split {
                self.shelf.tune(-reduction);
                self.shelf.tick(x[i])
            } else if reduction > 0.0 {
                let gain = 10f64.powf(-reduction / 20.0);
                [x[i][0] * gain, x[i][1] * gain]
            } else {
                x[i]
            };
            x[i] = if self.settings.listen { band } else { out };
            if watched {
                self.hopper.add(peak(band), peak(x[i]), reduction, self.thresholds[i]);
            }
        }
    }

    /// Continues from `old`'s detector and shelf; the levels glide to their own.
    pub fn take_over(&mut self, old: &DeEsser) {
        self.detector.take_over(&old.detector);
        self.shelf.state = old.shelf.state;
        self.hold.held = old.hold.held;
        self.z = old.z;
        self.threshold.take_over(&old.threshold);
        self.range.take_over(&old.range);
    }
}

/// The static settings of a gate.
#[derive(Clone, Copy, Debug)]
pub struct GateSettings {
    pub attack_ms: f64,
    pub hold_ms: f64,
    pub release_ms: f64,
    pub hysteresis_db: f64,
    /// Second-order Butterworth filters on what the detector hears.
    pub detector_highpass_hz: Option<f64>,
    pub detector_lowpass_hz: Option<f64>,
}

/// A gate: the compressor's stereo-linked peak detector, on its input or a
/// key, through an optional highpass and lowpass. It opens when the level
/// reaches the threshold, stays open while the level is within the
/// hysteresis under it, and starts to close once the level has stayed further
/// under for the hold. How open it is moves from 0 to 1 at the attack's rate
/// and back at the release's, and the gain is the range times what is left
/// closed, in dB: fully open it passes its input bit for bit. It starts
/// closed, with no latency.
#[derive(Clone, Debug)]
pub struct Gate {
    /// How far it opens and closes each frame, as a share of the way.
    opening: f64,
    closing: f64,
    hold: u64,
    hysteresis: f64,
    detector: Option<Cascade>,
    openness: f64,
    /// Whether the level has reached the threshold since it last fell away.
    open: bool,
    /// Frames the level may still stay under before it starts to close.
    left: u64,
    pub threshold: Knob,
    pub range: Knob,
    thresholds: Vec<f64>,
    ranges: Vec<f64>,
    pub reduction: Reductions,
    /// The hops its panel draws, when it is watched.
    pub hopper: Hopper,
}

impl Gate {
    pub fn new(s: GateSettings, threshold: Knob, range: Knob, rate: f64, max_block: usize) -> Gate {
        let step = |ms: f64| {
            let frames = ms * rate / 1000.0;
            if frames > 1.0 { 1.0 / frames } else { 1.0 }
        };
        let mut sections = Vec::new();
        if let Some(hz) = s.detector_highpass_hz {
            sections.extend(butter(2, hz.min(rate * 0.45), true, rate));
        }
        if let Some(hz) = s.detector_lowpass_hz {
            sections.extend(butter(2, hz.min(rate * 0.45), false, rate));
        }
        Gate {
            opening: step(s.attack_ms),
            closing: step(s.release_ms),
            hold: (s.hold_ms * rate / 1000.0).round() as u64,
            hysteresis: s.hysteresis_db,
            detector: (!sections.is_empty()).then(|| Cascade::new(sections)),
            openness: 0.0,
            open: false,
            left: 0,
            threshold,
            range,
            thresholds: vec![0.0; max_block],
            ranges: vec![0.0; max_block],
            reduction: Reductions::default(),
            hopper: Hopper::default(),
        }
    }

    pub fn process(&mut self, x: &mut [Frame], key: Option<&[Frame]>, clock: Clock) {
        let n = x.len();
        self.threshold.fill(clock.frame, clock.step, &mut self.thresholds[..n]);
        self.range.fill(clock.frame, clock.step, &mut self.ranges[..n]);
        let watched = self.hopper.on(&clock);
        for i in 0..n {
            let mut heard = key.map_or(x[i], |k| k[i]);
            if let Some(d) = &mut self.detector {
                heard = d.tick(heard);
            }
            let level = peak_db(heard);
            let threshold = self.thresholds[i];
            if level >= threshold {
                self.open = true;
                self.left = self.hold;
            } else if self.open {
                if level >= threshold - self.hysteresis {
                    self.left = self.hold;
                } else if self.left > 0 {
                    self.left -= 1;
                } else {
                    self.open = false;
                }
            }
            self.openness = if self.open { (self.openness + self.opening).min(1.0) } else { (self.openness - self.closing).max(0.0) };
            let reduction = self.ranges[i].max(0.0) * (1.0 - self.openness);
            self.reduction.record(reduction, clock.frame + i as i64 * clock.step, &clock);
            if reduction > 0.0 {
                let gain = 10f64.powf(-reduction / 20.0);
                x[i] = [x[i][0] * gain, x[i][1] * gain];
            }
            if watched {
                self.hopper.add(peak(heard), peak(x[i]), reduction, threshold);
            }
        }
    }

    /// Continues from `old`'s detector and how open it was; the levels glide
    /// to their own.
    pub fn take_over(&mut self, old: &Gate) {
        if let (Some(new), Some(was)) = (&mut self.detector, &old.detector) {
            new.take_over(was);
        }
        self.openness = old.openness;
        self.open = old.open;
        self.left = old.left.min(self.hold);
        self.threshold.take_over(&old.threshold);
        self.range.take_over(&old.range);
    }
}

/// One dynamic band of an equalizer: a bell or a shelf whose gain is
/// `gain` plus how far what it hears is over its threshold, up to `range`,
/// signed by `sign`.
#[derive(Clone, Debug)]
pub struct DynamicBand {
    pub shape: BandShape,
    /// 1 for a lift, -1 for a cut, and the most it moves in dB.
    pub sign: f64,
    pub range: f64,
    pub freq: Knob,
    pub gain: Knob,
    pub q: Knob,
    pub threshold: Knob,
}

/// A band as it runs: its knobs' values for a block, what it hears through,
/// the section it moves and the detector's state.
#[derive(Clone, Debug)]
struct Moving {
    band: DynamicBand,
    values: [Vec<f64>; 4],
    detector: Trap,
    heard_at: (f64, f64),
    filter: Trap,
    tuned_at: (f64, f64, f64),
    hold: ReleaseHold,
    z: f64,
}

/// An equalizer's dynamic bands, run after its static ones, each hearing
/// its own shape of the input or a key: the compressor's stereo-linked peak
/// detector, held at the threshold by the band's movement, with the
/// equalizer's attack and release. What it records is the most any band
/// moved, cut or lift.
#[derive(Clone, Debug)]
pub struct DynamicBands {
    bands: Vec<Moving>,
    rate: f64,
    alpha: f64,
    pub reduction: Reductions,
}

/// The detector of a band of this shape: a band-pass with a 0 dB peak at a
/// bell's frequency and q, a lowpass at a low shelf's, a highpass at a high
/// shelf's.
fn detector(shape: BandShape, freq_hz: f64, q: f64, rate: f64) -> Tuning {
    let g = (std::f64::consts::PI * freq_hz.min(rate * 0.45) / rate).tan();
    match shape {
        BandShape::LowShelf => [g, std::f64::consts::SQRT_2, 0.0, 0.0, 1.0],
        BandShape::HighShelf => {
            let k = std::f64::consts::SQRT_2;
            [g, k, 1.0, -k, -1.0]
        }
        _ => {
            let k = 1.0 / q;
            [g, k, 0.0, k, 0.0]
        }
    }
}

impl DynamicBands {
    pub fn new(bands: Vec<DynamicBand>, attack_ms: f64, release_ms: f64, rate: f64, max_block: usize) -> DynamicBands {
        let attack = attack_ms * rate / 1000.0;
        let bands = bands
            .into_iter()
            .map(|band| Moving {
                band,
                values: std::array::from_fn(|_| vec![0.0; max_block]),
                detector: Trap::new([0.0; 5]),
                heard_at: (f64::NAN, f64::NAN),
                filter: Trap::new([0.0; 5]),
                tuned_at: (f64::NAN, f64::NAN, f64::NAN),
                hold: ReleaseHold::new(release_ms * rate / 1000.0),
                z: 0.0,
            })
            .collect();
        DynamicBands {
            bands,
            rate,
            alpha: if attack > 0.0 { (-1.0 / attack).exp() } else { 0.0 },
            reduction: Reductions::default(),
        }
    }

    /// Moves `x` through the bands in turn; each hears `heard`, the
    /// equalizer's input or its key, for the same frames.
    pub fn process(&mut self, x: &mut [Frame], heard: &[Frame], clock: Clock) {
        let n = x.len();
        for m in &mut self.bands {
            let [f, g, q, t] = &mut m.values;
            m.band.freq.fill(clock.frame, clock.step, &mut f[..n]);
            m.band.gain.fill(clock.frame, clock.step, &mut g[..n]);
            m.band.q.fill(clock.frame, clock.step, &mut q[..n]);
            m.band.threshold.fill(clock.frame, clock.step, &mut t[..n]);
        }
        for i in 0..n {
            let mut most: f64 = 0.0;
            let mut y = x[i];
            for m in &mut self.bands {
                let (f, gain, q, threshold) = (m.values[0][i], m.values[1][i], m.values[2][i], m.values[3][i]);
                if m.heard_at != (f, q) {
                    m.heard_at = (f, q);
                    m.detector.tuning = detector(m.band.shape, f, q, self.rate);
                }
                let level = peak_db(m.detector.tick(heard[i]));
                let over = if level.is_finite() { (level - threshold).clamp(0.0, m.band.range) } else { 0.0 };
                let mut moved = m.hold.tick(over);
                if self.alpha != 0.0 {
                    moved = (1.0 - self.alpha) * moved + m.z;
                    m.z = self.alpha * moved;
                }
                most = most.max(moved);
                let db = gain + m.band.sign * moved;
                if m.tuned_at != (f, db, q) {
                    m.tuned_at = (f, db, q);
                    m.filter.tuning = band_tuning(m.band.shape, f.min(self.rate * 0.45), db, q, self.rate);
                }
                y = m.filter.tick(y);
            }
            x[i] = y;
            self.reduction.record(most, clock.frame + i as i64 * clock.step, &clock);
        }
    }

    /// Continues from `old`'s bands, one for one; the values glide to their own.
    pub fn take_over(&mut self, old: &DynamicBands) {
        if old.bands.len() != self.bands.len() {
            return;
        }
        for (new, was) in self.bands.iter_mut().zip(&old.bands) {
            new.detector.state = was.detector.state;
            new.filter.state = was.filter.state;
            new.hold.held = was.hold.held;
            new.z = was.z;
            new.band.freq.take_over(&was.band.freq);
            new.band.gain.take_over(&was.band.gain);
            new.band.q.take_over(&was.band.q);
            new.band.threshold.take_over(&was.band.threshold);
        }
    }
}

/// Look-ahead brickwall limiter, on sample peaks or on the level between
/// the samples.
///
/// Required reduction is maximized over the look-ahead window, held with the
/// release, then averaged over the same window in fixed point. Every average
/// therefore covers the peak it protects, so no output sample exceeds the
/// ceiling. The look-ahead is the device's latency.
///
/// On a true peak, a frame's level is the highest of the sample and the
/// three points up to the next, as a render's report estimates them. Those
/// points read the samples from `REACH - 1` before to `REACH` after, so the
/// window is that much longer either way and the audio that much later:
/// each average over those samples then covers the peak, the gain is the
/// same across them when the peak stands alone, and the points come out at
/// the ceiling.
#[derive(Clone, Debug)]
pub struct Limiter {
    ceiling: f64,
    lookahead: usize,
    /// Frames the audio is late by, and frames before the last over which
    /// required reduction is maximized: the look-ahead, and what a true
    /// peak's points take.
    delay: usize,
    between: Option<Between>,
    hold: ReleaseHold,
    /// The last `delay` input frames.
    audio: Vec<Frame>,
    at: usize,
    /// Candidates for the window's maximum: required reduction and the input
    /// frame it came at, in falling order of reduction.
    window: Vec<(f64, u64)>,
    head: usize,
    count: usize,
    /// The last `lookahead + 1` held reductions in fixed point, and their sum.
    held: Vec<i64>,
    sum: i64,
    slot: usize,
    frames: u64,
    pub reduction: Reductions,
    /// The ceiling as set, which a true peak aims a little under.
    ceiling_db: f64,
    /// The hops its panel draws, when it is watched.
    pub hopper: Hopper,
}

impl Limiter {
    pub fn latency(lookahead_ms: f64, rate: f64, true_peak: bool) -> usize {
        let lookahead = ((lookahead_ms * rate / 1000.0).round_ties_even() as usize).max(1);
        lookahead + if true_peak { 2 * REACH - 1 } else { 0 }
    }

    pub fn new(ceiling_db: f64, release_ms: f64, lookahead_ms: f64, true_peak: bool, rate: f64) -> Limiter {
        let n = Limiter::latency(lookahead_ms, rate, false);
        let delay = Limiter::latency(lookahead_ms, rate, true_peak);
        Limiter {
            ceiling: ceiling_db - if true_peak { TRUE_PEAK_MARGIN_DB } else { 0.0 },
            lookahead: n,
            delay,
            between: true_peak.then(Between::new),
            hold: ReleaseHold::new(release_ms * rate / 1000.0),
            audio: vec![[0.0; 2]; delay],
            at: 0,
            window: vec![(0.0, 0); delay + 2],
            head: 0,
            count: 0,
            held: vec![0; n + 1],
            sum: 0,
            slot: 0,
            frames: 0,
            reduction: Reductions::default(),
            ceiling_db,
            hopper: Hopper::default(),
        }
    }

    /// The largest required reduction among the last `delay + 1` frames.
    #[inline]
    fn window_max(&mut self, required: f64) -> f64 {
        let size = self.window.len();
        while self.count > 0 && self.window[(self.head + self.count - 1) % size].0 <= required {
            self.count -= 1;
        }
        self.window[(self.head + self.count) % size] = (required, self.frames);
        self.count += 1;
        if self.window[self.head].1 + (self.delay as u64) < self.frames {
            self.head = (self.head + 1) % size;
            self.count -= 1;
        }
        self.window[self.head].0
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = self.lookahead;
        let watched = self.hopper.on(&clock);
        for (i, frame) in x.iter_mut().enumerate() {
            let heard = match &mut self.between {
                Some(between) => between.tick(*frame),
                None => peak(*frame),
            };
            let level = 20.0 * heard.log10();
            let required = (level - self.ceiling).max(0.0);
            let needed = self.window_max(required);
            let held = (self.hold.tick(needed) * FIXED).ceil() as i64;
            self.sum += held - self.held[self.slot];
            self.held[self.slot] = held;
            self.slot = (self.slot + 1) % (n + 1);
            let reduction = self.sum as f64 / (n + 1) as f64 / FIXED;
            let delayed = std::mem::replace(&mut self.audio[self.at], *frame);
            self.at = (self.at + 1) % self.delay;
            self.frames += 1;
            self.reduction.record(reduction, clock.frame + i as i64 * clock.step - self.delay as i64, &clock);
            let gain = 10f64.powf(-reduction / 20.0);
            *frame = [delayed[0] * gain, delayed[1] * gain];
            if watched {
                self.hopper.add(heard, peak(*frame), reduction, self.ceiling_db);
            }
        }
    }

    /// Continues from `old`'s state, when it is as late and reads the same
    /// peaks.
    pub fn take_over(&mut self, old: &mut Limiter) {
        if old.lookahead != self.lookahead || old.between.is_some() != self.between.is_some() {
            return;
        }
        std::mem::swap(&mut self.audio, &mut old.audio);
        std::mem::swap(&mut self.window, &mut old.window);
        std::mem::swap(&mut self.held, &mut old.held);
        if let (Some(new), Some(was)) = (&mut self.between, &old.between) {
            new.take_over(was);
        }
        self.at = old.at;
        self.head = old.head;
        self.count = old.count;
        self.sum = old.sum;
        self.slot = old.slot;
        self.frames = old.frames;
        self.hold.held = old.hold.held;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Param;
    use std::f64::consts::PI;

    fn clock() -> Clock {
        Clock {
            frame: 0,
            step: 1,
            total: 1 << 40,
        }
    }

    fn sine(amplitude: f64, n: usize) -> Vec<Frame> {
        (0..n)
            .map(|i| {
                let x = amplitude * (2.0 * PI * 997.0 * i as f64 / 48000.0).sin();
                [x, x]
            })
            .collect()
    }

    fn compressor(threshold: f64, ratio: f64, knee: f64, makeup: f64) -> Compressor {
        let settings = CompressorSettings {
            detector_highpass_hz: None,
            ratio,
            attack_ms: 1.0,
            release_ms: 100.0,
            knee_db: knee,
            character: CompressorCharacter::Clean,
        };
        Compressor::new(settings, Knob::new(Param::fixed(threshold), 240), Knob::new(Param::fixed(makeup), 240), Knob::new(Param::fixed(100.0), 240), 48000.0, 4096)
    }

    /// A -18 dB, 4:1 compressor with no knee, its detector highpass and mix.
    fn parallel(detector_highpass_hz: Option<f64>, mix: f64) -> Compressor {
        let settings = CompressorSettings {
            detector_highpass_hz,
            ratio: 4.0,
            attack_ms: 1.0,
            release_ms: 100.0,
            knee_db: 0.0,
            character: CompressorCharacter::Clean,
        };
        let fixed = |v| Knob::new(Param::fixed(v), 240);
        Compressor::new(settings, fixed(-18.0), fixed(0.0), fixed(mix), 48000.0, 4096)
    }

    fn tone(hz: f64, amplitude: f64, n: usize) -> Vec<Frame> {
        (0..n)
            .map(|i| {
                let x = amplitude * (2.0 * PI * hz * i as f64 / 48000.0).sin();
                [x, x]
            })
            .collect()
    }

    fn run(c: &mut Compressor, x: &mut [Frame]) {
        for chunk in x.chunks_mut(4096) {
            c.process(chunk, None, clock());
        }
    }

    fn peak(x: &[Frame]) -> f64 {
        x.iter().fold(0.0, |m, f| m.max(f[0].abs()).max(f[1].abs()))
    }

    #[test]
    fn the_mix_blends_the_compressed_signal_with_the_input() {
        // -6 dBFS, 12 dB over the threshold at 4:1: the compressed signal is
        // at -15 dBFS.
        let input = sine(0.5011872336272722, 48000);
        let (dry, wet) = (0.5011872336272722, amplitude(-15.0));
        for (mix, want) in [(100.0, wet), (50.0, 0.5 * dry + 0.5 * wet), (0.0, dry)] {
            let mut x = input.clone();
            let mut c = parallel(None, mix);
            run(&mut c, &mut x);
            let got = peak(&x[24000..]);
            assert!((20.0 * (got / want).log10()).abs() < 0.1, "{mix}: {got} against {want}");
            // The detector works the same whatever the mix.
            assert!((c.reduction.whole.max - 9.0).abs() < 0.05, "{mix}");
        }
        // With nothing of the compressed signal, the input comes out as it was.
        let mut x = input.clone();
        run(&mut parallel(None, 0.0), &mut x);
        assert_eq!(x, input);
    }

    #[test]
    fn the_detector_highpass_lets_the_low_end_through_uncompressed() {
        // A 40 Hz sine 12 dB over the threshold drives the compressor, a
        // little under 9 dB as the release recovers between its peaks;
        // through a 200 Hz highpass, 28 dB down, the detector hears it under.
        for (hp, low, high) in [(None, 8.5, 9.05), (Some(200.0), 0.0, 0.01)] {
            let mut x = tone(40.0, 0.5011872336272722, 96000);
            let mut c = parallel(hp, 100.0);
            run(&mut c, &mut x);
            let max = c.reduction.whole.max;
            assert!((low..=high).contains(&max), "{hp:?}: {max}");
        }
        // A 997 Hz sine passes the highpass and, once the filter has settled
        // from the sine's abrupt start, is compressed as before.
        let [mut a, mut b] = [0, 1].map(|_| sine(0.5011872336272722, 48000));
        run(&mut parallel(None, 100.0), &mut a);
        run(&mut parallel(Some(200.0), 100.0), &mut b);
        let db = 20.0 * (peak(&b[24000..]) / peak(&a[24000..])).log10();
        assert!(db.abs() < 0.01, "{db}");
        // The audio itself is not filtered: the 40 Hz sine under the
        // threshold comes out at its level.
        let quiet = tone(40.0, 0.05, 48000);
        let mut y = quiet.clone();
        run(&mut parallel(Some(200.0), 100.0), &mut y);
        assert_eq!(y, quiet);
    }

    fn amplitude(db: f64) -> f64 {
        10f64.powf(db / 20.0)
    }

    /// A 4:1 compressor of a character at a -18 dB threshold, a 6 dB knee,
    /// 10 ms attack and 120 ms release.
    fn character(c: CompressorCharacter, mix: f64) -> Compressor {
        let settings = CompressorSettings {
            detector_highpass_hz: None,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            character: c,
        };
        let fixed = |v| Knob::new(Param::fixed(v), 240);
        Compressor::new(settings, fixed(-18.0), fixed(0.0), fixed(mix), 48000.0, 4096)
    }

    /// A 1 kHz sine at a level in dBFS.
    fn khz(db: f64, n: usize) -> Vec<Frame> {
        tone(1000.0, amplitude(db), n)
    }

    /// The level in dB of the left channel's harmonic `k` of 1 kHz, against
    /// the fundamental's.
    fn harmonic(x: &[Frame], k: f64) -> f64 {
        let at = |k: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, f) in x.iter().enumerate() {
                let w = 2.0 * PI * 1000.0 * k * i as f64 / 48000.0;
                re += f[0] * w.cos();
                im += f[0] * w.sin();
            }
            (re * re + im * im).sqrt()
        };
        20.0 * (at(k) / at(1.0)).log10()
    }

    /// The reduction, after the attack pole, at each frame of `x`.
    fn reductions(c: &mut Compressor, x: &mut [Frame]) -> Vec<f64> {
        let mut out = Vec::with_capacity(x.len());
        for (i, f) in x.iter_mut().enumerate() {
            c.process(std::slice::from_mut(f), None, Clock { frame: i as i64, ..clock() });
            out.push(c.z / c.alpha);
        }
        out
    }

    #[test]
    fn each_character_colors_as_it_compresses() {
        use CompressorCharacter::*;
        // 12 dB over the threshold, about 9 dB off, and 10 dB under it; in
        // dB against the fundamental, the 2nd harmonic's and the 3rd's
        // ranges, or None where the curve adds nothing.
        type Range = Option<(f64, f64)>;
        let cases: [(CompressorCharacter, Range, Range, f64); 5] = [
            (Clean, None, None, -200.0),
            (Vca, None, None, -200.0),
            (Fet, Some((-42.0, -36.0)), Some((-40.0, -34.0)), -50.0),
            (Opto, Some((-48.0, -43.0)), None, -50.0),
            (VariMu, Some((-39.0, -33.0)), Some((-68.0, -58.0)), -45.0),
        ];
        for (c, second, third, under) in cases {
            let mut x = khz(-6.0, 96000);
            run(&mut character(c, 100.0), &mut x);
            for (k, want) in [(2.0, second), (3.0, third)] {
                let got = harmonic(&x[48000..], k);
                match want {
                    Some((low, high)) => assert!((low..=high).contains(&got), "{c:?} H{k}: {got}"),
                    None => assert!(got < -90.0, "{c:?} H{k}: {got}"),
                }
            }
            // Under the threshold the color is far less.
            let mut y = khz(-28.0, 96000);
            run(&mut character(c, 100.0), &mut y);
            let most = harmonic(&y[48000..], 2.0).max(harmonic(&y[48000..], 3.0));
            assert!(most < under, "{c:?} under: {most}");
            // With none of the compressed signal the input comes out as it was.
            let input = khz(-6.0, 9600);
            let mut z = input.clone();
            run(&mut character(c, 0.0), &mut z);
            assert_eq!(z, input, "{c:?}");
        }
    }

    #[test]
    fn the_color_turns_nothing_down_that_the_report_does_not_count() {
        use CompressorCharacter::*;
        // A sine 24 dB over a -30 dB threshold at 1.5:1, the compressed
        // signal far over the threshold; and a loud sine ducked by a silent
        // key, nothing taken off. What the tone loses against the input is
        // the reduction, and for an FET's odd harmonics a little more.
        for c in [Fet, Opto, VariMu] {
            let input = khz(-6.0, 96000);
            let mut x = input.clone();
            let settings = CompressorSettings { detector_highpass_hz: None, ratio: 1.5, attack_ms: 10.0, release_ms: 120.0, knee_db: 6.0, character: c };
            let fixed = |v| Knob::new(Param::fixed(v), 240);
            let mut d = Compressor::new(settings, fixed(-30.0), fixed(0.0), fixed(100.0), 48000.0, 4096);
            run(&mut d, &mut x);
            let reported = d.z / d.alpha;
            let lost = -(harmonic_level(&x[48000..]) / harmonic_level(&input[48000..])).log10() * 20.0;
            let more = if c == Fet { 0.5 } else { 0.05 };
            assert!(reported > 6.0 && (lost - reported).abs() < more, "{c:?}: {lost} against {reported}");
            let mut y = input.clone();
            let mut keyed = character(c, 100.0);
            let silent = vec![[0.0; 2]; 4096];
            for chunk in y.chunks_mut(4096) {
                keyed.process(chunk, Some(&silent[..chunk.len()]), clock());
            }
            let lost = -(harmonic_level(&y[48000..]) / harmonic_level(&input[48000..])).log10() * 20.0;
            assert!(keyed.reduction.whole.max == 0.0 && lost.abs() < 0.1, "{c:?} keyed: {lost}");
        }
    }

    /// The amplitude of the left channel's 1 kHz.
    fn harmonic_level(x: &[Frame]) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, f) in x.iter().enumerate() {
            let w = 2.0 * PI * 1000.0 * i as f64 / 48000.0;
            re += f[0] * w.cos();
            im += f[0] * w.sin();
        }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn a_colored_compressor_does_not_depend_on_its_blocks() {
        for c in [CompressorCharacter::Vca, CompressorCharacter::Fet, CompressorCharacter::Opto, CompressorCharacter::VariMu] {
            let input: Vec<Frame> = (0..20000).map(|i| {
                let v = (if i % 6000 < 3000 { 0.6 } else { 0.05 }) * (2.0 * PI * 330.0 * i as f64 / 48000.0).sin();
                [v, -0.7 * v]
            }).collect();
            let (mut a, mut b) = (input.clone(), input.clone());
            run(&mut character(c, 70.0), &mut a);
            let mut d = character(c, 70.0);
            let mut at = 0;
            for chunk in b.chunks_mut(37) {
                d.process(chunk, None, Clock { frame: at, ..clock() });
                at += chunk.len() as i64;
            }
            assert_eq!(a, b, "{c:?}");
        }
    }

    #[test]
    fn a_vca_reads_the_mean_square() {
        // A steady sine is read at its peak, as the peak detector reads it.
        let (mut a, mut b) = (khz(-6.0, 48000), khz(-6.0, 48000));
        let mut clean = character(CompressorCharacter::Clean, 100.0);
        let mut vca = character(CompressorCharacter::Vca, 100.0);
        run(&mut clean, &mut a);
        run(&mut vca, &mut b);
        assert!((vca.reduction.whole.max - clean.reduction.whole.max).abs() < 0.1);
        // So is a wide one, its sides a quarter cycle apart: each side's
        // mean square, not the louder sample's.
        let wide = |c: CompressorCharacter| {
            let mut x: Vec<Frame> = (0..48000).map(|i| {
                let w = 2.0 * PI * 1000.0 * i as f64 / 48000.0;
                [0.5011872336272722 * w.sin(), 0.5011872336272722 * w.cos()]
            }).collect();
            let mut d = character(c, 100.0);
            run(&mut d, &mut x);
            d.reduction.whole.max
        };
        let (peak, mean) = (wide(CompressorCharacter::Clean), wide(CompressorCharacter::Vca));
        assert!((mean - peak).abs() < 0.15, "{peak} {mean}");
        // A 1 ms spike over a quiet tone, a tenth of what it averages over,
        // drives it less.
        let spike = |c: CompressorCharacter| {
            let mut x: Vec<Frame> = (0..9600).map(|i| {
                let v = if (4800..4848).contains(&i) { 0.9 } else { 0.01 };
                [v, v]
            }).collect();
            let mut d = character(c, 100.0);
            reductions(&mut d, &mut x).into_iter().fold(0.0, f64::max)
        };
        let (peak, mean) = (spike(CompressorCharacter::Clean), spike(CompressorCharacter::Vca));
        assert!(peak > 9.0 && mean < peak - 3.0, "{peak} {mean}");
    }

    #[test]
    fn an_opto_lets_go_slower_the_longer_it_compressed() {
        // 9 dB off for a burst, then a tone well under the threshold: what
        // is still off 1 s after it ends.
        let after = |c: CompressorCharacter, burst: usize| {
            let mut x: Vec<Frame> = khz(-6.0, burst).into_iter().chain(khz(-40.0, 60000)).collect();
            let r = reductions(&mut character(c, 100.0), &mut x);
            (r[burst - 1], r[burst + 4800], r[burst + 48000])
        };
        let (_, _, clean) = after(CompressorCharacter::Clean, 96000);
        let (end, fast, long) = after(CompressorCharacter::Opto, 96000);
        let (_, _, short) = after(CompressorCharacter::Opto, 2400);
        assert!(clean < 0.01, "{clean}");
        // Half of it goes at the release, and the rest over seconds.
        assert!((end - 9.0).abs() < 0.1 && fast < 7.0, "{end} {fast}");
        assert!(long > 2.5 && long < end / 2.0, "{long}");
        // A 50 ms burst barely charges the slow stage.
        assert!(short < 0.6, "{short}");
    }

    #[test]
    fn a_vari_mu_ratio_rises_with_the_level() {
        // What it takes off at a level over the threshold, held steady.
        let off = |c: CompressorCharacter, over: f64| {
            let mut x = khz(-18.0 + over, 48000);
            let mut d = character(c, 100.0);
            run(&mut d, &mut x);
            d.reduction.whole.max
        };
        let at = [2.0, 6.0, 12.0, 18.0].map(|over| off(CompressorCharacter::VariMu, over));
        // Each 6 dB more takes off more than the last, toward 4:1's 4.5.
        let steps = [at[1] - at[0], at[2] - at[1], at[3] - at[2]];
        assert!(steps[0] < steps[1] && steps[1] < steps[2] && steps[2] < 4.5, "{at:?}");
        // Gentler than clean's 4:1 at every level.
        for (over, vm) in [2.0, 6.0, 12.0, 18.0].iter().zip(at) {
            assert!(vm < off(CompressorCharacter::Clean, *over), "{over}");
        }
    }

    #[test]
    fn the_compressor_follows_its_curve() {
        // A -6 dBFS sine over a -18 dB threshold at 4:1: 12 dB over, 9 dB off.
        let mut x = sine(0.5011872336272722, 48000);
        let mut c = compressor(-18.0, 4.0, 0.0, 0.0);
        for chunk in x.chunks_mut(4096) {
            c.process(chunk, None, clock());
        }
        let db = 20.0 * peak(&x[24000..]).log10();
        assert!((db - (-6.0 - 9.0)).abs() < 0.1, "{db}");
        assert!((c.reduction.whole.max - 9.0).abs() < 0.05);
        // Below the threshold and the knee it does nothing.
        let quiet = sine(0.01, 4096);
        let mut y = quiet.clone();
        compressor(-18.0, 4.0, 6.0, 0.0).process(&mut y, None, clock());
        assert_eq!(quiet, y);
    }

    #[test]
    fn a_key_ducks_and_makeup_adds() {
        let mut x = sine(0.1, 9600);
        let key = sine(0.9, 9600);
        compressor(-30.0, 8.0, 6.0, 0.0).process(&mut x[..4096], Some(&key[..4096]), clock());
        assert!(peak(&x[2000..4096]) < 0.02);
        let mut y = sine(0.01, 4096);
        compressor(-18.0, 4.0, 0.0, 6.0).process(&mut y, None, clock());
        assert!((peak(&y) / 0.01 - 10f64.powf(6.0 / 20.0)).abs() < 1e-3);
    }

    #[test]
    fn the_limiter_holds_its_ceiling_and_delays_by_its_lookahead() {
        let ceiling = 10f64.powf(-1.0 / 20.0);
        let mut loud = sine(1.6, 48000);
        let mut l = Limiter::new(-1.0, 60.0, 3.0, false, 48000.0);
        for chunk in loud.chunks_mut(500) {
            l.process(chunk, clock());
        }
        assert!(peak(&loud) <= ceiling * (1.0 + 1e-9), "{}", peak(&loud));
        assert!(peak(&loud) > ceiling * 0.98);
        // Below the ceiling the input passes delayed and unchanged.
        let quiet = sine(0.3, 2000);
        let mut out = quiet.clone();
        Limiter::new(-1.0, 60.0, 3.0, false, 48000.0).process(&mut out, clock());
        assert_eq!(Limiter::latency(3.0, 48000.0, false), 144);
        assert!(out[..144].iter().all(|f| *f == [0.0; 2]));
        assert_eq!(&out[144..], &quiet[..2000 - 144]);
    }

    #[test]
    fn reduction_is_measured_between_the_edges_a_render_gives() {
        // A second under the ceiling, a second 6 dB over it and a second
        // under: three sections, the middle one also halved, and a fourth
        // that starts where the song ends.
        let n = 48000;
        let mut x = sine(0.25, n);
        x.extend(sine(1.0, n));
        x.extend(sine(0.25, n));
        let mut l = Limiter::new(-6.0, 20.0, 2.0, false, 48000.0);
        let total = x.len() as i64;
        let n = n as i64;
        l.reduction.split(&[2 * n, 0, n, n, 3 * n, n + n / 2, 2 * n, 4 * n]);
        let mut at = 0;
        for chunk in x.chunks_mut(1000) {
            l.process(chunk, Clock { frame: at, step: 1, total });
            at += chunk.len() as i64;
        }
        let r = &l.reduction;
        // The first section ends in the limiter's look-ahead, reaching for
        // the peak that follows; the rest of it is untouched.
        let first = r.within(0, n);
        assert!(first.frames == 48000 && first.max > 5.0 && first.fraction_over_1db() < 0.01, "{first:?}");
        let middle = r.within(n, 2 * n);
        assert!((middle.max - 6.0).abs() < 0.01 && middle.fraction_over_1db() > 0.99 && (middle.mean() - 6.0).abs() < 0.1, "{middle:?}");
        let half = r.within(n, n + n / 2);
        assert!(half.frames == 24000 && (half.max - 6.0).abs() < 0.01);
        // The last starts in the release and then rests.
        let last = r.within(2 * n, 3 * n);
        assert!(last.frames as i64 == n - 96 && last.fraction_over_1db() < 0.1 && last.mean() < 0.3, "{last:?}");
        assert_eq!(r.within(3 * n, 4 * n), Reduction::default());
        // The stretches together are the whole, which is measured as before.
        let all = r.within(0, 3 * n);
        assert_eq!((all.frames, all.over_1db, all.max), (r.whole.frames, r.whole.over_1db, r.whole.max));
        assert!((all.sum - r.whole.sum).abs() < 1e-6);
        // A transport that goes back finds its stretch again.
        let mut again = Reductions::default();
        again.split(&[0, 10, 20]);
        let clock = Clock { frame: 0, step: 1, total: 20 };
        for frame in [15, 16, 3, 4, 5, 19] {
            again.record(2.0, frame, &clock);
        }
        assert_eq!((again.within(0, 10).frames, again.within(10, 20).frames), (3, 3));
    }

    /// The highest level between the samples of `x` as it goes on, in dB:
    /// the report's estimate without the cut a file's end is.
    fn between_db(x: &[Frame]) -> f64 {
        let mut between = Between::new();
        20.0 * x.iter().map(|f| between.tick(*f)).fold(0.0f64, f64::max).log10()
    }

    fn noise(seed: u64, level: f64, n: usize) -> Vec<Frame> {
        let mut seed = seed;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0) * level
        };
        (0..n).map(|_| [next(), next()]).collect()
    }

    fn limited(x: &[Frame], ceiling: f64, release: f64, lookahead: f64, true_peak: bool, rate: f64) -> Vec<Frame> {
        let mut y = x.to_vec();
        let mut l = Limiter::new(ceiling, release, lookahead, true_peak, rate);
        for chunk in y.chunks_mut(4096) {
            l.process(chunk, clock());
        }
        y
    }

    #[test]
    fn on_a_true_peak_the_limiter_holds_the_level_between_the_samples() {
        // A tone at a quarter of the rate whose samples lie at 0.707 of its
        // crests, swelling: the samples are held to the ceiling and the
        // crests pass it by 3 dB, or the crests are held.
        let tone: Vec<Frame> = (0..48000).map(|i| [2.0 * (PI * (i as f64 / 2.0 + 0.25)).sin() * (1.0 + (i as f64 / 3000.0).sin()) / 2.0; 2]).collect();
        let plain = limited(&tone, -1.0, 60.0, 3.0, false, 48000.0);
        assert!(peak(&plain) <= amplitude(-1.0) * (1.0 + 1e-9) && between_db(&plain) > 1.9, "{}", between_db(&plain));
        let held = limited(&tone, -1.0, 60.0, 3.0, true, 48000.0);
        let most = between_db(&held);
        assert!(most <= -1.0 && most > -1.0 - 2.0 * TRUE_PEAK_MARGIN_DB, "{most}");
        assert!((20.0 * peak(&held).log10() + 4.0).abs() < 0.05, "the samples are 3 dB under their crests");
        // It is later by what the points between the samples read.
        assert_eq!((Limiter::latency(3.0, 48000.0, false), Limiter::latency(3.0, 48000.0, true)), (144, 163));
        let quiet = sine(0.3, 2000);
        let out = limited(&quiet, -1.0, 60.0, 3.0, true, 48000.0);
        assert!(out[..163].iter().all(|f| *f == [0.0; 2]));
        assert_eq!(&out[163..], &quiet[..2000 - 163]);
        // Noise, whose peaks are between the samples as often as not and
        // which keeps the gain moving, from 3 to 36 dB over the ceiling.
        for over in [3.0, 12.0, 36.0] {
            let x = noise(99, amplitude(over - 1.0), 480000);
            let plain = between_db(&limited(&x, -1.0, 60.0, 3.0, false, 48000.0));
            assert!(plain > 0.5, "{plain}");
            for (lookahead, release, rate) in [(1.0, 60.0, 48000.0), (3.0, 60.0, 48000.0), (3.0, 5.0, 44100.0), (20.0, 200.0, 48000.0)] {
                let y = limited(&x, -1.0, release, lookahead, true, rate);
                assert!(between_db(&y) <= -1.0, "{over} dB over, {lookahead} ms: {}", between_db(&y));
                assert!(peak(&y) <= amplitude(-1.0));
            }
            // With the shortest look-ahead the gain moves fastest across a
            // point's samples, and the estimate passes by hundredths.
            let y = limited(&x, -1.0, 1.0, 0.5, true, 44100.0);
            assert!(between_db(&y) < -1.0 + 0.03, "{over} dB over: {}", between_db(&y));
        }
        // A lone peak between two samples comes out at the ceiling less the
        // margin: the gain is the same across the samples its estimate reads.
        let mut click = vec![[0.0; 2]; 4000];
        (click[2000], click[2001]) = ([1.5, 0.0], [1.5, 0.0]);
        let y = limited(&click, -1.0, 60.0, 3.0, true, 48000.0);
        assert!((between_db(&y) + 1.0 + TRUE_PEAK_MARGIN_DB).abs() < 1e-6, "{}", between_db(&y));
    }

    #[test]
    fn dynamics_do_not_depend_on_blocks() {
        let x: Vec<Frame> = sine(1.3, 30000).iter().enumerate().map(|(i, f)| [f[0] * (1.0 + (i % 7000) as f64 / 7000.0) / 2.0, f[1]]).collect();
        let devices = || (compressor(-20.0, 6.0, 8.0, 3.0), Limiter::new(-3.0, 40.0, 1.5, false, 48000.0), Limiter::new(-6.0, 40.0, 1.5, true, 48000.0));
        let mut whole = x.clone();
        let (mut c, mut l, mut t) = devices();
        for chunk in whole.chunks_mut(4096) {
            c.process(chunk, None, clock());
            l.process(chunk, clock());
            t.process(chunk, clock());
        }
        let mut pieces = x.clone();
        let (mut c, mut l, mut t) = devices();
        let (mut at, mut size) = (0, 1);
        while at < pieces.len() {
            let n = size.min(pieces.len() - at);
            c.process(&mut pieces[at..at + n], None, clock());
            l.process(&mut pieces[at..at + n], clock());
            t.process(&mut pieces[at..at + n], clock());
            at += n;
            size = size * 5 % 997 + 1;
        }
        assert_eq!(whole, pieces);
        // Limiters that take over from others go on as those would have.
        let mut halves = x.clone();
        let (mut c, mut l, mut t) = devices();
        for chunk in halves[..12288].chunks_mut(4096) {
            c.process(chunk, None, clock());
            l.process(chunk, clock());
            t.process(chunk, clock());
        }
        let (_, mut l2, mut t2) = devices();
        l2.take_over(&mut l);
        t2.take_over(&mut t);
        for chunk in halves[12288..].chunks_mut(4096) {
            c.process(chunk, None, clock());
            l2.process(chunk, clock());
            t2.process(chunk, clock());
        }
        assert_eq!(whole, halves);
    }

    fn de_esser(hz: f64, threshold: f64, range: f64, split: bool, listen: bool) -> DeEsser {
        let settings = DeEsserSettings { frequency_hz: hz, split, listen };
        DeEsser::new(settings, Knob::new(Param::fixed(threshold), 240), Knob::new(Param::fixed(range), 240), 48000.0, 4096)
    }

    fn de_essed(mut d: DeEsser, x: &[Frame]) -> Vec<Frame> {
        let mut y = x.to_vec();
        for chunk in y.chunks_mut(4096) {
            d.process(chunk, clock());
        }
        y
    }

    /// A low tone and a high one together: a voice and its ess.
    fn voice(low: f64, high: f64, high_hz: f64, n: usize) -> Vec<Frame> {
        (0..n)
            .map(|i| {
                let t = i as f64 / 48000.0;
                let x = low * (2.0 * PI * 300.0 * t).sin() + high * (2.0 * PI * high_hz * t).sin();
                [x, x]
            })
            .collect()
    }

    /// The amplitude of the tone at `hz` in the last half of `y`, in dB.
    fn tone_db(y: &[Frame], hz: f64) -> f64 {
        let half = &y[y.len() / 2..];
        let (mut s, mut c) = (0.0, 0.0);
        for (i, f) in half.iter().enumerate() {
            let w = 2.0 * PI * hz * i as f64 / 48000.0;
            s += f[0] * w.sin();
            c += f[0] * w.cos();
        }
        20.0 * (2.0 * (s * s + c * c).sqrt() / half.len() as f64).log10()
    }

    #[test]
    fn a_de_esser_leaves_what_stays_under_its_threshold() {
        // The top, 0.05 or -26 dB, under a threshold of -20; the low tone
        // is loud and the detector does not hear it.
        let x = voice(0.9, 0.05, 7000.0, 48000);
        for split in [true, false] {
            assert_eq!(de_essed(de_esser(6000.0, -20.0, 12.0, split, false), &x), x);
        }
    }

    #[test]
    fn split_it_turns_the_top_down_and_wide_the_whole() {
        // The top 12 dB over the threshold with a range of 24: held at the
        // threshold, 12 dB down over an octave above the shelf's middle. A
        // tone whose samples walk slowly past its crests, as one near a quarter of
        // the rate does, would be read up to 3 dB under them between crests.
        let x = voice(0.5, amplitude(-18.0), 13337.0, 48000);
        let y = de_essed(de_esser(5000.0, -30.0, 24.0, true, false), &x);
        let (top, low) = (tone_db(&y, 13337.0) - tone_db(&x, 13337.0), tone_db(&y, 300.0) - tone_db(&x, 300.0));
        assert!((top + 12.0).abs() < 0.6, "the top {top}");
        assert!(low.abs() < 0.05, "the low tone {low}");
        let y = de_essed(de_esser(5000.0, -30.0, 24.0, false, false), &x);
        let (top, low) = (tone_db(&y, 13337.0) - tone_db(&x, 13337.0), tone_db(&y, 300.0) - tone_db(&x, 300.0));
        assert!((top + 12.0).abs() < 0.6 && (low + 12.0).abs() < 0.6, "wide: {top} {low}");
        // The range is the most it takes off.
        let y = de_essed(de_esser(5000.0, -30.0, 6.0, true, false), &x);
        let top = tone_db(&y, 13337.0) - tone_db(&x, 13337.0);
        assert!((top + 6.0).abs() < 0.3, "a range of 6: {top}");
    }

    #[test]
    fn it_listens_to_what_its_detector_hears() {
        let x = voice(0.5, 0.1, 9000.0, 48000);
        let y = de_essed(de_esser(6000.0, -30.0, 6.0, true, true), &x);
        assert!(tone_db(&y, 300.0) < tone_db(&x, 300.0) - 80.0, "the low tone is filtered out");
        assert!((tone_db(&y, 9000.0) - tone_db(&x, 9000.0)).abs() < 0.5, "the top passes");
    }

    #[test]
    fn an_ess_comes_and_goes() {
        // Esses of 80 ms every quarter second over a held vowel: the top is
        // turned down while one sounds and given back within the release.
        let n = 48000;
        let x: Vec<Frame> = voice(0.5, 0.0, 7000.0, n)
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let ess = if i % 12000 < 3840 { 0.3 * (2.0 * PI * 7000.0 * i as f64 / 48000.0).sin() } else { 0.0 };
                [f[0] + ess, f[1] + ess]
            })
            .collect();
        let mut d = de_esser(6000.0, -30.0, 12.0, true, false);
        let mut y = x.clone();
        for chunk in y.chunks_mut(4096) {
            d.process(chunk, clock());
        }
        let r = &d.reduction.whole;
        assert!(r.max > 11.0 && r.max <= 12.0, "{}", r.max);
        // The ess is a third of the time, and the reduction falls under 1 dB
        // in 75 ms, its release of 30 ms over the 12 dB it came from.
        assert!(r.fraction_over_1db() > 0.55 && r.fraction_over_1db() < 0.65, "{}", r.fraction_over_1db());
        // Between esses the vowel passes as it came.
        let late = 12000 * 3 + 3840 + 20000.min(12000 - 3840 - 1);
        assert!((y[late][0] - x[late][0]).abs() < 1e-3, "{} {}", y[late][0], x[late][0]);
    }

    #[test]
    fn a_de_esser_does_not_depend_on_blocks_and_takes_over() {
        let x: Vec<Frame> = voice(0.5, 0.2, 8000.0, 30000).iter().enumerate().map(|(i, f)| [f[0] * (1.0 + (i % 7000) as f64 / 7000.0) / 2.0, f[1]]).collect();
        let whole = de_essed(de_esser(6000.0, -24.0, 9.0, true, false), &x);
        let mut pieces = x.clone();
        let mut d = de_esser(6000.0, -24.0, 9.0, true, false);
        let (mut at, mut size) = (0, 1);
        while at < pieces.len() {
            let n = size.min(pieces.len() - at);
            d.process(&mut pieces[at..at + n], clock());
            at += n;
            size = size * 5 % 997 + 1;
        }
        assert_eq!(whole, pieces);
        let mut halves = x.clone();
        let mut first = de_esser(6000.0, -24.0, 9.0, true, false);
        for chunk in halves[..12288].chunks_mut(4096) {
            first.process(chunk, clock());
        }
        let mut second = de_esser(6000.0, -24.0, 9.0, true, false);
        second.take_over(&first);
        for chunk in halves[12288..].chunks_mut(4096) {
            second.process(chunk, clock());
        }
        assert_eq!(whole, halves);
    }

    /// A gate at 48 kHz, its other settings as given.
    fn gate(threshold: f64, range: f64, attack_ms: f64, hold_ms: f64, release_ms: f64, hp: Option<f64>, lp: Option<f64>) -> Gate {
        let settings = GateSettings {
            attack_ms,
            hold_ms,
            release_ms,
            hysteresis_db: 3.0,
            detector_highpass_hz: hp,
            detector_lowpass_hz: lp,
        };
        Gate::new(settings, Knob::new(Param::fixed(threshold), 240), Knob::new(Param::fixed(range), 240), 48000.0, 4096)
    }

    fn gated(mut g: Gate, x: &[Frame], key: Option<&[Frame]>) -> Vec<Frame> {
        let mut y = x.to_vec();
        for (at, chunk) in y.chunks_mut(4096).enumerate() {
            let k = key.map(|k| &k[at * 4096..at * 4096 + chunk.len()]);
            g.process(chunk, k, clock());
        }
        y
    }

    /// A level held for each count of frames, the same in both channels.
    fn steps(parts: &[(f64, usize)]) -> Vec<Frame> {
        parts.iter().flat_map(|&(v, n)| std::iter::repeat([v, v]).take(n)).collect()
    }

    fn down_db(y: Frame, x: Frame) -> f64 {
        -20.0 * (y[0] / x[0]).log10()
    }

    #[test]
    fn a_gate_opens_in_its_attack_holds_and_closes_in_its_release() {
        // Silence, a level of -6 dB from frame 4800, and -60 dB from 14400.
        let x = steps(&[(0.0, 4800), (0.5, 9600), (0.001, 20000)]);
        let y = gated(gate(-30.0, 40.0, 10.0, 20.0, 100.0, None, None), &x, None);
        assert!(y[..4800].iter().all(|f| *f == [0.0, 0.0]));
        // Open by half of the 480 frames of the attack, half the range is off.
        assert!((down_db(y[4800 + 239], x[4800 + 239]) - 20.0).abs() < 1e-9);
        assert!(down_db(y[4800], x[4800]) > 39.9);
        // Open, it passes its input bit for bit.
        assert_eq!(y[4800 + 480..14400], x[4800 + 480..14400]);
        // Under the threshold, it holds for 960 frames, then closes over 4800.
        assert_eq!(y[14400..14400 + 960], x[14400..14400 + 960]);
        assert!((down_db(y[14400 + 960 + 2399], x[14400 + 960 + 2399]) - 20.0).abs() < 1e-9);
        assert!((down_db(y[14400 + 960 + 4799], x[14400 + 960 + 4799]) - 40.0).abs() < 1e-9);
        assert!(y[14400 + 960 + 4800..].iter().zip(&x[14400 + 960 + 4800..]).all(|(y, x)| (down_db(*y, *x) - 40.0).abs() < 1e-9));
        // An attack of 0 opens it on the frame the level reaches the threshold.
        let y = gated(gate(-30.0, 40.0, 0.0, 20.0, 100.0, None, None), &x, None);
        assert_eq!(y[4800..14400], x[4800..14400]);
        // With no range it passes everything as it is.
        assert_eq!(gated(gate(-30.0, 0.0, 10.0, 20.0, 100.0, None, None), &x, None), x);
    }

    #[test]
    fn a_gate_stays_open_within_its_hysteresis() {
        let db = |d: f64| 10f64.powf(d / 20.0);
        // Opened at -20, it stays open at -32, within 3 dB of a -30 threshold,
        // and closes at -34.
        let x = steps(&[(db(-20.0), 4800), (db(-32.0), 48000), (db(-34.0), 48000)]);
        let y = gated(gate(-30.0, 40.0, 0.0, 20.0, 100.0, None, None), &x, None);
        assert_eq!(y[..4800 + 48000], x[..4800 + 48000]);
        assert!((down_db(y[100000], x[100000]) - 40.0).abs() < 1e-9);
        // At -32 from the start, it never opens.
        let x = steps(&[(db(-32.0), 48000)]);
        let y = gated(gate(-30.0, 40.0, 0.0, 20.0, 100.0, None, None), &x, None);
        assert!(y.iter().zip(&x).all(|(y, x)| (down_db(*y, *x) - 40.0).abs() < 1e-9));
    }

    #[test]
    fn its_hold_keeps_it_open_through_a_low_tones_zero_crossings() {
        let x = tone(30.0, 0.3, 96000);
        let opened = 4800;
        let y = gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, None, None), &x, None);
        assert_eq!(y[opened..], x[opened..]);
        // With no hold it closes a little at each crossing.
        let y = gated(gate(-30.0, 40.0, 0.5, 0.0, 100.0, None, None), &x, None);
        assert_ne!(y[opened..], x[opened..]);
    }

    #[test]
    fn a_key_or_the_detectors_filters_decide_what_opens_it() {
        let quiet = tone(997.0, 0.003, 48000);
        let loud = tone(997.0, 0.5, 48000);
        // A quiet signal keyed by a loud track is let through.
        let y = gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, None, None), &quiet, Some(&loud));
        assert_eq!(y[480..], quiet[480..]);
        let y = gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, None, None), &quiet, None);
        assert!((down_db(y[24000], quiet[24000]) - 40.0).abs() < 1e-6);
        // A low tone opens it, but not through a highpass a decade over it;
        // a high one, but not through a lowpass a decade under it.
        let low = tone(50.0, 0.1, 48000);
        assert_eq!(gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, None, None), &low, None)[4800..], low[4800..]);
        let y = gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, Some(500.0), None), &low, None);
        assert!(y[4800..].iter().zip(&low[4800..]).all(|(y, x)| x[0] == 0.0 || (down_db(*y, *x) - 40.0).abs() < 1e-6));
        let high = tone(5000.0, 0.1, 48000);
        assert_eq!(gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, None, None), &high, None)[4800..], high[4800..]);
        let y = gated(gate(-30.0, 40.0, 0.5, 20.0, 100.0, None, Some(500.0)), &high, None);
        assert!(y[4800..].iter().zip(&high[4800..]).all(|(y, x)| x[0] == 0.0 || (down_db(*y, *x) - 40.0).abs() < 1e-6));
    }

    #[test]
    fn a_gate_does_not_depend_on_blocks_and_takes_over() {
        // Bursts of a tone with silence between, a gate with both filters.
        let x: Vec<Frame> = tone(220.0, 0.4, 60000).iter().enumerate().map(|(i, f)| if (i / 7000) % 2 == 0 { *f } else { [f[0] * 0.001, f[1] * 0.001] }).collect();
        let make = || gate(-30.0, 60.0, 2.0, 15.0, 80.0, Some(60.0), Some(8000.0));
        let whole = gated(make(), &x, None);
        let mut pieces = x.clone();
        let mut g = make();
        let (mut at, mut size) = (0, 1);
        while at < pieces.len() {
            let n = size.min(pieces.len() - at);
            g.process(&mut pieces[at..at + n], None, clock());
            at += n;
            size = size * 5 % 997 + 1;
        }
        assert_eq!(whole, pieces);
        let mut halves = x.clone();
        let mut first = make();
        for chunk in halves[..17000].chunks_mut(4096) {
            first.process(chunk, None, clock());
        }
        let mut second = make();
        second.take_over(&first);
        for chunk in halves[17000..].chunks_mut(4096) {
            second.process(chunk, None, clock());
        }
        assert_eq!(whole, halves);
    }
}

