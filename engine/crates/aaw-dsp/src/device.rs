//! An effect built for processing: the device its spec and lanes call for.
//!
//! A constant lane becomes the spec's static value, so the device renders
//! exactly as the static spec would; only moving lanes take the automated path.

use crate::biquad::{butter, sections, Cascade};
use crate::chorus::Chorus;
use crate::clipper::Clipper;
use crate::delay::Delay;
use crate::dynamics::{Compressor, CompressorSettings, DeEsser, DeEsserSettings, DynamicBand, DynamicBands, Gate, GateSettings, Limiter, Reductions};
use crate::envelope::{Envelope, Knob, Param};
use crate::gauge::{Gauge, Hopper};
use crate::meter::Ring;
use crate::modulation::{Flanger, Grid, Phaser, Sweep, Tremolo};
use crate::amp::{self, Amp};
use crate::exciter::{self, Exciter};
use crate::pitch_correction::{self, PitchCorrection};
use crate::overdrive::Overdrive;
use crate::reverb::{Kernel, Reverb, Shape};
use crate::saturation::Saturation;
use crate::spectrum::Tap;
use crate::svf::{self, Svf};
use crate::utility::{Trim, Utility};
use crate::{Clock, Frame};
use aaw_model::{frame, DeEsserMode, Effect, FilterMode, TempoMap};
use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A real-time device of the person's own, as the engine holds it: code
/// made ready off the audio thread, from which each unit takes an instance
/// with state of its own.
pub trait Live: std::fmt::Debug + Send + Sync {
    /// Frames by which the device delays its input.
    fn latency(&self) -> usize;
    /// What tells this code from other code: an instance of one with the
    /// same signature continues from another's state.
    fn signature(&self) -> u64;
    /// An instance playing `device`'s fields, moved by `lanes` by field
    /// (`fields.F`). One whose code fails passes its input through, delayed
    /// by the latency. Called off the audio thread.
    fn instance(&self, device: &aaw_model::Device, lanes: &BTreeMap<String, Arc<Envelope>>) -> Box<dyn Running>;
}

/// An instance of a real-time device, run on the audio thread.
pub trait Running: Send {
    /// Processes a block in place. Does not allocate.
    fn process(&mut self, x: &mut [Frame], clock: Clock);
    /// Plays a block as an instrument: `notes` start and end within it, in
    /// order, and `x` is silence going in. An effect's code hears no notes.
    /// Does not allocate.
    fn play(&mut self, x: &mut [Frame], clock: Clock, notes: &[crate::instrument::NoteEvent]) {
        let _ = notes;
        self.process(x, clock);
    }
    /// Continues from the state of `old`, an instance of the same code,
    /// leaving `old` with state to be freed off the audio thread. Does not
    /// allocate.
    fn take_over(&mut self, old: &mut dyn Running);
    fn as_any(&mut self) -> &mut dyn Any;
}

/// What the host made of a device of the person's own, for the engine to
/// play in its place: an offline device's output over the timeline, a
/// real-time device's code, or what a MIDI effect made of a track's notes,
/// which the schedule plays.
#[derive(Clone, Debug)]
pub enum Made {
    Audio(Arc<Vec<[f32; 2]>>),
    Code(Arc<dyn Live>),
    Notes(Arc<aaw_model::midi_effects::Made>),
}

/// Reverb kernels kept between compiles. Making one takes far longer than
/// anything else in a compile, and an edit elsewhere leaves it as it was.
#[derive(Default)]
pub struct Kernels {
    generation: u64,
    kernels: HashMap<[u64; 8], (u64, Arc<Kernel>)>,
}

impl Kernels {
    /// Starts a compile; kernels it does not ask for are dropped at `finish`.
    pub fn begin(&mut self) {
        self.generation += 1;
    }

    pub fn get(&mut self, shape: Shape) -> Arc<Kernel> {
        let generation = self.generation;
        let entry = self
            .kernels
            .entry(shape.key())
            .or_insert_with(|| (generation, Arc::new(Kernel::new(shape))));
        entry.0 = generation;
        entry.1.clone()
    }

    pub fn finish(&mut self) {
        let generation = self.generation;
        self.kernels.retain(|_, e| e.0 == generation);
    }
}

