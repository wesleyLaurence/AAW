//! An effect built for processing: the device its spec and lanes call for.
//!
//! A constant lane becomes the spec's static value, so the device renders
//! exactly as the static spec would; only moving lanes take the automated path.

use crate::biquad::{butter, sections, Cascade};
use crate::chorus::Chorus;
use crate::clipper::Clipper;
use crate::delay::Delay;
use crate::dynamics::{Compressor, CompressorSettings, DeEsser, DeEsserSettings, Gate, GateSettings, Limiter, Reductions};
use crate::envelope::{Envelope, Knob, Param};
use crate::gauge::{Gauge, Hopper};
use crate::meter::Ring;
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
    kernels: HashMap<[u64; 7], (u64, Arc<Kernel>)>,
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
        let moves = |name: &str| lanes.get(name).is_some_and(|e| e.constant().is_none());
        let mut kernel = None;
        let mut latency = 0;
        let signature = match effect {
            Effect::Filter(f) => hash(("filter", moves("cutoff_hz"), f.mode == FilterMode::Highpass, f.slope_db_per_octave)),
            Effect::Eq(e) => {
                let moving = (0..e.bands.len()).any(|j| ["freq_hz", "gain_db", "q"].iter().any(|f| moves(&format!("bands.{j}.{f}"))));
                hash(("eq", moving, e.bands.iter().map(|b| (b.shape, b.sections())).collect::<Vec<_>>()))
            }
            Effect::Compressor(c) => hash(("compressor", effect.sidechain().is_some(), c.detector_highpass_hz.map(f64::to_bits))),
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
            Effect::Saturation(s) => hash(("saturation", s.mode)),
            Effect::Overdrive(_) => hash("overdrive"),
            // A polarity flip or a sum to mono is a jump, so a change of either
            // fades through rather than gliding.
            Effect::Utility(u) => hash(("utility", u.invert, u.mono, u.mono_below_hz.map(f64::to_bits))),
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
    Compressor(Compressor),
    Limiter(Limiter),
    Clipper(Clipper),
    DeEsser(DeEsser),
    Gate(Gate),
    Delay(Delay),
    Reverb(Reverb),
    Chorus(Chorus),
    Saturation(Saturation),
    Overdrive(Overdrive),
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
                let params: Vec<Param> = e
                    .bands
                    .iter()
                    .enumerate()
                    .flat_map(|(j, band)| {
                        [("freq_hz", band.freq_hz), ("gain_db", band.gain_db), ("q", band.q)]
                            .map(|(field, value)| param(&format!("bands.{j}.{field}"), value))
                    })
                    .collect();
                if params.iter().any(Param::moves) {
                    let bands = e.bands.iter().map(|band| (band.shape, band.sections())).collect();
                    Device::Moving(Svf::new(svf::Shape::Eq { bands }, params, rate))
                } else {
                    let sections = e
                        .bands
                        .iter()
                        .zip(params.chunks(3))
                        .flat_map(|(spec, p)| {
                            let mut still = spec.clone();
                            (still.freq_hz, still.gain_db, still.q) = (p[0].value(), p[1].value(), p[2].value());
                            sections(&still, rate)
                        })
                        .collect();
                    Device::Sections(Cascade::with_glide(sections, glide))
                }
            }
            Effect::Compressor(c) => {
                let settings = CompressorSettings {
                    ratio: c.ratio,
                    attack_ms: c.attack_ms,
                    release_ms: c.release_ms,
                    knee_db: c.knee_db,
                    detector_highpass_hz: c.detector_highpass_hz,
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
            Effect::Utility(u) => Device::Utility(Utility::new(
                u.invert,
                u.mono,
                u.mono_below_hz,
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
            Device::Compressor(d) => d.process(x, key, clock),
            Device::Limiter(d) => d.process(x, clock),
            Device::Clipper(d) => d.process(x, clock),
            Device::DeEsser(d) => d.process(x, clock),
            Device::Gate(d) => d.process(x, key, clock),
            Device::Delay(d) => d.process(x, clock),
            Device::Reverb(d) => d.process(x, clock),
            Device::Chorus(d) => d.process(x, clock),
            Device::Saturation(d) => d.process(x, clock),
            Device::Overdrive(d) => d.process(x, clock),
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
            (Device::Compressor(new), Device::Compressor(was)) => new.take_over(was),
            (Device::Limiter(new), Device::Limiter(was)) => new.take_over(was),
            (Device::Clipper(new), Device::Clipper(was)) => new.take_over(was),
            (Device::DeEsser(new), Device::DeEsser(was)) => new.take_over(was),
            (Device::Gate(new), Device::Gate(was)) => new.take_over(was),
            (Device::Delay(new), Device::Delay(was)) => new.take_over(was),
            (Device::Reverb(new), Device::Reverb(was)) => new.take_over(was),
            (Device::Chorus(new), Device::Chorus(was)) => new.take_over(was),
            (Device::Saturation(new), Device::Saturation(was)) => new.take_over(was),
            (Device::Overdrive(new), Device::Overdrive(was)) => new.take_over(was),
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
            _ => {}
        }
    }
}

#[cfg(test)]
mod offline_tests {
    use super::*;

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