fn hash(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// An effect as compiled: its spec, the envelopes of its lanes by parameter
/// name, such as `cutoff_hz` or `bands.0.gain_db`, and a reverb's kernel.
/// Devices are built from it, each with state of its own.
#[derive(Clone, Debug)]
pub struct Plan {
    pub effect: Effect,
    pub lanes: BTreeMap<String, Arc<Envelope>>,
    kernel: Option<Arc<Kernel>>,
    rate: i64,
    /// A delay's time from each frame on, through the song's tempo steps.
    delay_times: Vec<(i64, usize)>,
    /// The song's beat at each frame, for an LFO whose rate is in beats.
    grid: Arc<Grid>,
    /// Frames by which the device delays its input.
    pub latency: usize,
    /// What decides whether another device's state fits this one: the type
    /// and whatever shapes the state. Levels and knobs are not part of it.
    pub signature: u64,
    /// Where an equalizer's output is tapped for the app's spectrum, when
    /// something wants to draw it.
    pub tap: Option<Arc<Tap>>,
    /// Where an analyzer's output goes, every frame, for the app's meters.
    pub ring: Option<Arc<Ring>>,
    /// Where a compressor, a limiter, a clipper, a de-esser or a gate leaves what it heard and
    /// took off, a hop at a time, for its panel.
    pub gauge: Option<Arc<Gauge>>,
    /// What an offline device of the person's own plays: its output as the
    /// host computed it, a frame for each frame of the timeline, or None
    /// while the host has not, when the device passes its input through.
    pub cache: Option<Arc<Vec<[f32; 2]>>>,
    /// A real-time device's code, which each unit runs an instance of.
    pub live: Option<Arc<dyn Live>>,
}

impl Plan {
    pub fn new(effect: &Effect, lanes: BTreeMap<String, Arc<Envelope>>, rate: i64, map: &TempoMap, kernels: &mut Kernels) -> Plan {
        let delay_times = match effect {
            Effect::Delay(d) => delay_times(d, map, rate),
            _ => Vec::new(),
        };
        let synced = match effect {
            Effect::Tremolo(e) => e.sweep.rate_beats.is_some(),
            Effect::Phaser(e) => e.sweep.rate_beats.is_some(),
            Effect::Flanger(e) => e.sweep.rate_beats.is_some(),
            _ => false,
        };
        let grid = Arc::new(if synced { Grid::new(map, rate) } else { Grid::default() });
        let moves = |name: &str| lanes.get(name).is_some_and(|e| e.constant().is_none());
        let mut kernel = None;
        let mut latency = 0;
        let signature = match effect {
            Effect::Filter(f) => hash(("filter", moves("cutoff_hz"), f.mode == FilterMode::Highpass, f.slope_db_per_octave)),
            Effect::Eq(e) => {
                // The static bands run as sections, moving or not; the
                // dynamic ones after them, each a section of its own.
                let still = |j: &usize| !dynamic(&e.bands[*j]);
                let moving = (0..e.bands.len()).filter(still).any(|j| ["freq_hz", "gain_db", "q"].iter().any(|f| moves(&format!("bands.{j}.{f}"))));
                let shapes = |keep: bool| e.bands.iter().filter(|b| dynamic(b) != keep).map(|b| (b.shape, b.sections())).collect::<Vec<_>>();
                if e.bands.iter().any(dynamic) {
                    hash(("eq", moving, shapes(true), shapes(false), effect.sidechain().is_some()))
                } else {
                    hash(("eq", moving, shapes(true)))
                }
            }
            Effect::Compressor(c) => hash(("compressor", effect.sidechain().is_some(), c.detector_highpass_hz.map(f64::to_bits), c.character)),
            Effect::Limiter(l) => {
                latency = Limiter::latency(l.lookahead_ms, rate as f64, l.true_peak);
                hash(("limiter", latency, l.true_peak))
            }
            Effect::Clipper(c) => {
                latency = Clipper::latency(c.oversample);
                hash(("clipper", c.oversample))
            }
            // The detector's filters and the shelf are tuned to the frequency.
            Effect::DeEsser(d) => hash(("de_esser", d.frequency_hz.to_bits(), d.mode, d.listen)),
            // The detector's filters and whether it hears a key.
            Effect::Gate(g) => hash((
                "gate",
                effect.sidechain().is_some(),
                g.detector_highpass_hz.map(f64::to_bits),
                g.detector_lowpass_hz.map(f64::to_bits),
            )),
            Effect::Delay(d) => {
                let cut = |hz: Option<f64>| hz.is_some_and(|hz| hz != 0.0);
                hash(("delay", &delay_times, cut(d.lowcut_hz), cut(d.highcut_hz), d.ping_pong))
            }
            Effect::Reverb(r) => {
                let shape = Shape {
                    space: r.space,
                    decay_seconds: r.decay_seconds,
                    predelay_ms: r.predelay_ms,
                    damping_hz: r.damping_hz,
                    lowcut_hz: r.lowcut_hz,
                    width_percent: r.width_percent,
                    seed: r.seed as u64,
                    rate: rate as u32,
                };
                kernel = Some(kernels.get(shape));
                hash(("reverb", shape.key()))
            }
            Effect::Chorus(_) => hash("chorus"),
            Effect::Tremolo(_) => hash("tremolo"),
            Effect::Phaser(p) => hash(("phaser", p.stages)),
            Effect::Flanger(_) => hash("flanger"),
            Effect::Saturation(s) => hash(("saturation", s.mode)),
            Effect::Overdrive(_) => hash("overdrive"),
            Effect::Amp(a) => {
                latency = amp::LATENCY;
                // With a crossover, the dry signal's alignment is fitted to
                // the knobs: a change of it fades through.
                let knob = |name: &str, value: f64| Param::new(value, lanes.get(name));
                let knobs = [knob("bass_db", a.bass_db), knob("mid_db", a.mid_db), knob("treble_db", a.treble_db)];
                let align = amp::alignment(a.voicing, a.cabinet, a.clean_below_hz, knobs, rate as f64);
                hash(("amp", a.voicing, a.cabinet.resolved(a.voicing), a.clean_below_hz.map(f64::to_bits), align))
            }
            Effect::Exciter(e) => {
                latency = exciter::LATENCY;
                hash(("exciter", e.band, e.harmonics, e.frequency_hz.to_bits()))
            }
            // A change of root or scale takes over the input and the voice
            // heard, which a fresh device would take 130 ms to fill; its id
            // is part of it, so that one pitch correction of a chain takes
            // over only the one it is.
            Effect::PitchCorrection(p) => {
                latency = pitch_correction::latency(rate as f64);
                hash(("pitch_correction", p.id.as_deref()))
            }
            // A polarity flip or a sum to mono is a jump, so a change of either
            // fades through rather than gliding. A delay is not part of it: a
            // new one crossfades from the old one's tap, from the input both
            // keep. Its id is, so a new utility takes over the input only of
            // the one it is, not of another the chain holds.
            Effect::Utility(u) => hash(("utility", u.id.as_deref(), u.invert, u.mono, u.mono_below_hz.map(f64::to_bits))),
            Effect::Analyzer(_) => hash("analyzer"),
            // A rack is laid out into its effects before any plan is made.
            Effect::Rack(_) => hash("rack"),
            // A device of the person's own: the program gives it its cache,
            // which is part of what it is.
            Effect::Device(d) => hash(("device", &d.name)),
        };
        Plan {
            effect: effect.clone(),
            lanes,
            kernel,
            rate,
            delay_times,
            grid,
            latency,
            signature,
            tap: None,
            ring: None,
            gauge: None,
            cache: None,
            live: None,
        }
    }

    /// Gives a device of the person's own what the host made of it: an
    /// offline device's cache, or a real-time device's code, which sets the
    /// latency and is part of the signature.
    pub fn with_made(&mut self, made: Option<Made>) {
        match made {
            Some(Made::Code(live)) => {
                self.latency = live.latency();
                self.signature = hash((self.signature, "live", live.signature()));
                self.live = Some(live);
            }
            Some(Made::Audio(audio)) => self.with_cache(Some(audio)),
            Some(Made::Notes(_)) | None => self.with_cache(None),
        }
    }

    /// Gives an offline device its cache, or none. Another cache is another
    /// device: a program with one swaps in through the dip rather than
    /// taking over, since its output jumps.
    pub fn with_cache(&mut self, cache: Option<Arc<Vec<[f32; 2]>>>) {
        self.signature = hash((self.signature, cache.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize)));
        self.cache = cache;
    }
}

/// An offline device of the person's own, as the engine plays it: its
/// output was computed by the host over the whole timeline, and the device
/// plays that back, a frame for each timeline frame of its input, in place
/// of what it is given. With no cache, or while the transport stands still
/// (when nothing on the timeline is heard), the input passes through.
pub struct Offline {
    audio: Option<Arc<Vec<[f32; 2]>>>,
}

impl Offline {
    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let Some(audio) = &self.audio else { return };
        if clock.step == 0 {
            return;
        }
        for (i, frame) in x.iter_mut().enumerate() {
            let at = clock.frame + i as i64;
            *frame = match usize::try_from(at).ok().and_then(|at| audio.get(at)) {
                Some(f) => [f64::from(f[0]), f64::from(f[1])],
                None => [0.0, 0.0],
            };
        }
    }

    /// Whether the device plays a cache, rather than passing through.
    pub fn cached(&self) -> bool {
        self.audio.is_some()
    }
}

/// A delay's time in frames at each step of the song's tempo, from the
/// step's frame on: one time for a song that keeps one tempo.
fn delay_times(d: &aaw_model::Delay, map: &TempoMap, rate: i64) -> Vec<(i64, usize)> {
    let mut times: Vec<(i64, usize)> = Vec::new();
    for (i, s) in map.steps().iter().enumerate() {
        let frames = frame(&d.time_exact(), s.bpm, rate).max(1) as usize;
        let at = if i == 0 { i64::MIN } else { map.frame(&s.beat, rate) };
        if times.last().is_none_or(|t| t.1 != frames) {
            times.push((at, frames));
        }
    }
    times
}

pub enum Device {
    /// A filter or equalizer with fixed coefficients.
    Sections(Cascade),
    /// A filter or equalizer that a lane moves.
    Moving(Svf),
    /// An equalizer with dynamic bands: its static bands, if it has any, as
    /// sections, then the dynamic ones, which hear `dry`, a copy of its
    /// input, or a key.
    DynamicEq { rest: Option<Box<Device>>, bands: DynamicBands, dry: Vec<Frame> },
    Compressor(Compressor),
    Limiter(Limiter),
    Clipper(Clipper),
    DeEsser(DeEsser),
    Gate(Gate),
    Delay(Delay),
    Reverb(Reverb),
    Chorus(Chorus),
    Tremolo(Tremolo),
    Phaser(Phaser),
    Flanger(Flanger),
    Saturation(Saturation),
    Overdrive(Overdrive),
    Amp(Box<Amp>),
    Exciter(Box<Exciter>),
    PitchCorrection(Box<PitchCorrection>),
    Utility(Utility),
    /// An analyzer, which changes nothing: what it shows is read from the
    /// unit's ring.
    Analyzer,
    /// A device of the person's own, offline: its cached output, or its
    /// input through.
    Offline(Offline),
    /// A device of the person's own, in real time: an instance of its code.
    Live(Box<dyn Running>),
}

/// A device in a chain.
pub struct Unit {
    pub device: Device,
    pub latency: usize,
    pub signature: u64,
    /// The ring the device's output is written to for the app's spectrum.
    tap: Option<Arc<Tap>>,
    /// The ring an analyzer's output is written to for the app's meters.
    ring: Option<Arc<Ring>>,
    /// A gain after the device: an equalizer's output.
    trim: Option<Trim>,
}

impl Unit {
    /// The device for an effect that is not bypassed. Blocks are at most
    /// `max_block` frames; after a live edit, values glide over `glide` frames.
    /// `stagger` numbers the reverbs of one renderer, which spread their work.
    pub fn new(plan: &Plan, max_block: usize, glide: usize, stagger: usize) -> Unit {
        let (effect, lanes) = (&plan.effect, &plan.lanes);
        let rate = plan.rate as f64;
        let param = |name: &str, value: f64| Param::new(value, lanes.get(name));
        let knob = |name: &str, value: f64| Knob::new(Param::new(value, lanes.get(name)), glide);
        let hopper = || Hopper::new(plan.gauge.clone());
        let lfo = |s: &aaw_model::Sweep| {
            let beats = s.beats_exact().and_then(|b| num_traits::ToPrimitive::to_f64(&b));
            Sweep::new(s.shape, beats, plan.grid.clone(), s.phase_percent, s.stereo_phase_degrees, knob("rate_hz", s.rate_hz), rate, max_block)
        };
        let device = match effect {
            Effect::Filter(f) => {
                let highpass = f.mode == FilterMode::Highpass;
                let order = (f.slope_db_per_octave / 6) as usize;
                let cutoff = param("cutoff_hz", f.cutoff_hz);
                if cutoff.moves() {
                    Device::Moving(Svf::new(svf::Shape::Filter { highpass, order }, vec![cutoff], rate))
                } else {
                    Device::Sections(Cascade::with_glide(butter(order, cutoff.value(), highpass, rate), glide))
                }
            }
            Effect::Eq(e) => {
                // The static bands, by their places in the equalizer.
                let still: Vec<(usize, &aaw_model::EqBand)> = e.bands.iter().enumerate().filter(|(_, b)| !dynamic(b)).collect();
                let params: Vec<Param> = still
                    .iter()
                    .flat_map(|(j, band)| {
                        [("freq_hz", band.freq_hz), ("gain_db", band.gain_db), ("q", band.q)]
                            .map(|(field, value)| param(&format!("bands.{j}.{field}"), value))
                    })
                    .collect();
                let rest = if params.iter().any(Param::moves) {
                    let bands = still.iter().map(|(_, band)| (band.shape, band.sections())).collect();
                    Device::Moving(Svf::new(svf::Shape::Eq { bands }, params, rate))
                } else {
                    let sections = still
                        .iter()
                        .zip(params.chunks(3))
                        .flat_map(|((_, spec), p)| {
                            let mut still = (*spec).clone();
                            (still.freq_hz, still.gain_db, still.q) = (p[0].value(), p[1].value(), p[2].value());
                            sections(&still, rate)
                        })
                        .collect();
                    Device::Sections(Cascade::with_glide(sections, glide))
                };
                let moving: Vec<DynamicBand> = e
                    .bands
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| dynamic(b))
                    .map(|(j, b)| {
                        let range = b.dynamic_db.unwrap_or(0.0);
                        DynamicBand {
                            shape: b.shape,
                            sign: if range < 0.0 { -1.0 } else { 1.0 },
                            range: range.abs(),
                            freq: knob(&format!("bands.{j}.freq_hz"), b.freq_hz),
                            gain: knob(&format!("bands.{j}.gain_db"), b.gain_db),
                            q: knob(&format!("bands.{j}.q"), b.q),
                            threshold: knob(&format!("bands.{j}.threshold_db"), b.threshold_db),
                        }
                    })
                    .collect();
                if moving.is_empty() {
                    rest
                } else {
                    Device::DynamicEq {
                        rest: (!still.is_empty()).then(|| Box::new(rest)),
                        bands: DynamicBands::new(moving, e.attack_ms, e.release_ms, rate, max_block),
                        dry: vec![[0.0; 2]; max_block],
                    }
                }
            }
            Effect::Compressor(c) => {
                let settings = CompressorSettings {
                    ratio: c.ratio,
                    attack_ms: c.attack_ms,
                    release_ms: c.release_ms,
                    knee_db: c.knee_db,
                    detector_highpass_hz: c.detector_highpass_hz,
                    character: c.character,
                };
                let mut d = Compressor::new(
                    settings,
                    knob("threshold_db", c.threshold_db),
                    knob("makeup_db", c.makeup_db),
                    knob("mix_percent", c.mix_percent),
                    rate,
                    max_block,
                );
                d.hopper = hopper();
                Device::Compressor(d)
            }
            Effect::Limiter(l) => {
                let mut d = Limiter::new(l.ceiling_db, l.release_ms, l.lookahead_ms, l.true_peak, rate);
                d.hopper = hopper();
                Device::Limiter(d)
            }
            Effect::Clipper(c) => {
                let mut d = Clipper::new(
                    c.oversample,
                    knob("ceiling_db", c.ceiling_db),
                    knob("drive_db", c.drive_db),
                    knob("knee_db", c.knee_db),
                    max_block,
                );
                d.hopper = hopper();
                Device::Clipper(d)
            }
            Effect::DeEsser(d) => {
                let settings = DeEsserSettings {
                    frequency_hz: d.frequency_hz,
                    split: d.mode == DeEsserMode::Split,
                    listen: d.listen,
                };
                let mut e = DeEsser::new(settings, knob("threshold_db", d.threshold_db), knob("range_db", d.range_db), rate, max_block);
                e.hopper = hopper();
                Device::DeEsser(e)
            }
            Effect::Gate(g) => {
                let settings = GateSettings {
                    attack_ms: g.attack_ms,
                    hold_ms: g.hold_ms,
                    release_ms: g.release_ms,
                    hysteresis_db: g.hysteresis_db,
                    detector_highpass_hz: g.detector_highpass_hz,
                    detector_lowpass_hz: g.detector_lowpass_hz,
                };
                let mut d = Gate::new(settings, knob("threshold_db", g.threshold_db), knob("range_db", g.range_db), rate, max_block);
                d.hopper = hopper();
                Device::Gate(d)
            }
            Effect::Delay(d) => Device::Delay(Delay::new(
                plan.delay_times.clone(),
                d.lowcut_hz,
                d.highcut_hz,
                d.ping_pong,
                knob("feedback_percent", d.feedback_percent),
                knob("mix_percent", d.mix_percent),
                rate,
                max_block,
                glide,
            )),
            Effect::Reverb(r) => {
                let kernel = plan.kernel.clone().expect("a reverb's plan has its kernel");
                Device::Reverb(Reverb::new(kernel, knob("mix_percent", r.mix_percent), max_block, stagger * 37 % 256))
            }
            Effect::Chorus(c) => Device::Chorus(Chorus::new(
                knob("rate_hz", c.rate_hz),
                knob("depth_ms", c.depth_ms),
                knob("delay_ms", c.delay_ms),
                knob("mix_percent", c.mix_percent),
                rate,
                max_block,
            )),
            Effect::Tremolo(e) => Device::Tremolo(Tremolo::new(lfo(&e.sweep), knob("depth_percent", e.depth_percent), max_block)),
            Effect::Phaser(e) => Device::Phaser(Phaser::new(
                lfo(&e.sweep),
                knob("low_hz", e.low_hz),
                knob("high_hz", e.high_hz),
                e.stages as usize,
                knob("feedback_percent", e.feedback_percent),
                knob("mix_percent", e.mix_percent),
                rate,
                max_block,
            )),
            Effect::Flanger(e) => Device::Flanger(Flanger::new(
                lfo(&e.sweep),
                knob("delay_ms", e.delay_ms),
                knob("depth_ms", e.depth_ms),
                knob("feedback_percent", e.feedback_percent),
                knob("mix_percent", e.mix_percent),
                rate,
                max_block,
            )),
            Effect::Saturation(s) => Device::Saturation(Saturation::new(
                s.mode,
                knob("drive_db", s.drive_db),
                knob("output_db", s.output_db),
                knob("mix_percent", s.mix_percent),
                rate,
                max_block,
            )),
            Effect::Overdrive(o) => Device::Overdrive(Overdrive::new(
                knob("drive_db", o.drive_db),
                param("tone_hz", o.tone_hz),
                knob("output_db", o.output_db),
                knob("mix_percent", o.mix_percent),
                rate,
                max_block,
            )),
            Effect::Amp(a) => Device::Amp(Box::new(Amp::new(
                a.voicing,
                a.cabinet,
                a.clean_below_hz,
                knob("gain_db", a.gain_db),
                [param("bass_db", a.bass_db), param("mid_db", a.mid_db), param("treble_db", a.treble_db)],
                knob("output_db", a.output_db),
                knob("mix_percent", a.mix_percent),
                rate,
                max_block,
            ))),
            Effect::Exciter(e) => Device::Exciter(Box::new(Exciter::new(
                e.band,
                e.frequency_hz,
                e.harmonics,
                knob("drive_db", e.drive_db),
                knob("mix_percent", e.mix_percent),
                rate,
                max_block,
            ))),
            Effect::PitchCorrection(p) => Device::PitchCorrection(Box::new(PitchCorrection::new(
                pitch_correction::classes(p.root_class(), p.degrees()),
                knob("speed_ms", p.speed_ms),
                knob("vibrato_percent", p.vibrato_percent),
                knob("drift_percent", p.drift_percent),
                p.bypass,
                rate,
                max_block,
            ))),
            Effect::Utility(u) => Device::Utility(Utility::new(
                u.invert,
                u.mono,
                u.mono_below_hz,
                u.delay_ms,
                knob("gain_db", u.gain_db),
                knob("pan", u.pan),
                knob("width_percent", u.width_percent),
                rate,
                max_block,
            )),
            Effect::Analyzer(_) => Device::Analyzer,
            // The program lays a rack out into its effects; a rack itself
            // changes nothing.
            Effect::Rack(_) => Device::Analyzer,
            Effect::Device(d) => match &plan.live {
                Some(live) => Device::Live(live.instance(d, lanes)),
                None => Device::Offline(Offline { audio: plan.cache.clone() }),
            },
        };
        let trim = match effect {
            Effect::Eq(e) => Some(Trim::new(knob("output_db", e.output_db), max_block)),
            _ => None,
        };
        Unit {
            device,
            latency: plan.latency,
            signature: plan.signature,
            tap: plan.tap.clone(),
            ring: plan.ring.clone(),
            trim,
        }
    }

    /// Processes a block in place. `clock` is where the block's input is on
    /// the timeline; `key` is a sidechain's audio for the same frames.
    pub fn process(&mut self, x: &mut [Frame], key: Option<&[Frame]>, clock: Clock) {
        match &mut self.device {
            Device::Sections(d) => d.process(x),
            Device::Moving(d) => d.process(x, clock),
            Device::DynamicEq { rest, bands, dry } => {
                let n = x.len();
                dry[..n].copy_from_slice(x);
                match rest.as_deref_mut() {
                    Some(Device::Sections(d)) => d.process(x),
                    Some(Device::Moving(d)) => d.process(x, clock),
                    _ => {}
                }
                bands.process(x, key.unwrap_or(&dry[..n]), clock);
            }
            Device::Compressor(d) => d.process(x, key, clock),
            Device::Limiter(d) => d.process(x, clock),
            Device::Clipper(d) => d.process(x, clock),
            Device::DeEsser(d) => d.process(x, clock),
            Device::Gate(d) => d.process(x, key, clock),
            Device::Delay(d) => d.process(x, clock),
            Device::Reverb(d) => d.process(x, clock),
            Device::Chorus(d) => d.process(x, clock),
            Device::Tremolo(d) => d.process(x, clock),
            Device::Phaser(d) => d.process(x, clock),
            Device::Flanger(d) => d.process(x, clock),
            Device::Saturation(d) => d.process(x, clock),
            Device::Overdrive(d) => d.process(x, clock),
            Device::Amp(d) => d.process(x, clock),
            Device::Exciter(d) => d.process(x, clock),
            Device::PitchCorrection(d) => d.process(x, clock),
            Device::Utility(d) => d.process(x, clock),
            Device::Analyzer => {}
            Device::Offline(d) => d.process(x, clock),
            Device::Live(d) => d.process(x, clock),
        }
        if let Some(trim) = &mut self.trim {
            trim.process(x, clock);
        }
        if let Some(tap) = &self.tap {
            tap.write(x);
        }
        if let Some(ring) = &self.ring {
            ring.write(x);
        }
    }

    /// Continues from the state of a unit with the same signature, which a
    /// program being replaced was playing: tails ring on, and levels and knobs
    /// glide from where they were. `old` is left with state to be freed off
    /// the audio thread. Does not allocate.
    pub fn take_over(&mut self, old: &mut Unit) {
        if let (Some(new), Some(was)) = (&mut self.trim, &old.trim) {
            new.take_over(was);
        }
        match (&mut self.device, &mut old.device) {
            (Device::Sections(new), Device::Sections(was)) => new.take_over(was),
            (Device::Moving(new), Device::Moving(was)) => new.take_over(was),
            (Device::DynamicEq { rest: new_rest, bands: new, .. }, Device::DynamicEq { rest: was_rest, bands: was, .. }) => {
                match (new_rest.as_deref_mut(), was_rest.as_deref()) {
                    (Some(Device::Sections(new)), Some(Device::Sections(was))) => new.take_over(was),
                    (Some(Device::Moving(new)), Some(Device::Moving(was))) => new.take_over(was),
                    _ => {}
                }
                new.take_over(was);
            }
            (Device::Compressor(new), Device::Compressor(was)) => new.take_over(was),
            (Device::Limiter(new), Device::Limiter(was)) => new.take_over(was),
            (Device::Clipper(new), Device::Clipper(was)) => new.take_over(was),
            (Device::DeEsser(new), Device::DeEsser(was)) => new.take_over(was),
            (Device::Gate(new), Device::Gate(was)) => new.take_over(was),
            (Device::Delay(new), Device::Delay(was)) => new.take_over(was),
            (Device::Reverb(new), Device::Reverb(was)) => new.take_over(was),
            (Device::Chorus(new), Device::Chorus(was)) => new.take_over(was),
            (Device::Tremolo(new), Device::Tremolo(was)) => new.take_over(was),
            (Device::Phaser(new), Device::Phaser(was)) => new.take_over(was),
            (Device::Flanger(new), Device::Flanger(was)) => new.take_over(was),
            (Device::Saturation(new), Device::Saturation(was)) => new.take_over(was),
            (Device::Overdrive(new), Device::Overdrive(was)) => new.take_over(was),
            (Device::Amp(new), Device::Amp(was)) => new.take_over(was),
            (Device::Exciter(new), Device::Exciter(was)) => new.take_over(was),
            (Device::PitchCorrection(new), Device::PitchCorrection(was)) => new.take_over(was),
            (Device::Utility(new), Device::Utility(was)) => new.take_over(was),
            (Device::Live(new), Device::Live(was)) => new.take_over(was.as_mut()),
            _ => {}
        }
    }

    /// Gain reduction so far, for a compressor, a limiter, a clipper, a de-esser or a gate.
    pub fn reduction(&self) -> Option<&Reductions> {
        match &self.device {
            Device::Compressor(d) => Some(&d.reduction),
            Device::Limiter(d) => Some(&d.reduction),
            Device::Clipper(d) => Some(&d.reduction),
            Device::DeEsser(d) => Some(&d.reduction),
            Device::Gate(d) => Some(&d.reduction),
            Device::DynamicEq { bands, .. } => Some(&bands.reduction),
            _ => None,
        }
    }

    /// Has a compressor, a limiter, a clipper, a de-esser or a gate measure its reduction between these
    /// timeline frames apart, for a render's sections.
    pub fn split_reduction(&mut self, edges: &[i64]) {
        match &mut self.device {
            Device::Compressor(d) => d.reduction.split(edges),
            Device::Limiter(d) => d.reduction.split(edges),
            Device::Clipper(d) => d.reduction.split(edges),
            Device::DeEsser(d) => d.reduction.split(edges),
            Device::Gate(d) => d.reduction.split(edges),
            Device::DynamicEq { bands, .. } => bands.reduction.split(edges),
            _ => {}
        }
    }
}

#[cfg(test)]
mod offline_tests {
    use super::*;

    #[test]
    fn a_utilitys_delay_is_not_its_signature_so_a_new_one_takes_over_its_input() {
        let plan = |delay_ms: f64, id: Option<&str>| {
            let e = aaw_model::Effect::Utility(aaw_model::Utility {
                id: id.map(str::to_string),
                gain_db: 0.0,
                pan: 0.0,
                width_percent: 100.0,
                mono: false,
                mono_below_hz: None,
                invert: aaw_model::Invert::None,
                delay_ms,
                bypass: false,
            });
            Plan::new(&e, BTreeMap::new(), 48000, &aaw_model::TempoMap::constant(120.0), &mut Kernels::default())
        };
        assert_eq!(plan(0.0, Some("align")).signature, plan(3.4, Some("align")).signature);
        assert_eq!(plan(3.4, None).signature, plan(60.0, None).signature);
        assert_ne!(plan(3.4, Some("align")).signature, plan(3.4, Some("trim")).signature);
        assert_ne!(plan(3.4, Some("align")).signature, plan(3.4, None).signature);
    }

    #[test]
    fn a_pitch_corrections_scale_is_not_its_signature_so_a_new_one_takes_over_the_voice() {
        let plan = |root: &str, scale: &str, id: Option<&str>| {
            let e = aaw_model::Effect::PitchCorrection(aaw_model::PitchCorrection {
                id: id.map(str::to_string),
                root: root.into(),
                scale: scale.into(),
                speed_ms: 20.0,
                vibrato_percent: 100.0,
                drift_percent: 50.0,
                bypass: false,
            });
            Plan::new(&e, BTreeMap::new(), 48000, &aaw_model::TempoMap::constant(120.0), &mut Kernels::default())
        };
        assert_eq!(plan("C", "chromatic", Some("tune")).signature, plan("A", "minor", Some("tune")).signature);
        assert_eq!(plan("C", "chromatic", None).signature, plan("D", "blues", None).signature);
        assert_ne!(plan("C", "chromatic", Some("lead")).signature, plan("C", "chromatic", Some("double")).signature);
        assert_eq!(plan("C", "chromatic", None).latency, crate::pitch_correction::latency(48000.0));
    }

    #[test]
    fn an_offline_device_plays_its_cache_by_the_timeline_and_passes_through_without_one() {
        let cache: Arc<Vec<[f32; 2]>> = Arc::new((0..100).map(|i| [i as f32, -(i as f32)]).collect());
        let mut d = Offline { audio: Some(cache.clone()) };
        let mut x = vec![[7.0, 7.0]; 8];
        // Rolling at frame 96: the cache's last four frames, then silence past its end.
        d.process(&mut x, Clock { frame: 96, step: 1, total: 100 });
        assert_eq!(x[0], [96.0, -96.0]);
        assert_eq!(x[3], [99.0, -99.0]);
        assert_eq!(x[4], [0.0, 0.0]);
        // Before frame zero, silence; stopped, the input passes through.
        let mut x = vec![[7.0, 7.0]; 4];
        d.process(&mut x, Clock { frame: -2, step: 1, total: 100 });
        assert_eq!((x[0], x[2]), ([0.0, 0.0], [0.0, 0.0]));
        let mut x = vec![[7.0, 7.0]; 4];
        d.process(&mut x, Clock { frame: 10, step: 0, total: 100 });
        assert_eq!(x[0], [7.0, 7.0]);
        // No cache: the input passes through, and the plan's signature tells the two apart.
        let mut none = Offline { audio: None };
        let mut x = vec![[7.0, 7.0]; 4];
        none.process(&mut x, Clock { frame: 10, step: 1, total: 100 });
        assert_eq!(x[3], [7.0, 7.0]);
        assert!(!none.cached() && d.cached());
        let e = aaw_model::Effect::Device(aaw_model::Device {
            id: None,
            name: "tilt".into(),
            version: None,
            fields: Default::default(),
            bypass: false,
        });
        let mut a = Plan::new(&e, BTreeMap::new(), 48000, &aaw_model::TempoMap::constant(120.0), &mut Kernels::default());
        let mut b = a.clone();
        let without = a.signature;
        a.with_cache(Some(cache.clone()));
        b.with_cache(Some(cache));
        assert_eq!(a.signature, b.signature, "the same cache is the same device");
        assert_ne!(a.signature, without, "a cache is another device than none");
        let unit = Unit::new(&a, 64, 16, 0);
        assert!(matches!(unit.device, Device::Offline(_)));
    }
}

/// Whether an equalizer's band moves with what it hears: a bell or a shelf
/// with `dynamic_db`.
fn dynamic(band: &aaw_model::EqBand) -> bool {
    band.is_dynamic()
}

#[cfg(test)]
mod dynamic_eq_tests {
    use super::*;
    use aaw_model::{BandShape, Eq, EqBand};
    use std::f64::consts::PI;

    const RATE: f64 = 48000.0;

    fn band(shape: BandShape, freq_hz: f64, gain_db: f64, q: f64, dynamic_db: Option<f64>, threshold_db: f64) -> EqBand {
        EqBand { shape, freq_hz, gain_db, q, slope_db_per_octave: 12, dynamic_db, threshold_db }
    }

    fn unit(bands: Vec<EqBand>, sidechain: Option<&str>) -> Unit {
        let effect = Effect::Eq(Eq {
            id: None,
            output_db: 0.0,
            bands,
            attack_ms: 5.0,
            release_ms: 100.0,
            sidechain: sidechain.map(str::to_string),
            bypass: false,
        });
        let plan = Plan::new(&effect, BTreeMap::new(), RATE as i64, &TempoMap::constant(120.0), &mut Kernels::default());
        Unit::new(&plan, 4096, 240, 0)
    }

    fn tone(hz: f64, db: f64, n: usize) -> Vec<Frame> {
        let a = 10f64.powf(db / 20.0);
        (0..n).map(|i| [a * (2.0 * PI * hz * i as f64 / RATE).sin(); 2]).collect()
    }

    fn sum(a: &[Frame], b: &[Frame]) -> Vec<Frame> {
        a.iter().zip(b).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect()
    }

    fn run(u: &mut Unit, x: &[Frame], key: Option<&[Frame]>, sizes: &mut dyn FnMut() -> usize) -> Vec<Frame> {
        let mut y = x.to_vec();
        let mut at = 0;
        while at < y.len() {
            let n = sizes().min(y.len() - at).min(4096);
            let clock = Clock { frame: at as i64, step: 1, total: 1 << 40 };
            u.process(&mut y[at..at + n], key.map(|k| &k[at..at + n]), clock);
            at += n;
        }
        y
    }

    fn whole(u: &mut Unit, x: &[Frame], key: Option<&[Frame]>) -> Vec<Frame> {
        run(u, x, key, &mut || 4096)
    }

    /// The amplitude of the tone at `hz` over the second half of `y`, in dB.
    fn tone_db(y: &[Frame], hz: f64) -> f64 {
        let half = &y[y.len() / 2..];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, f) in half.iter().enumerate() {
            let w = 2.0 * PI * hz * i as f64 / RATE;
            re += f[0] * w.cos();
            im += f[0] * w.sin();
        }
        20.0 * (2.0 * (re * re + im * im).sqrt() / half.len() as f64).log10()
    }

    #[test]
    fn a_band_under_its_threshold_is_the_static_band() {
        let x = sum(&tone(300.0, -12.0, 48000), &tone(1000.0, -20.0, 48000));
        let still = whole(&mut unit(vec![band(BandShape::Bell, 1000.0, -3.0, 1.0, None, -30.0)], None), &x, None);
        let quiet = whole(&mut unit(vec![band(BandShape::Bell, 1000.0, -3.0, 1.0, Some(-6.0), 0.0)], None), &x, None);
        let worst = still.iter().zip(&quiet).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f64::max);
        assert!(worst < 1e-9, "{worst}");
    }

    #[test]
    fn a_bell_holds_what_it_hears_at_its_threshold_up_to_its_range() {
        let x = tone(1000.0, -20.0, 48000);
        let cut = |dynamic: f64, threshold: f64| {
            let y = whole(&mut unit(vec![band(BandShape::Bell, 1000.0, 0.0, 1.0, Some(dynamic), threshold)], None), &x, None);
            tone_db(&y, 1000.0) - tone_db(&x, 1000.0)
        };
        // 4 dB over: 4 down; 10 over with a range of 6: 6 down; a lift moves up.
        assert!((cut(-6.0, -24.0) + 4.0).abs() < 0.2, "{}", cut(-6.0, -24.0));
        assert!((cut(-6.0, -30.0) + 6.0).abs() < 0.05, "{}", cut(-6.0, -30.0));
        assert!((cut(6.0, -24.0) - 4.0).abs() < 0.2, "{}", cut(6.0, -24.0));
        // A tone an octave and a half away is not heard, and passes.
        let far = tone(2828.0, -20.0, 48000);
        let y = whole(&mut unit(vec![band(BandShape::Bell, 1000.0, 0.0, 1.0, Some(-6.0), -24.0)], None), &far, None);
        assert!((tone_db(&y, 2828.0) - tone_db(&far, 2828.0)).abs() < 0.01);
    }

    #[test]
    fn a_shelf_hears_its_own_side() {
        let low = tone(80.0, -20.0, 48000);
        let high = tone(6000.0, -20.0, 48000);
        let shelf = |shape, hz| unit(vec![band(shape, hz, 0.0, 0.71, Some(-6.0), -24.0)], None);
        // A low shelf at 200 Hz cuts a tone at 80 and lets one at 6 kHz be.
        let y = whole(&mut shelf(BandShape::LowShelf, 200.0), &low, None);
        let moved = tone_db(&y, 80.0) - tone_db(&low, 80.0);
        assert!((-4.5..-3.0).contains(&moved), "{moved}");
        let y = whole(&mut shelf(BandShape::LowShelf, 200.0), &high, None);
        assert!((tone_db(&y, 6000.0) - tone_db(&high, 6000.0)).abs() < 0.01);
        // A high shelf at 2 kHz, the other way about.
        let y = whole(&mut shelf(BandShape::HighShelf, 2000.0), &high, None);
        let moved = tone_db(&y, 6000.0) - tone_db(&high, 6000.0);
        assert!((-4.5..-3.0).contains(&moved), "{moved}");
        let y = whole(&mut shelf(BandShape::HighShelf, 2000.0), &low, None);
        assert!((tone_db(&y, 80.0) - tone_db(&low, 80.0)).abs() < 0.01);
    }

    #[test]
    fn a_key_moves_a_band_on_a_signal_under_its_threshold() {
        let quiet = tone(1000.0, -40.0, 48000);
        let loud = tone(1000.0, -10.0, 48000);
        let bands = || vec![band(BandShape::Bell, 1000.0, 0.0, 1.0, Some(-12.0), -30.0)];
        let y = whole(&mut unit(bands(), Some("kick")), &quiet, Some(&loud));
        assert!((tone_db(&y, 1000.0) - tone_db(&quiet, 1000.0) + 12.0).abs() < 0.05);
        let y = whole(&mut unit(bands(), None), &quiet, None);
        assert!((tone_db(&y, 1000.0) - tone_db(&quiet, 1000.0)).abs() < 0.01);
    }

    #[test]
    fn dynamic_bands_do_not_depend_on_blocks_and_take_over() {
        // A loud tone that comes and goes, under a static band and two dynamic ones.
        let x: Vec<Frame> = sum(&tone(1000.0, -14.0, 60000), &tone(150.0, -18.0, 60000))
            .iter()
            .enumerate()
            .map(|(i, f)| if (i / 9000) % 2 == 0 { *f } else { [f[0] * 0.05, f[1] * 0.05] })
            .collect();
        let bands = || {
            vec![
                band(BandShape::Highpass, 40.0, 0.0, 0.71, None, -30.0),
                band(BandShape::Bell, 1000.0, -2.0, 1.4, Some(-8.0), -26.0),
                band(BandShape::LowShelf, 200.0, 0.0, 0.71, Some(4.0), -30.0),
            ]
        };
        let all = whole(&mut unit(bands(), None), &x, None);
        let mut size = 1;
        let pieces = run(&mut unit(bands(), None), &x, None, &mut || {
            size = size * 5 % 997 + 1;
            size
        });
        assert_eq!(all, pieces);
        let mut first = unit(bands(), None);
        let mut halves = whole(&mut first, &x[..17000], None);
        let mut second = unit(bands(), None);
        second.take_over(&mut first);
        let mut rest = x[17000..].to_vec();
        let mut at = 17000;
        for chunk in rest.chunks_mut(4096) {
            let clock = Clock { frame: at as i64, step: 1, total: 1 << 40 };
            second.process(chunk, None, clock);
            at += chunk.len();
        }
        halves.extend(rest);
        assert_eq!(all, halves);
        // It reports the most a band moved.
        let mut u = unit(bands(), None);
        whole(&mut u, &x, None);
        let r = u.reduction().expect("a dynamic eq reports").whole;
        assert!(r.max > 5.0 && r.max <= 8.0, "{}", r.max);
    }
}

#[cfg(test)]
mod amp_tests {
    use super::*;
    use aaw_model::{Amp as AmpEffect, AmpCabinet, AmpVoicing, TempoMap};

    fn signature(bass_db: f64, clean_below_hz: Option<f64>) -> u64 {
        let effect = Effect::Amp(AmpEffect {
            id: None,
            voicing: AmpVoicing::Crunch,
            gain_db: 12.0,
            bass_db,
            mid_db: 0.0,
            treble_db: 0.0,
            cabinet: AmpCabinet::Matched,
            clean_below_hz,
            output_db: 0.0,
            mix_percent: 100.0,
            bypass: false,
        });
        let plan = Plan::new(&effect, BTreeMap::new(), 48000, &TempoMap::constant(120.0), &mut Kernels::default());
        assert_eq!(plan.latency, crate::amp::LATENCY);
        plan.signature
    }

    #[test]
    fn a_knob_glides_and_with_a_crossover_a_new_alignment_fades_through() {
        // Without a crossover a knob is a knob: the amp takes over and glides.
        assert_eq!(signature(0.0, None), signature(10.0, None));
        // With one, the dry signal's alignment is fitted to the knobs, and an
        // amp turned another way is another device, which the program fades to.
        let knobs = |bass: f64| [Param::fixed(bass), Param::fixed(0.0), Param::fixed(0.0)];
        let (flat, boosted) = (
            crate::amp::alignment(AmpVoicing::Crunch, AmpCabinet::Matched, Some(100.0), knobs(0.0), 48000.0),
            crate::amp::alignment(AmpVoicing::Crunch, AmpCabinet::Matched, Some(100.0), knobs(10.0), 48000.0),
        );
        assert_ne!(flat, boosted);
        assert_ne!(signature(0.0, Some(100.0)), signature(10.0, Some(100.0)));
        // The same knobs fit the same alignment.
        assert_eq!(signature(10.0, Some(100.0)), signature(10.0, Some(100.0)));
    }
}
