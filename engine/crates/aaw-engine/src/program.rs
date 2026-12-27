//! A song compiled for playback: every voice's prepared audio and parameters,
//! each channel's effect chain and levels with their automation, the routing
//! between them and the delays that align their latencies. Compiled off the
//! audio thread; a `Renderer` plays it.
//!
//! Latency. The limiter delays its input by its look-ahead and an
//! oversampled clipper by its filters. Every other path is delayed to match:
//! a track keyed by a source with latency renders its voices that much later,
//! tracks are delayed to the slowest track before their faders and sends,
//! returns to the slowest return, and the output trails a voice by `latency`
//! frames in all.

use crate::sndfile;
use crate::stretch::{self, MARGIN_SECONDS};
use aaw_dsp::device::{Kernels, Plan};
use aaw_dsp::instrument::InstrumentPlan;
pub use aaw_dsp::spectrum::Taps;
use aaw_dsp::envelope::{Envelope, Param};
use aaw_dsp::resample::{repitch_ratio, resample_poly};
use aaw_dsp::synth::{track_seed, Patch};
use aaw_dsp::wavetable::Wavetable;
use aaw_model::rules::{midi, target, Owner, TargetKind, MIDDLE_C};
use aaw_model::schedule::{track_notes, track_triggers, NoteOn, Trigger};
use aaw_model::{AudioClip, Beat, Effect, FadeCurve, Lane, Pad, Project, Stretch, Stretcher, TempoMap};
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// A pad's source after trim, reverse, downmix and repitch: interleaved frames.
#[derive(Debug)]
pub struct Prepared {
    pub channels: usize,
    pub data: Vec<f64>,
}

impl Prepared {
    pub fn frames(&self) -> usize {
        self.data.len() / self.channels
    }
}

/// One hit: a prepared buffer and the gains and envelope it plays with.
#[derive(Clone, Debug)]
pub struct Voice {
    pub start: i64,
    pub audio: Arc<Prepared>,
    /// `stereo_pan` gains for the pad: equal-power for mono, balance for stereo.
    pub pan: [f64; 2],
    pub gain: f64,
    pub velocity: f64,
    pub attack: usize,
    pub release: usize,
    pub length: usize,
    /// The shape of its fades: a line for a pad, a clip's own for an audio clip.
    pub curve: FadeCurve,
}

/// A fade's level when it is `x` of the way from silence to full.
#[inline]
fn shape(curve: FadeCurve, x: f64) -> f64 {
    match curve {
        FadeCurve::Linear => x,
        FadeCurve::EqualPower => (x * PI / 2.0).sin(),
    }
}

impl Voice {
    /// The voice's output at its frame `i` for channel `c`, as `Voice.process`.
    #[inline]
    pub fn sample(&self, i: usize, c: usize) -> f64 {
        let p = if self.audio.channels == 1 {
            self.audio.data[i]
        } else {
            self.audio.data[i * 2 + c]
        };
        (p * self.pan[c] * self.gain * self.velocity) * self.envelope(i)
    }

    #[inline]
    fn envelope(&self, i: usize) -> f64 {
        let mut env = 1.0;
        if self.attack != 0 {
            env *= shape(self.curve, (i as f64 / self.attack as f64).min(1.0));
        }
        // Every natural sample ending fades. A gate releases at the note-off frame.
        let natural = self.release.min(self.length);
        if natural != 0 {
            let remaining = (self.length as f64 - 1.0 - i as f64) / natural.max(1) as f64;
            env *= shape(self.curve, remaining.max(0.0).min(1.0));
        }
        env
    }
}

/// `stereo_pan`'s gains for a pan position.
pub fn pan_gains(channels: usize, pan: f64) -> [f64; 2] {
    if channels == 1 {
        let angle = (pan + 1.0) * PI / 4.0;
        [angle.cos(), angle.sin()]
    } else {
        [(1.0 - pan).min(1.0), (1.0 + pan).min(1.0)]
    }
}

/// `10 ** (db / 20)`.
pub fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// The sidechain of a device: the track whose audio keys it, by its place
/// among the program's tracks, and the delay that lines the key up with the
/// audio reaching the device.
#[derive(Debug)]
pub struct Key {
    pub source: usize,
    pub delay: usize,
}

#[derive(Debug)]
pub struct DeviceProgram {
    pub plan: Plan,
    /// The latency of the devices before this one in its chain.
    pub upstream: usize,
    pub key: Option<Key>,
    /// A bypassed effect kept in the chain, passing its input through.
    pub bypassed: bool,
}

/// A channel's inserts. Bypassed effects are not processed, but for a pitch
/// correction, which stays as its input late by its latency (see `chain`).
#[derive(Debug, Default)]
pub struct ChainProgram {
    pub devices: Vec<DeviceProgram>,
    /// For each effect the chain runs, in order, a rack's effects one by
    /// one where the rack is, its type and its place among `devices`, or
    /// None when it is bypassed, or inside a bypassed rack.
    pub effects: Vec<(&'static str, Option<usize>)>,
    pub latency: usize,
}

/// A track's send to a return. A track has one for every return, so that a
/// send added or removed during playback is a level that fades.
#[derive(Debug)]
pub struct SendProgram {
    pub pre_fader: bool,
    /// The level in dB; None when the track does not send to the return.
    pub level: Option<Param>,
    /// Frames the send's taps are delayed by, from where the channel's
    /// fader runs to the return's input: the channel's reach less the
    /// return's lead.
    pub delay: usize,
}

/// A MIDI track's Synth: the notes it plays, shared with every program
/// compiled while the track's clips stay as they are, its patch as the
/// synth plays it, and the patch's own effects, run on the sum of the
/// voices before the track's inserts.
#[derive(Debug)]
pub struct SynthProgram {
    pub notes: Arc<Vec<NoteOn>>,
    pub patch: Arc<Patch>,
    pub chain: ChainProgram,
}

#[derive(Debug)]
pub struct TrackProgram {
    pub id: String,
    /// Voices in trigger order, shared with every program compiled while the
    /// track's clips and pads stay as they are. A track with a
    /// Synth has none; its notes are the synth's.
    pub voices: Arc<Vec<Voice>>,
    pub synth: Option<SynthProgram>,
    /// A MIDI track's instrument of the person's own: its notes, its fields
    /// and what the host made of it. Its sound goes to the inserts as a
    /// Synth's does.
    pub instrument: Option<InstrumentPlan>,
    /// Equal for tracks whose voices are the same hits of the same audio
    /// within the same session length, so that what was worked out from
    /// them, such as waveform peaks, can be kept.
    pub voices_id: u64,
    pub chain: ChainProgram,
    /// Level in dB and pan, static or automated.
    pub gain: Param,
    pub pan: Param,
    /// Muted, or solo-muted.
    pub silent: bool,
    /// A send for each of the program's returns.
    pub sends: Vec<SendProgram>,
    /// Frames by which the track's voices trail the transport, so that its
    /// sidechain keys have come through their own chains.
    pub delay: usize,
    /// Frames the track's inserts' output is delayed to line up with the
    /// slowest track.
    pub align: usize,
    /// Whether the track is heard and has a stem. A preview's helper tracks,
    /// which only key or feed the target, are not.
    pub in_mix: bool,
    /// The parameters of the track's lanes.
    pub automation: Vec<String>,
    /// The group among the program's groups the track's output goes into,
    /// instead of the master sum.
    pub group: Option<usize>,
    /// Frames the track's fader runs ahead of the timeline: its group's
    /// lead, or more for a send to a return in a group that is later still.
    /// Its output is delayed by what it is over its group's lead.
    pub reach: usize,
}

/// A group: the sum of its tracks and of the groups in it through its
/// chain, gain and pan, to its own group or the master sum and to its
/// sends. Its members arrive at its input early by its chain's latency and
/// its own lead, so that its output lands where its group takes it, or on
/// the faders' timeline.
#[derive(Debug)]
pub struct GroupProgram {
    pub id: String,
    pub chain: ChainProgram,
    pub gain: Param,
    pub pan: Param,
    /// Muted, or solo-muted; everything under it is silent with it.
    pub silent: bool,
    /// A send for each of the program's returns.
    pub sends: Vec<SendProgram>,
    /// Frames the group's input leads the faders' timeline by: its chain's
    /// latency and its reach. Its members' faders run that much ahead.
    pub lead: usize,
    /// Frames its fader runs ahead of the timeline: its own group's lead,
    /// or more for a send to a return in a group that is later still. Its
    /// output is delayed by what it is over its group's lead, and its sends
    /// back to their returns' inputs.
    pub reach: usize,
    /// The group among the program's groups this one's output goes into,
    /// instead of the master sum; it comes later among them.
    pub group: Option<usize>,
    /// The tracks that name it, in render order.
    pub members: Vec<String>,
    /// The groups that name it, in their order.
    pub groups: Vec<String>,
    /// Whether the group is heard and has a stem; a return preview's groups,
    /// which only feed the return, are not.
    pub in_mix: bool,
    pub automation: Vec<String>,
}

/// A group, or a return in a group, by its place among the program's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Group(usize),
    Return(usize),
}

/// What a stem is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemKind {
    Track,
    Group,
    Return,
}

impl StemKind {
    /// The kind as the render report names it.
    pub fn name(self) -> &'static str {
        match self {
            StemKind::Track => "track",
            StemKind::Group => "group",
            StemKind::Return => "return",
        }
    }

    /// The list the channel is in, as paths name it.
    pub fn list(self) -> &'static str {
        match self {
            StemKind::Track => "tracks",
            StemKind::Group => "groups",
            StemKind::Return => "returns",
        }
    }
}

#[derive(Debug)]
pub struct ReturnProgram {
    pub id: String,
    pub chain: ChainProgram,
    pub gain: Param,
    pub pan: Param,
    /// Muted, or in a group that is muted or under one that is.
    pub mute: bool,
    /// Frames the return's output is delayed to line up with the slowest
    /// return to the master; 0 for a return in a group.
    pub align: usize,
    /// The group among the program's groups its output goes into, instead
    /// of the master sum.
    pub group: Option<usize>,
    /// Frames its input leads the timeline by: none for a return to the
    /// master, its chain's latency over its group's lead for one in a
    /// group, so that its output lands at the group's input.
    pub lead: usize,
    pub senders: Vec<String>,
    pub automation: Vec<String>,
}

#[derive(Debug)]
pub struct MasterProgram {
    /// The master level in dB: the session's, or a lane's.
    pub gain: Param,
    pub chain: ChainProgram,
    pub automation: Vec<String>,
}

#[derive(Debug)]
pub struct Program {
    pub rate: u32,
    /// Beats per minute at beat 0.
    pub tempo: f64,
    /// The song's tempo through time, to place the metronome's clicks and
    /// to carry a playhead across a change of tempo.
    pub map: Arc<TempoMap>,
    /// The note the time signature counts, in quarter-note beats: what the
    /// metronome clicks on, 1/2 in 6/8.
    pub click_beats: f64,
    /// Clicks to a bar: the time signature's beats, the first accented.
    pub beats_per_bar: u32,
    /// The session length in frames.
    pub total: usize,
    /// Tracks in render order: sidechain sources first.
    pub tracks: Vec<TrackProgram>,
    /// Groups with every group after the groups and returns in it, so that
    /// a group's sum is made before its own group's.
    pub groups: Vec<GroupProgram>,
    pub returns: Vec<ReturnProgram>,
    /// The order the groups and the returns in groups are run in: each
    /// return after the groups that send to it, each group after the groups
    /// and returns in it. The returns to the master come after all of them.
    pub stages: Vec<Stage>,
    pub master: MasterProgram,
    pub fade: usize,
    /// Frames by which the slowest track's inserts trail the transport: the
    /// timeline the faders, sends and return inputs share.
    pub track_offset: usize,
    /// The slowest return's latency.
    pub return_latency: usize,
    /// Frames by which the output trails the transport.
    pub latency: usize,
    /// Equal for programs whose channels, devices and delays line up one to
    /// one, so that one can take over from the other without a break.
    pub structure: u64,
}

impl Program {
    /// The end fade at a frame: `np.linspace(1, 0, fade)` over the last frames.
    #[inline]
    pub fn fader(&self, f: usize) -> f64 {
        let tail = self.total - self.fade;
        if f < tail {
            return 1.0;
        }
        let i = f - tail;
        if self.fade == 1 {
            1.0
        } else if i == self.fade - 1 {
            0.0
        } else {
            i as f64 * (-1.0 / (self.fade - 1) as f64) + 1.0
        }
    }

    /// The master gain and end fade at a frame.
    pub fn envelope(&self, f: usize) -> f64 {
        self.fader(f) * amplitude(self.master.gain.at(f as i64))
    }

    /// The place of a track's or a group's stem among the stems, as
    /// `Renderer::process` numbers them; None for one that is not heard, a
    /// muted track or one another's solo silences. Allocates nothing.
    pub fn stem_index(&self, kind: StemKind, id: &str) -> Option<usize> {
        let mut tracks = self.tracks.iter().filter(|t| t.in_mix);
        let mut groups = self.groups.iter().filter(|g| g.in_mix);
        match kind {
            StemKind::Track => tracks.position(|t| t.id == id),
            StemKind::Group => {
                let n = tracks.count();
                groups.position(|g| g.id == id).map(|i| n + i)
            }
            StemKind::Return => {
                let n = tracks.count() + groups.count();
                self.returns.iter().position(|r| r.id == id).map(|i| n + i)
            }
        }
    }

    /// Where each stem is: tracks in render order, then groups in theirs,
    /// then returns. The name, and what it is of.
    pub fn stems(&self) -> Vec<(&str, StemKind)> {
        let tracks = self.tracks.iter().filter(|t| t.in_mix).map(|t| (t.id.as_str(), StemKind::Track));
        let groups = self.groups.iter().filter(|g| g.in_mix).map(|g| (g.id.as_str(), StemKind::Group));
        tracks.chain(groups).chain(self.returns.iter().map(|r| (r.id.as_str(), StemKind::Return))).collect()
    }
}

/// A sample file's identity on disk: a replaced file is decoded again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PrepKey {
    path: PathBuf,
    stamp: Stamp,
    start: u64,
    end: Option<u64>,
    reverse: bool,
    mono: bool,
    speed: u64,
    /// How many times as fast it plays at its own pitch, as bits; 1 for none.
    stretch: u64,
    /// Semitones the stretcher moves it by at its own length, as bits; 0 for none.
    shift: u64,
    /// Whether that move keeps a voice's formants.
    formants: bool,
    stretcher: Stretcher,
    rate: i64,
}

/// A track's voices as last compiled, with what they were compiled from.
struct TrackEntry {
    generation: u64,
    key: String,
    voices: Arc<Vec<Voice>>,
    prepared: Vec<PrepKey>,
    originals: Vec<PathBuf>,
}

/// What is kept between compiles, so recompiling after an edit redoes only
/// what the edit changed: decoded and prepared pad audio, each track's voices
/// and reverb kernels. Entries a compile does not use are dropped.
#[derive(Default)]
pub struct Cache {
    generation: u64,
    original: HashMap<PathBuf, (u64, Stamp, Arc<sndfile::Audio>)>,
    prepared: HashMap<PrepKey, (u64, Arc<Prepared>)>,
    tracks: HashMap<String, TrackEntry>,
    /// Each Synth track's notes, with what they were made from, so that a
    /// patch edit leaves them as they are and a playing synth carries on.
    notes: HashMap<String, (u64, String, Arc<Vec<NoteOn>>)>,
    /// Wavetables read from samples, by the file and its stamp.
    tables: HashMap<(PathBuf, Stamp), (u64, Arc<Wavetable>)>,
    kernels: Kernels,
    /// What the host made of each device of the person's own: an offline
    /// device's output or a real-time device's code, by the chain's owner
    /// (`tracks.T`, `groups.G`, `returns.R` or `master`) and the device's
    /// index in the chain. A device with none passes its input through.
    /// The host keeps these as its devices' caches land; a compile only
    /// reads them.
    devices: crate::custom::Caches,
    /// The equalizers' taps for the app's spectrum, shared with whoever
    /// reads them.
    taps: Arc<Taps>,
}

impl Cache {
    /// A cache whose equalizer taps are `taps`, so that the app can find
    /// them while the song is played.
    pub fn with_taps(taps: Arc<Taps>) -> Cache {
        Cache {
            taps,
            ..Cache::default()
        }
    }

    fn begin(&mut self) {
        self.generation += 1;
        self.kernels.begin();
        self.taps.begin();
    }

    /// What the host made of the devices, by owner and index.
    pub fn devices(&self) -> &crate::custom::Caches {
        &self.devices
    }

    /// Replaces what the host made of the devices: what the next compile's
    /// devices play.
    pub fn set_devices(&mut self, devices: crate::custom::Caches) {
        self.devices = devices;
    }

    fn finish(&mut self) {
        let g = self.generation;
        self.original.retain(|_, e| e.0 == g);
        self.prepared.retain(|_, e| e.0 == g);
        self.tracks.retain(|_, e| e.generation == g);
        self.notes.retain(|_, e| e.0 == g);
        self.tables.retain(|_, e| e.0 == g);
        self.kernels.finish();
        self.taps.finish();
    }

    /// The wavetable of a sample's file, one cycle, from the cache when the
    /// file is as it was.
    fn wavetable(&mut self, p: &Project, directory: &Path, sample: &str) -> Result<Arc<Wavetable>, String> {
        let asset = p.samples.get(sample).ok_or_else(|| format!("unknown sample {sample}"))?;
        let path = directory.join(&asset.path);
        let stamp = stamp(&path)?;
        let g = self.generation;
        if let Some(entry) = self.tables.get_mut(&(path.clone(), stamp.clone())) {
            entry.0 = g;
            return Ok(entry.1.clone());
        }
        let audio = sndfile::read(&path)?;
        let key = format!("{}@{}:{:?}", sample, stamp.len, stamp.modified);
        let table = Arc::new(Wavetable::from_cycle(&key, &audio.data, audio.channels).map_err(|e| format!("{sample}: {e}"))?);
        self.tables.insert((path, stamp), (g, table.clone()));
        Ok(table)
    }

    /// A Synth track's notes, from the cache when its clips, the tempo and
    /// the rate are as they were.
    fn synth_notes(&mut self, p: &Project, t: &aaw_model::Track, midi: &aaw_model::Midi) -> Arc<Vec<NoteOn>> {
        let key = format!("{:?}|{:?}|{}|{}", midi.clips, midi.midi_effects, p.tempo_map().key(), p.session.sample_rate);
        let g = self.generation;
        if let Some(entry) = self.notes.get_mut(&t.id) {
            if entry.1 == key {
                entry.0 = g;
                return entry.2.clone();
            }
        }
        let notes = Arc::new(track_notes(p, midi));
        self.notes.insert(t.id.clone(), (g, key, notes.clone()));
        notes
    }
}

fn stamp(path: &Path) -> Result<Stamp, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Stamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// A pad's audio to prepare: the decoded file and what to do with it.
struct Job {
    key: PrepKey,
    audio: Arc<sndfile::Audio>,
    sample: String,
}

impl Job {
    /// Trims, reverses, downmixes, stretches and repitches, as `Sampler.prepare`
    /// did all but the stretching.
    fn make(&self) -> Result<Prepared, String> {
        let (x, k) = (&self.audio, &self.key);
        let frames = x.frames();
        let source_rate = x.rate as f64;
        let start = (f64::from_bits(k.start) * source_rate).round_ties_even() as usize;
        let end = match k.end {
            Some(e) => (f64::from_bits(e) * source_rate).round_ties_even() as usize,
            None => frames,
        };
        if start >= frames || end > frames {
            return Err(format!("{}: trim outside sample", self.sample));
        }
        let ch = x.channels;
        let (stretch, shift) = (f64::from_bits(k.stretch), f64::from_bits(k.shift));
        let moved = stretch != 1.0 || shift != 0.0;
        // A stretched region is stretched with some of the file either side of
        // it, which is then cut off, so what the stretcher does at its own start
        // and end is not in the region.
        let margin = if moved { (MARGIN_SECONDS * source_rate) as usize } else { 0 };
        let (from, to) = (start.saturating_sub(margin), (end.max(start) + margin).min(frames));
        let rows: Vec<&[f64]> = (from..to).map(|i| &x.data[i * ch..(i + 1) * ch]).collect();
        let (channels, mut data): (usize, Vec<f64>) = if k.mono {
            let mean = |r: &[f64]| r.iter().fold(0.0, |s, v| s + v) / ch as f64;
            (1, rows.iter().map(|r| mean(r)).collect())
        } else {
            (ch, rows.concat())
        };
        if moved {
            let whole = stretch::stretch(&data, channels, x.rate, stretch, shift, k.formants, k.stretcher)
                .map_err(|e| format!("{}: {e}", self.sample))?;
            let first = ((start - from) as f64 / stretch).round() as usize;
            let count = ((end.max(start) - start) as f64 / stretch).round() as usize;
            let last = (first + count).min(whole.len() / channels);
            data = whole[first.min(last) * channels..last * channels].to_vec();
        }
        if k.reverse {
            data = data.chunks(channels).rev().flatten().copied().collect();
        }
        if let Some((up, down)) = repitch_ratio(k.rate as u32, x.rate, f64::from_bits(k.speed)) {
            if !data.is_empty() {
                data = resample_poly(&data, channels, up, down);
            }
        }
        Ok(Prepared { channels, data })
    }
}

/// Prepares, side by side, the pad audio that tracks about to be compiled
/// need and the cache lacks. Repitching is most of a first compile. What
/// cannot be prepared is left for the compile to report.
fn prepare_ahead(p: &Project, directory: &Path, cache: &mut Cache, tracks: &[usize]) {
    let mut jobs: Vec<Job> = Vec::new();
    let mut seen: std::collections::HashSet<PrepKey> = std::collections::HashSet::new();
    let mut sampler = Sampler::new(p, directory, cache);
    'tracks: for &ti in tracks {
        let t = &p.tracks[ti];
        if t.frozen.is_some() {
            continue;
        }
        for tr in track_triggers(p, ti) {
            let tempo = sampler.tempo_of_frame(tr.start);
            let Ok(job) = sampler.job(&t.sound_pads()[&tr.pad], tr.note, tempo) else { break 'tracks };
            if !sampler.cache.prepared.contains_key(&job.key) && seen.insert(job.key.clone()) {
                jobs.push(job);
            }
        }
        let Ok(audio) = sampler.played(t) else { break 'tracks };
        for clip in &audio {
            let leaves = sampler.clip_leaves(&audio, clip);
            let job = match sampler.clip_job(clip, leaves) {
                Ok(Some(job)) => job,
                Ok(None) => continue,
                Err(_) => break 'tracks,
            };
            if !sampler.cache.prepared.contains_key(&job.key) && seen.insert(job.key.clone()) {
                jobs.push(job);
            }
        }
    }
    if jobs.len() < 2 {
        return;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).min(jobs.len());
    let made: Vec<(usize, Prepared)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut made = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(job) = jobs.get(i) else { break };
                        if let Ok(prepared) = job.make() {
                            made.push((i, prepared));
                        }
                    }
                    made
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("a sample preparation panicked")).collect()
    });
    let g = cache.generation;
    for (i, prepared) in made {
        cache.prepared.insert(jobs[i].key.clone(), (g, Arc::new(prepared)));
    }
}

/// How long the parts of a stretched clip that crosses a tempo step take to
/// cross over, before the step's beat.
const STEP_JOIN_MS: f64 = aaw_model::warp::JOIN_MS;

/// Loads and prepares pad audio through a cache.
pub struct Sampler<'a> {
    project: &'a Project,
    map: TempoMap,
    directory: PathBuf,
    cache: &'a mut Cache,
    /// What the voices made so far were prepared from.
    prepared: Vec<PrepKey>,
    originals: Vec<PathBuf>,
}

impl<'a> Sampler<'a> {
    pub fn new(project: &'a Project, directory: &Path, cache: &'a mut Cache) -> Self {
        Sampler {
            map: project.tempo_map(),
            project,
            directory: directory.to_path_buf(),
            cache,
            prepared: Vec::new(),
            originals: Vec::new(),
        }
    }

    fn original(&mut self, name: &str) -> Result<(PathBuf, Stamp, Arc<sndfile::Audio>), String> {
        let path = self.directory.join(&self.project.samples[name].path);
        let g = self.cache.generation;
        if let Some((used, stamp, audio)) = self.cache.original.get_mut(&path) {
            if *used == g {
                return Ok((path, stamp.clone(), audio.clone()));
            }
        }
        let stamp = stamp(&path)?;
        if let Some((used, known, audio)) = self.cache.original.get_mut(&path) {
            if *known == stamp {
                *used = g;
                return Ok((path, stamp, audio.clone()));
            }
        }
        let audio = sndfile::read(&path)?;
        if !(audio.channels == 1 || audio.channels == 2)
            || audio.frames() == 0
            || !audio.data.iter().all(|x| x.is_finite())
        {
            return Err(format!("{name}: expected finite mono/stereo audio"));
        }
        let audio = Arc::new(audio);
        self.cache.original.insert(path.clone(), (g, stamp.clone(), audio.clone()));
        Ok((path, stamp, audio))
    }

    /// The tempo playing at a frame of the song.
    fn tempo_of_frame(&self, frame: i64) -> f64 {
        match self.map.constant_tempo() {
            Some(t) => t,
            None => self.map.tempo_at_seconds(frame as f64 / self.project.session.sample_rate as f64),
        }
    }

    /// A track's audio clips as they play: each looped clip as its
    /// repetitions, so the engine plays what it would play from copies, and
    /// none deactivated, so a clip before one leaves as if nothing followed
    /// it. A warped clip plays as a part a stretch between its markers, each
    /// with the tempo of its own that stretch has. A clip with a tempo of its own that crosses a step of the song's
    /// tempo plays as a part a step, each stretched to its step's tempo.
    fn played(&mut self, t: &aaw_model::Track) -> Result<Vec<AudioClip>, String> {
        let repeated: Vec<AudioClip> =
            t.audio.iter().filter(|c| c.active).flat_map(|c| c.repetitions(&self.map)).flat_map(|c| c.warp_parts(STEP_JOIN_MS)).collect();
        if self.map.constant_tempo().is_some() {
            return Ok(repeated);
        }
        let mut out = Vec::with_capacity(repeated.len());
        for clip in repeated {
            let Some(bpm) = clip.source_bpm else {
                out.push(clip);
                continue;
            };
            let (_, _, audio) = self.original(&clip.sample)?;
            let length = audio.frames() as f64 / audio.rate as f64;
            let end = clip.source_end_seconds.unwrap_or(length).min(length);
            let at = clip.at_exact();
            let per_beat = 60.0 / bpm * clip.repitch();
            let last = num_traits::ToPrimitive::to_f64(&at).unwrap_or(0.0) + (end - clip.source_start_seconds) / per_beat;
            let cuts: Vec<num_rational::BigRational> =
                self.map.changes_between(num_traits::ToPrimitive::to_f64(&at).unwrap_or(0.0), last).map(|s| s.beat.clone()).collect();
            if cuts.is_empty() {
                out.push(clip);
                continue;
            }
            let file_at = |b: &num_rational::BigRational| clip.source_start_seconds + num_traits::ToPrimitive::to_f64(&(b - &at)).unwrap_or(0.0) * per_beat;
            let mut from = at.clone();
            for (k, cut) in cuts.iter().chain(std::iter::once(&at)).enumerate() {
                let first = k == 0;
                let tail = k == cuts.len();
                out.push(AudioClip {
                    at: if first { clip.at.clone() } else { Beat::from_exact(&from) },
                    source_start_seconds: if first { clip.source_start_seconds } else { file_at(&from) },
                    source_end_seconds: if tail { clip.source_end_seconds } else { Some(file_at(cut)) },
                    lead_ms: if first { clip.lead_ms } else { STEP_JOIN_MS },
                    fade_in_ms: if first { clip.fade_in_ms } else { STEP_JOIN_MS },
                    fade_out_ms: if tail { clip.fade_out_ms } else { STEP_JOIN_MS },
                    ..clip.clone()
                });
                if !tail {
                    from = cut.clone();
                }
            }
        }
        Ok(out)
    }

    /// What a pad's audio for a hit is prepared from: played at `note` when
    /// a pitched map entry plays it, at `tempo`, the song's where it plays.
    fn job(&mut self, pad: &Pad, note: Option<i64>, tempo: f64) -> Result<Job, String> {
        let asset = &self.project.samples[&pad.sample];
        let mut semitones = pad.transpose;
        if let Some(note) = note {
            // Only a pitched map entry plays a sample with no root note.
            let root = match asset.root_note.as_deref().filter(|r| !r.is_empty()) {
                Some(root) => midi(root)?,
                None => MIDDLE_C,
            };
            semitones += (note - root) as f64;
        }
        let follow = (pad.source_bpm, pad.stretch);
        self.part(&pad.sample, pad.start_seconds, pad.end_seconds, pad.reverse, pad.mono, semitones, follow, 0.0, tempo)
    }

    /// Seconds of an audio clip's file to a second of the timeline.
    /// The tempo is the song's where the clip starts: a clip with a tempo of
    /// its own plays as a part a step, each in one tempo.
    fn clip_speed(&self, clip: &AudioClip) -> f64 {
        let tempo = self.clip_tempo(clip);
        clip.seconds_per_beat(tempo) * tempo / 60.0
    }

    /// The song's tempo where an audio clip starts.
    fn clip_tempo(&self, clip: &AudioClip) -> f64 {
        match self.map.constant_tempo() {
            Some(t) => t,
            None => self.map.tempo_at_exact(&clip.at_exact()),
        }
    }

    /// The second of the timeline an audio clip's beat is on, before any
    /// rounding to frames.
    fn clip_beat(&self, clip: &AudioClip) -> f64 {
        let beats = num_traits::ToPrimitive::to_f64(&clip.at_exact()).unwrap_or(0.0);
        self.map.seconds(beats)
    }

    /// How many seconds before its beat an audio clip starts: its lead, and no
    /// earlier than its file's start or the song's.
    fn clip_lead(&self, clip: &AudioClip) -> f64 {
        let in_file = clip.source_start_seconds / self.clip_speed(clip);
        (clip.lead_ms / 1000.0).min(in_file).min(self.clip_beat(clip))
    }

    /// How many seconds before its end an audio clip starts to leave: the lead
    /// of the clip of `track` that starts where it ends, so the two meet at one
    /// place before the beat, and none when no clip does.
    fn clip_leaves(&self, track: &[AudioClip], clip: &AudioClip) -> f64 {
        let Some(end) = clip.source_end_seconds else { return 0.0 };
        let ends = self.clip_beat(clip) + (end - clip.source_start_seconds) / self.clip_speed(clip);
        track
            .iter()
            .find(|next| !std::ptr::eq(*next, clip) && (self.clip_beat(next) - ends).abs() < 0.0005)
            .map_or(0.0, |next| self.clip_lead(next))
    }

    /// What an audio clip's audio is prepared from: its file from its lead
    /// before its start to where it leaves, `leaves` seconds before its end,
    /// and on through its fade out, as far as the file goes. None when that
    /// is not a frame of the file: a clip starting past its file's end, or
    /// one that leaves before it starts, which plays nothing (`daw check`
    /// warns of it) rather than stopping the song.
    fn clip_job(&mut self, clip: &AudioClip, leaves: f64) -> Result<Option<Job>, String> {
        let (_, _, audio) = self.original(&clip.sample)?;
        let length = audio.frames() as f64 / audio.rate as f64;
        let speed = self.clip_speed(clip);
        let start = clip.source_start_seconds - self.clip_lead(clip) * speed;
        let end = match clip.source_end_seconds {
            Some(end) => (end + (clip.fade_out_ms / 1000.0 - leaves) * speed).min(length),
            None => length,
        };
        let rate = audio.rate as f64;
        if (start * rate).round_ties_even() >= (end * rate).round_ties_even() {
            return Ok(None);
        }
        let follow = (clip.source_bpm, clip.stretch);
        // A transpose repitches as a pad's does, or is the stretcher's to
        // make at the clip's length.
        let (repitch, shift) = if clip.stretch.keeps_pitch() { (0.0, clip.transpose) } else { (clip.transpose, 0.0) };
        let tempo = self.clip_tempo(clip);
        self.part(&clip.sample, start, Some(end), false, false, repitch, follow, shift, tempo).map(Some)
    }

    /// The job for part of a sample: from `start` to `end` seconds of its
    /// file, moved by `semitones`, following the tempo as `follow` says, and
    /// moved by `shift` semitones more at its own length.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        sample: &str,
        start: f64,
        end: Option<f64>,
        reverse: bool,
        mono: bool,
        semitones: f64,
        follow: (Option<f64>, Stretch),
        shift: f64,
        tempo: f64,
    ) -> Result<Job, String> {
        let (path, stamp, audio) = self.original(sample)?;
        if !self.originals.contains(&path) {
            self.originals.push(path.clone());
        }
        let mut speed = 2f64.powf(semitones / 12.0);
        let mut stretch = 1.0;
        if let Some(bpm) = follow.0 {
            let ratio = tempo / bpm;
            match follow.1 {
                Stretch::Repitch => speed *= ratio,
                Stretch::PreservePitch | Stretch::PreserveFormants => stretch = ratio,
            }
        }
        // Audio that is not stretched is the same whichever stretcher the song names.
        let moved = stretch != 1.0 || shift != 0.0;
        let stretcher = if moved { self.project.session.stretcher } else { Stretcher::Signalsmith };
        // Formants are kept only where the pitch moves.
        let formants = shift != 0.0 && follow.1 == Stretch::PreserveFormants;
        Ok(Job {
            key: PrepKey {
                path,
                stamp,
                start: start.to_bits(),
                end: end.map(f64::to_bits),
                reverse,
                mono,
                speed: speed.to_bits(),
                stretch: stretch.to_bits(),
                shift: shift.to_bits(),
                formants,
                stretcher,
                rate: self.project.session.sample_rate,
            },
            audio,
            sample: sample.to_string(),
        })
    }

    pub fn prepare(&mut self, pad: &Pad, note: Option<i64>, tempo: f64) -> Result<Arc<Prepared>, String> {
        let job = self.job(pad, note, tempo)?;
        self.prepared_for(job)
    }

    fn prepared_for(&mut self, job: Job) -> Result<Arc<Prepared>, String> {
        let g = self.cache.generation;
        if let Some((used, p)) = self.cache.prepared.get_mut(&job.key) {
            *used = g;
            if !self.prepared.contains(&job.key) {
                self.prepared.push(job.key);
            }
            return Ok(p.clone());
        }
        let prepared = Arc::new(job.make()?);
        self.prepared.push(job.key.clone());
        self.cache.prepared.insert(job.key, (g, prepared.clone()));
        Ok(prepared)
    }

    /// The one voice of a frozen track: its file as it is, stereo at the
    /// song's rate, from frame 0 at full level, read here and kept with the
    /// track's voices while the file is as it was.
    fn frozen_voice(&mut self, path: &str, track: &str) -> Result<Voice, String> {
        let full = self.directory.join(path);
        let audio = sndfile::read(&full).map_err(|e| format!("{track}: frozen file {path}: {e}"))?;
        if !(audio.channels == 1 || audio.channels == 2) || audio.frames() == 0 || !audio.data.iter().all(|x| x.is_finite()) {
            return Err(format!("{track}: frozen file {path}: expected finite mono/stereo audio"));
        }
        let rate = self.project.session.sample_rate;
        if audio.rate as i64 != rate {
            return Err(format!(
                "{track}: the frozen file is at {} Hz and the song at {rate}; unfreeze the track and freeze it again",
                audio.rate
            ));
        }
        let audio = Arc::new(Prepared {
            channels: audio.channels,
            data: audio.data,
        });
        Ok(Voice {
            start: 0,
            pan: [1.0, 1.0],
            gain: 1.0,
            velocity: 1.0,
            attack: 0,
            release: 0,
            length: audio.frames(),
            audio,
            curve: FadeCurve::Linear,
        })
    }

    /// `Sampler.voice`: the voice a trigger plays.
    pub fn voice(&mut self, pad: &Pad, tr: &Trigger) -> Result<Voice, String> {
        let tempo = self.tempo_of_frame(tr.start);
        let audio = self.prepare(pad, tr.note, tempo)?;
        let rate = self.project.session.sample_rate as f64;
        let attack = (pad.attack_ms * rate / 1000.0).round_ties_even() as usize;
        let release = (pad.release_ms * rate / 1000.0).round_ties_even() as usize;
        let gate = tr.cutoff.map(|c| (c - tr.start).max(0) as usize);
        let frames = audio.frames();
        let length = match gate {
            Some(g) => frames.min(g + release),
            None => frames,
        };
        let velocity = (tr.velocity as f64 / 127.0).min(1.0);
        Ok(Voice {
            start: tr.start,
            pan: pan_gains(audio.channels, pad.pan),
            gain: amplitude(pad.gain_db),
            velocity,
            attack,
            release,
            length,
            audio,
            curve: FadeCurve::Linear,
        })
    }

    /// The voice an audio clip plays: its part of the file, starting its lead
    /// before its beat, fading in over the start and out over the end. `track`
    /// is the audio clips of its track. None when it has nothing to play.
    pub fn clip_voice(&mut self, track: &[AudioClip], clip: &AudioClip) -> Result<Option<Voice>, String> {
        let leaves = self.clip_leaves(track, clip);
        let Some(job) = self.clip_job(clip, leaves)? else { return Ok(None) };
        // Where the first frame of the file it plays belongs on the timeline,
        // rounded once from the exact place of its beat. A clip split in two
        // then plays the same frames at the same places as the whole one.
        let (_, _, file) = self.original(&clip.sample)?;
        let (speed, file_rate) = (self.clip_speed(clip), file.rate as f64);
        let first = ((clip.source_start_seconds - self.clip_lead(clip) * speed) * file_rate).round_ties_even();
        let before = (clip.source_start_seconds * file_rate - first) / file_rate / speed;
        let audio = self.prepared_for(job)?;
        let rate = self.project.session.sample_rate as f64;
        Ok(Some(Voice {
            start: ((self.clip_beat(clip) - before) * rate).round_ties_even() as i64,
            // A clip plays its file as it is: a mono file at full level on both sides.
            pan: [1.0, 1.0],
            gain: amplitude(clip.gain_db),
            velocity: 1.0,
            attack: (clip.fade_in_ms * rate / 1000.0).round_ties_even() as usize,
            release: (clip.fade_out_ms * rate / 1000.0).round_ties_even() as usize,
            length: audio.frames(),
            audio,
            curve: clip.fade_curve,
        }))
    }
}

/// Everything a track's voices are made from, as text: its audio clips or
/// its instrument and note clips, its samples and their files, the tempo, the rate and the stretcher. A Synth
/// track's voices are none, whatever its patch.
fn voices_key(p: &Project, ti: usize, directory: &Path) -> String {
    use std::fmt::Write;
    let t = &p.tracks[ti];
    let session = &p.session;
    // A frozen track's voices are its file, whatever else it holds.
    if let Some(z) = &t.frozen {
        return format!("frozen|{}|{:?}|{}", z.path, stamp(&directory.join(&z.path)).ok(), session.sample_rate);
    }
    if t.midi.as_ref().is_some_and(|m| m.synth().is_some()) {
        return "synth".to_string();
    }
    if t.midi.as_ref().is_some_and(|m| m.device().is_some()) {
        return "device".to_string();
    }
    let mut key = format!(
        "{:?}|{:?}|{}|{}|{:?}",
        t.audio,
        t.midi,
        p.tempo_map().key(),
        session.sample_rate,
        session.stretcher
    );
    let mut seen: Vec<&str> = Vec::new();
    for sample in t.sound_pads().values().map(|pad| &pad.sample).chain(t.audio.iter().map(|clip| &clip.sample)) {
        if !seen.contains(&sample.as_str()) {
            seen.push(sample);
            let asset = p.samples.get(sample);
            let file = asset.map(|a| stamp(&directory.join(&a.path)).ok());
            let _ = write!(key, "|{}={:?}@{:?}", sample, asset, file);
        }
    }
    key
}

/// A track's voices, from the cache when nothing they are made from changed.
/// `key` is the track's `voices_key`.
fn voices(p: &Project, ti: usize, key: String, directory: &Path, cache: &mut Cache) -> Result<Arc<Vec<Voice>>, String> {
    let t = &p.tracks[ti];
    let g = cache.generation;
    if let Some(entry) = cache.tracks.get_mut(&t.id) {
        if entry.key == key {
            entry.generation = g;
            // What the voices play stays prepared for the next edit of the track.
            for k in &entry.prepared {
                if let Some(e) = cache.prepared.get_mut(k) {
                    e.0 = g;
                }
            }
            for path in &entry.originals {
                if let Some(e) = cache.original.get_mut(path) {
                    e.0 = g;
                }
            }
            return Ok(entry.voices.clone());
        }
    }
    let mut sampler = Sampler::new(p, directory, cache);
    let mut voices = Vec::new();
    // A frozen track's one voice is its file; its own content waits.
    if let Some(z) = &t.frozen {
        voices.push(sampler.frozen_voice(&z.path, &t.id)?);
    } else {
        for tr in track_triggers(p, ti) {
            voices.push(sampler.voice(&t.sound_pads()[&tr.pad], &tr)?);
        }
    }
    if !t.audio.is_empty() && t.frozen.is_none() {
        let audio = sampler.played(t).map_err(|e| format!("{}: {e}", t.id))?;
        for clip in &audio {
            voices.extend(sampler.clip_voice(&audio, clip).map_err(|e| format!("{}: {e}", t.id))?);
        }
        // The renderer takes voices in the order they start.
        voices.sort_by_key(|v| v.start);
    }
    let voices = Arc::new(voices);
    let (prepared, originals) = (sampler.prepared, sampler.originals);
    cache.tracks.insert(
        t.id.clone(),
        TrackEntry {
            generation: g,
            key,
            voices: voices.clone(),
            prepared,
            originals,
        },
    );
    Ok(voices)
}

/// The voice a note played now through the Sampler on track `track` has, for
/// `note.preview`: as the same note in a clip plays it, `beats` long at the
/// session's tempo and starting at frame 0. None when no map entry plays the
/// pitch. What it plays is prepared here, off the audio thread.
pub fn preview_voice(
    p: &Project,
    directory: &Path,
    cache: &mut Cache,
    track: &str,
    pitch: i64,
    velocity: i64,
    beats: f64,
) -> Result<Option<Voice>, String> {
    let (ti, t) = p.tracks.iter().enumerate().find(|(_, t)| t.id == track).ok_or_else(|| format!("Unknown track: {track}"))?;
    let sampler = t.midi.as_ref().and_then(|m| m.sampler()).ok_or_else(|| format!("{track} has no sampler"))?;
    let beats = num_rational::BigRational::from_float(beats).ok_or("a note's length is a number")?;
    let note = NoteOn {
        pitch,
        velocity,
        start: 0,
        end: p.tempo_map().frame(&beats, p.session.sample_rate),
        at: num_rational::BigRational::from_integer(0.into()),
        beats,
    };
    let Some(trigger) = aaw_model::schedule::sampler_hits(sampler, &[note], ti, track).pop() else { return Ok(None) };
    let mut s = Sampler::new(p, directory, cache);
    s.voice(&sampler.pads[&trigger.pad], &trigger).map(Some)
}

/// An owner's lanes as envelopes, by what they drive.
#[derive(Default)]
struct Lanes {
    channel: HashMap<String, Arc<Envelope>>,
    sends: HashMap<String, Arc<Envelope>>,
    /// By effect index, then parameter name.
    effects: HashMap<usize, BTreeMap<String, Arc<Envelope>>>,
    /// A Synth's fields, by their path in the patch.
    instrument: BTreeMap<String, Arc<Envelope>>,
    params: Vec<String>,
}

impl Lanes {
    fn new(owner: Owner, lanes: &[Lane], p: &Project) -> Lanes {
        let mut out = Lanes::default();
        let map = p.tempo_map();
        for lane in lanes {
            out.params.push(lane.param.clone());
            let Ok(t) = target(owner, &lane.param) else { continue };
            let env = Arc::new(Envelope::new(lane, t.domain, &map, p.session.sample_rate));
            match &t.kind {
                // The tempo moves no parameter: the map places everything.
                TargetKind::Tempo => {}
                TargetKind::Channel => {
                    out.channel.insert(t.field.clone(), env);
                }
                TargetKind::Send(to) => {
                    out.sends.insert(to.clone(), env);
                }
                TargetKind::Effect { index, .. } => {
                    out.effects.entry(*index).or_default().insert(t.name(), env);
                }
                TargetKind::Instrument => {
                    out.instrument.insert(t.field.clone(), env);
                }
            }
        }
        out
    }

    fn channel(&self, field: &str, value: f64) -> Param {
        Param::new(value, self.channel.get(field))
    }
}

/// A chain without its sidechain routing, which needs every chain's latency.
/// `lanes(i)` gives the lanes on the chain's effect `i` by field; `upstream`
/// is the latency of what comes before the chain, counted into its own.
/// `taps` names the row for the equalizers' taps, the analyzers' rings and
/// the dynamics' gauges,
/// and `owner` the chain as the host addresses it (`tracks.T`), which keys
/// the offline devices' caches; a patch's chain has neither.
fn chain(
    effects: &[Effect],
    mut lanes: impl FnMut(usize) -> BTreeMap<String, Arc<Envelope>>,
    p: &Project,
    cache: &mut Cache,
    taps: Option<&str>,
    owner: Option<&str>,
    upstream: usize,
) -> ChainProgram {
    let mut out = ChainProgram {
        latency: upstream,
        ..ChainProgram::default()
    };
    // A rack's effects run where the rack is, each with the lanes on it
    // under the rack's, `effects.J.FIELD` of the rack's lanes; every effect
    // the chain runs is numbered on, a rack's one by one, for the taps and
    // the report.
    let mut outer: Option<(usize, BTreeMap<String, Arc<Envelope>>)> = None;
    for (flat, (place, effect, silent)) in Effect::flat(effects).into_iter().enumerate() {
        // A bypassed pitch correction stays, its input late by its latency:
        // it goes on hearing the voice, so that turned back on while playing
        // it carries on rather than starting with 130 ms to fill, and the
        // song's alignment does not move when it is turned off.
        let passes = silent && matches!(effect, Effect::PitchCorrection(_));
        if silent && !passes {
            out.effects.push((effect.kind(), None));
            continue;
        }
        let held;
        let effect = if passes {
            held = effect.with_bypass(true);
            &held
        } else {
            effect
        };
        let own = match place.inner {
            None => lanes(place.index),
            Some(j) => {
                if outer.as_ref().is_none_or(|(i, _)| *i != place.index) {
                    outer = Some((place.index, lanes(place.index)));
                }
                patch_effect_lanes(&outer.as_ref().expect("the rack's lanes").1, j)
            }
        };
        let mut plan = Plan::new(effect, own, p.session.sample_rate, &p.tempo_map(), &mut cache.kernels);
        if let (Some(owner), Effect::Device(_)) = (owner, effect) {
            plan.with_made(cache.devices.get(&(owner.to_string(), place.index)).cloned());
        }
        match (taps, effect) {
            (Some(owner), Effect::Eq(_)) => plan.tap = Some(cache.taps.get(owner, flat)),
            (Some(owner), Effect::Analyzer(_)) => plan.ring = Some(cache.taps.ring(owner, flat)),
            (Some(owner), Effect::Compressor(_) | Effect::Limiter(_) | Effect::Clipper(_) | Effect::DeEsser(_) | Effect::Gate(_)) => plan.gauge = Some(cache.taps.gauge(owner, flat)),
            _ => {}
        }
        out.effects.push((effect.kind(), Some(out.devices.len())));
        let upstream = out.latency;
        out.latency += plan.latency;
        out.devices.push(DeviceProgram {
            plan,
            upstream,
            key: None,
            bypassed: passes,
        });
    }
    out
}

/// The lanes on a patch's effect `i`, by field, out of the track's lanes
/// on `instrument.effects.i.FIELD`; and the lanes on an effect `i` of a
/// rack, out of the lanes on the rack as `effects.i.FIELD`.
fn patch_effect_lanes(instrument: &BTreeMap<String, Arc<Envelope>>, i: usize) -> BTreeMap<String, Arc<Envelope>> {
    let prefix = format!("effects.{i}.");
    instrument
        .iter()
        .filter_map(|(path, env)| path.strip_prefix(&prefix).map(|field| (field.to_string(), env.clone())))
        .collect()
}

/// Routes a chain's sidechains: `offset(source)` is how far the source's
/// output trails the audio entering this chain.
fn route(chain: &mut ChainProgram, tracks: &[TrackProgram], lead: impl Fn(&TrackProgram) -> usize) {
    for d in &mut chain.devices {
        let Some(name) = d.plan.effect.sidechain() else { continue };
        if let Some(source) = tracks.iter().position(|t| t.id == name) {
            d.key = Some(Key {
                source,
                delay: lead(&tracks[source]) + d.upstream,
            });
        }
    }
}

/// The groups in the order they are run, with the returns in them among
/// them (`aaw_model::stage_order`), and the stages by their places among the
/// program's groups and returns.
fn stage_order<'a>(groups: Vec<&'a aaw_model::Group>, returns: &[&aaw_model::Return]) -> (Vec<&'a aaw_model::Group>, Vec<Stage>) {
    let mut out: Vec<&aaw_model::Group> = Vec::new();
    let stages = aaw_model::stage_order(&groups, returns)
        .into_iter()
        .map(|n| match n {
            aaw_model::Stage::Group(i) => {
                out.push(groups[i]);
                Stage::Group(out.len() - 1)
            }
            aaw_model::Stage::Return(i) => Stage::Return(i),
        })
        .collect();
    (out, stages)
}

/// What to compile: the song, or one track or return as its stem, with only
/// the tracks that key or feed it.
#[derive(Clone, Copy, Debug)]
pub enum Scope<'a> {
    Song,
    Channel(&'a str),
}

/// Compiles a project whose samples live under `directory`.
/// Whether a track is silent as the song plays: it or a group over it is
/// muted, or something is soloed and neither it nor a group over it is.
pub fn track_silent(p: &Project, t: &aaw_model::Track) -> bool {
    let any_solo = p.tracks.iter().any(|t| t.solo) || p.groups.iter().any(|g| g.solo);
    let over = p.track_ancestors(t);
    t.mute || over.iter().any(|g| g.mute) || (any_solo && !t.solo && !over.iter().any(|g| g.solo))
}

pub fn compile(p: &Project, directory: &Path) -> Result<Program, String> {
    compile_cached(p, directory, &mut Cache::default())
}

/// `compile`, reusing and then pruning what earlier compiles made.
pub fn compile_cached(p: &Project, directory: &Path, cache: &mut Cache) -> Result<Program, String> {
    compile_scoped(p, directory, cache, Scope::Song)
}

/// The channels a scope compiles: the tracks needed, those heard, the
/// groups each after the groups in it, and the returns.
pub type Channels<'a> = (Vec<String>, Vec<&'a str>, Vec<&'a aaw_model::Group>, Vec<&'a aaw_model::Return>);

/// What `compile_scoped` compiles of the song for `scope`.
pub fn channels<'a>(p: &'a Project, scope: Scope<'a>) -> Result<Channels<'a>, String> {
    // A preview needs the target's sidechain sources; a group's also needs
    // everything under it and their keys, and a return's its senders, what
    // is under the groups that send to it, and their keys. Only the target
    // is heard. The groups are kept with every group after the groups in
    // it, so that a group's sum is made before its own group's.
    let is_return = |id: &str| p.returns.iter().any(|r| r.id == id);
    let with_sources = |mut needed: Vec<String>| {
        for id in needed.clone() {
            needed.extend(p.sidechain_sources(&id));
        }
        needed
    };
    // A group's keys: its chain's and those of every group under it.
    let group_sources = |id: &str| -> Vec<String> {
        let mut out = p.sidechain_sources(id);
        for g in p.descendant_groups(id) {
            out.extend(p.sidechain_sources(&g.id));
        }
        out
    };
    let ordered = |wanted: &dyn Fn(&aaw_model::Group) -> bool| -> Vec<&aaw_model::Group> { p.group_order().into_iter().filter(|g| wanted(g)).collect() };
    Ok(match scope {
        Scope::Song => (
            p.tracks.iter().map(|t| t.id.clone()).collect(),
            p.tracks.iter().map(|t| t.id.as_str()).collect(),
            p.group_order(),
            p.returns.iter().collect(),
        ),
        Scope::Channel(id) if is_return(id) => {
            let sending: Vec<&aaw_model::Group> = p.groups.iter().filter(|g| g.sends.iter().any(|s| s.to == id)).collect();
            let mut under: Vec<&str> = Vec::new();
            let mut needed: Vec<String> = p.senders(id).into_iter().map(str::to_string).collect();
            for g in &sending {
                under.push(&g.id);
                under.extend(p.descendant_groups(&g.id).iter().map(|d| d.id.as_str()));
                needed.extend(p.tracks_under(&g.id).iter().map(|t| t.id.clone()));
                needed.extend(group_sources(&g.id));
            }
            let mut needed = with_sources(needed);
            needed.extend(p.sidechain_sources(id));
            (needed, Vec::new(), ordered(&|g| under.contains(&g.id.as_str())), p.returns.iter().filter(|r| r.id == id).collect())
        }
        Scope::Channel(id) if p.group(id).is_some() => {
            let mut needed: Vec<String> = p.tracks_under(id).iter().map(|t| t.id.clone()).collect();
            let mut under: Vec<&str> = std::iter::once(id).chain(p.descendant_groups(id).iter().map(|d| d.id.as_str())).collect();
            needed.extend(group_sources(id));
            // The returns under it, with what sends to them from outside it.
            let inside = p.returns_under(id);
            for r in &inside {
                needed.extend(p.senders(&r.id).into_iter().map(str::to_string));
                needed.extend(p.sidechain_sources(&r.id));
                for g in p.groups.iter().filter(|g| g.sends.iter().any(|s| s.to == r.id)) {
                    for d in std::iter::once(g).chain(p.descendant_groups(&g.id)) {
                        if !under.contains(&d.id.as_str()) {
                            under.push(&d.id);
                        }
                    }
                    needed.extend(p.tracks_under(&g.id).iter().map(|t| t.id.clone()));
                    needed.extend(group_sources(&g.id));
                }
            }
            let mut needed = with_sources(needed);
            needed.sort();
            needed.dedup();
            (needed, Vec::new(), ordered(&|g| under.contains(&g.id.as_str())), inside)
        }
        Scope::Channel(id) if p.track(id).is_some() => {
            let mut needed = p.sidechain_sources(id);
            needed.push(id.to_string());
            (needed, vec![id], Vec::new(), Vec::new())
        }
        Scope::Channel(id) => return Err(format!("Unknown track, group or return: {id}")),
    })
}

pub fn compile_scoped(p: &Project, directory: &Path, cache: &mut Cache, scope: Scope) -> Result<Program, String> {
    // What the MIDI effects of the person's own made of the notes is
    // played by the schedule, from the song they are set on.
    let attached = crate::custom::attach(p, &cache.devices);
    let p = attached.as_ref().unwrap_or(p);
    let rate = p.session.sample_rate;
    let map = Arc::new(p.tempo_map());
    let total = map.frame(&p.session.length_exact(), rate).max(0) as usize;
    let (needed, heard, groups, returns) = channels(p, scope)?;
    let (groups, stages) = stage_order(groups, &returns);
    cache.begin();
    let any_solo = p.tracks.iter().any(|t| t.solo) || p.groups.iter().any(|g| g.solo);
    // A group is silent when it or a group over it is muted, or when
    // something is soloed and nothing over it, under it or itself is; a
    // track is silent when it or a group over it is muted, or when
    // something is soloed and neither it nor a group over it is.
    let group_silent = |g: &aaw_model::Group| {
        let over = p.ancestors(&g.id);
        // A return under it is heard, as returns are never solo-muted.
        let under_solo = p.tracks_under(&g.id).iter().any(|t| t.solo)
            || p.descendant_groups(&g.id).iter().any(|d| d.solo)
            || !p.returns_under(&g.id).is_empty();
        g.mute || over.iter().any(|a| a.mute) || (any_solo && !g.solo && !over.iter().any(|a| a.solo) && !under_solo)
    };
    let track_silent = |t: &aaw_model::Track| track_silent(p, t);
    let group_index = |t: &aaw_model::Track| t.group.as_deref().and_then(|g| groups.iter().position(|x| x.id == g));
    let index: HashMap<&str, usize> = p.tracks.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
    let order: Vec<&aaw_model::Track> = p.render_order().into_iter().filter(|t| needed.contains(&t.id)).collect();
    let mut keys: HashMap<&str, String> = order
        .iter()
        .map(|t| (t.id.as_str(), voices_key(p, index[t.id.as_str()], directory)))
        .collect();
    let stale: Vec<usize> = order
        .iter()
        .filter(|t| cache.tracks.get(&t.id).is_none_or(|e| e.key != keys[t.id.as_str()]))
        .map(|t| index[t.id.as_str()])
        .collect();
    prepare_ahead(p, directory, cache, &stale);
    let mut tracks: Vec<TrackProgram> = Vec::new();
    for t in order {
        let key = keys.remove(t.id.as_str()).expect("a key for each track");
        let voices_id = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&key, total).hash(&mut h);
            h.finish()
        };
        let voices = voices(p, index[t.id.as_str()], key, directory, cache)?;
        let mut lanes = Lanes::new(Owner::Track(t), &t.automation, p);
        let mut synth = None;
        // A frozen track plays its file: no synth, no inserts, and no lanes
        // on them; its fader, pan and sends are live.
        let frozen = t.frozen.is_some();
        let effects: &[Effect] = if frozen { &[] } else { &t.effects };
        if let Some((midi, spec)) = t.midi.as_ref().and_then(|m| m.synth().map(|s| (m, s))).filter(|_| !frozen) {
            // Each wavetable oscillator's table: built in, or a sample's cycle.
            let mut tables = HashMap::new();
            for (id, o) in &spec.oscillators {
                if o.wave != aaw_model::Wave::Wavetable {
                    continue;
                }
                let table = match Wavetable::builtin(&o.table) {
                    Some(t) => t,
                    None => cache.wavetable(p, directory, &o.table).map_err(|e| format!("{}: oscillator {id}: {e}", t.id))?,
                };
                tables.insert(id.clone(), table);
            }
            synth = Some(SynthProgram {
                notes: cache.synth_notes(p, t, midi),
                patch: Arc::new(Patch::new(spec, &lanes.instrument, rate as f64, &map, track_seed(&t.id), &tables)),
                chain: chain(&spec.effects, |i| patch_effect_lanes(&lanes.instrument, i), p, cache, None, None, 0),
            });
        }
        let owner = format!("tracks.{}", t.id);
        // An instrument of the person's own plays what the host made of it,
        // by the track and `custom::INSTRUMENT`.
        let instrument = match t.midi.as_ref().and_then(|m| m.device().map(|d| (m, d))).filter(|_| !frozen) {
            Some((midi, device)) => {
                let made = cache.devices.get(&(owner.clone(), crate::custom::INSTRUMENT)).cloned();
                Some(InstrumentPlan::new(cache.synth_notes(p, t, midi), device, std::mem::take(&mut lanes.instrument), made))
            }
            None => None,
        };
        // The inserts follow the patch's effects, or the instrument, so their
        // latency counts the patch chain's or the instrument's.
        let patch_latency = synth.as_ref().map_or(0, |s| s.chain.latency) + instrument.as_ref().map_or(0, |i| i.latency);
        let mut effect_lanes = std::mem::take(&mut lanes.effects);
        let mut chain = chain(effects, |i| effect_lanes.remove(&i).unwrap_or_default(), p, cache, Some(&t.id), Some(&owner), patch_latency);
        // The track waits for the slowest of its keys.
        let delay = chain
            .devices
            .iter()
            .filter_map(|d| d.plan.effect.sidechain())
            .filter_map(|name| tracks.iter().find(|s| s.id == name))
            .map(|s| s.delay + s.chain.latency)
            .max()
            .unwrap_or(0);
        route(&mut chain, &tracks, |source| delay - (source.delay + source.chain.latency));
        let sends = returns
            .iter()
            .map(|r| match t.sends.iter().find(|s| s.to == r.id) {
                Some(s) => SendProgram {
                    pre_fader: s.pre_fader,
                    level: Some(Param::new(s.gain_db, lanes.sends.get(&r.id))),
                    delay: 0,
                },
                None => SendProgram {
                    pre_fader: false,
                    level: None,
                    delay: 0,
                },
            })
            .collect();
        tracks.push(TrackProgram {
            id: t.id.clone(),
            voices,
            synth,
            instrument,
            voices_id,
            chain,
            gain: lanes.channel("gain_db", t.gain_db),
            pan: lanes.channel("pan", t.pan),
            silent: track_silent(t),
            sends,
            delay,
            align: 0,
            in_mix: heard.contains(&t.id.as_str()),
            automation: lanes.params,
            group: group_index(t),
            reach: 0,
        });
    }
    // Groups, without their routing yet, which needs the common timeline.
    let mut summed: Vec<GroupProgram> = Vec::new();
    for g in &groups {
        let mut lanes = Lanes::new(Owner::Group(g), &g.automation, p);
        let mut effect_lanes = std::mem::take(&mut lanes.effects);
        let owner = format!("groups.{}", g.id);
        let chain = chain(&g.effects, |i| effect_lanes.remove(&i).unwrap_or_default(), p, cache, Some(&g.id), Some(&owner), 0);
        let sends = returns
            .iter()
            .map(|r| match g.sends.iter().find(|s| s.to == r.id) {
                Some(s) => SendProgram {
                    pre_fader: s.pre_fader,
                    level: Some(Param::new(s.gain_db, lanes.sends.get(&r.id))),
                    delay: 0,
                },
                None => SendProgram {
                    pre_fader: false,
                    level: None,
                    delay: 0,
                },
            })
            .collect();
        summed.push(GroupProgram {
            id: g.id.clone(),
            lead: chain.latency,
            reach: 0,
            chain,
            gain: lanes.channel("gain_db", g.gain_db),
            pan: lanes.channel("pan", g.pan),
            silent: group_silent(g),
            sends,
            group: g.group.as_deref().and_then(|parent| groups.iter().position(|x| x.id == parent)),
            members: tracks.iter().filter(|t| t.group.is_some_and(|i| groups[i].id == g.id)).map(|t| t.id.clone()).collect(),
            groups: groups.iter().filter(|c| c.group.as_deref() == Some(&g.id)).map(|c| c.id.clone()).collect(),
            in_mix: match scope {
                Scope::Song => true,
                Scope::Channel(id) => g.id == id,
            },
            automation: lanes.params,
        });
    }
    // The returns, without their routing yet either.
    let group_muted = |id: &str| p.group(id).is_some_and(|g| g.mute) || p.ancestors(id).iter().any(|a| a.mute);
    let mut buses: Vec<ReturnProgram> = Vec::new();
    for &r in &returns {
        let mut lanes = Lanes::new(Owner::Return(r), &r.automation, p);
        let mut effect_lanes = std::mem::take(&mut lanes.effects);
        let owner = format!("returns.{}", r.id);
        let chain = chain(&r.effects, |i| effect_lanes.remove(&i).unwrap_or_default(), p, cache, Some(&r.id), Some(&owner), 0);
        buses.push(ReturnProgram {
            id: r.id.clone(),
            chain,
            gain: lanes.channel("gain_db", r.gain_db),
            pan: lanes.channel("pan", r.pan),
            mute: r.mute || r.group.as_deref().is_some_and(group_muted),
            align: 0,
            group: r.group.as_deref().and_then(|g| groups.iter().position(|x| x.id == g)),
            lead: 0,
            senders: p.senders(&r.id).into_iter().chain(p.sending_groups(&r.id)).map(str::to_string).collect(),
            automation: lanes.params,
        });
    }
    // Where each runs against the timeline. A group's input leads it by its
    // chain's latency over its reach; a group's reach is its own group's
    // lead, or a return's it sends to if that is later; a return in a group
    // leads by its chain's latency over the group's lead. Each depends only
    // on what is after it in the signal, so this settles in as many rounds
    // as there are groups and returns, the rules refusing a loop.
    let sent_lead = |sends: &[SendProgram], buses: &[ReturnProgram]| {
        sends.iter().zip(buses).filter(|(s, _)| s.level.is_some()).map(|(_, r)| r.lead).max().unwrap_or(0)
    };
    for _ in 0..=summed.len() + buses.len() {
        let mut changed = false;
        for i in 0..buses.len() {
            let lead = buses[i].group.map_or(0, |h| buses[i].chain.latency + summed[h].lead);
            changed |= lead != buses[i].lead;
            buses[i].lead = lead;
        }
        for i in 0..summed.len() {
            let reach = summed[i].group.map_or(0, |h| summed[h].lead).max(sent_lead(&summed[i].sends, &buses));
            changed |= reach != summed[i].reach;
            summed[i].reach = reach;
            summed[i].lead = summed[i].chain.latency + reach;
        }
        if !changed {
            break;
        }
    }
    for t in &mut tracks {
        t.reach = t.group.map_or(0, |i| summed[i].lead).max(sent_lead(&t.sends, &buses));
        for (s, r) in t.sends.iter_mut().zip(&buses) {
            s.delay = t.reach.saturating_sub(r.lead);
        }
    }
    for g in &mut summed {
        for (s, r) in g.sends.iter_mut().zip(&buses) {
            s.delay = g.reach.saturating_sub(r.lead);
        }
    }
    // The faders' timeline: every track's inserts have come through, each
    // early by its reach, so that a group's output lands on it too, and
    // each group's and return's keys have come through before its input.
    let own = |t: &TrackProgram| t.delay + t.chain.latency;
    let key_delay = |chain: &ChainProgram| {
        chain
            .devices
            .iter()
            .filter_map(|d| d.plan.effect.sidechain())
            .filter_map(|name| tracks.iter().find(|s| s.id == name))
            .map(own)
            .max()
            .unwrap_or(0)
    };
    let track_offset = tracks
        .iter()
        .map(|t| own(t) + t.reach)
        .chain(summed.iter().map(|g| key_delay(&g.chain) + g.lead))
        .chain(buses.iter().map(|r| key_delay(&r.chain) + r.lead))
        .max()
        .unwrap_or(0);
    for i in 0..tracks.len() {
        tracks[i].align = track_offset - tracks[i].reach - own(&tracks[i]);
    }
    for g in &mut summed {
        let input = track_offset - g.lead;
        route(&mut g.chain, &tracks, |source| input - own(source));
    }
    for r in &mut buses {
        let input = track_offset - r.lead;
        route(&mut r.chain, &tracks, |source| input - own(source));
    }
    // The dry sum waits for the slowest return to the master.
    let return_latency = buses.iter().filter(|r| r.group.is_none()).map(|r| r.chain.latency).max().unwrap_or(0);
    for r in buses.iter_mut().filter(|r| r.group.is_none()) {
        r.align = return_latency - r.chain.latency;
    }
    // Track and return previews are stems, so they omit the master chain.
    let mut lanes = Lanes::new(Owner::Master(&p.master), &p.master.automation, p);
    let master_effects: &[Effect] = if matches!(scope, Scope::Song) { &p.master.effects } else { &[] };
    let mut effect_lanes = std::mem::take(&mut lanes.effects);
    let master = MasterProgram {
        gain: lanes.channel("gain_db", p.session.master_gain_db),
        chain: chain(master_effects, |i| effect_lanes.remove(&i).unwrap_or_default(), p, cache, Some("master"), Some("master"), 0),
        automation: lanes.params,
    };
    cache.finish();
    let latency = track_offset + return_latency + master.chain.latency;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let devices = |chain: &ChainProgram, h: &mut std::collections::hash_map::DefaultHasher| {
        for d in &chain.devices {
            (d.plan.signature, d.upstream, d.key.as_ref().map(|k| (k.source, k.delay))).hash(h);
        }
        chain.devices.len().hash(h);
    };
    (rate, track_offset, return_latency, latency).hash(&mut h);
    for t in &tracks {
        (&t.id, t.delay, t.align, t.in_mix, t.group, t.synth.as_ref().map(|s| s.patch.signature), t.instrument.as_ref().map(|i| i.signature)).hash(&mut h);
        if let Some(s) = &t.synth {
            devices(&s.chain, &mut h);
        }
        devices(&t.chain, &mut h);
    }
    for g in &summed {
        (&g.id, g.lead, g.in_mix, g.group).hash(&mut h);
        devices(&g.chain, &mut h);
    }
    stages.hash(&mut h);
    for t in &tracks {
        (t.reach, t.sends.iter().map(|s| s.delay).collect::<Vec<_>>()).hash(&mut h);
    }
    for g in &summed {
        (g.reach, g.sends.iter().map(|s| s.delay).collect::<Vec<_>>()).hash(&mut h);
    }
    for r in &buses {
        (&r.id, r.align, r.group, r.lead).hash(&mut h);
        devices(&r.chain, &mut h);
    }
    devices(&master.chain, &mut h);
    Ok(Program {
        rate: rate as u32,
        tempo: map.opening(),
        map,
        click_beats: p.session.meter().beat_f64(),
        beats_per_bar: p.session.meter().beats,
        total,
        tracks,
        groups: summed,
        returns: buses,
        stages,
        master,
        fade: total.min((p.session.end_fade_ms * rate as f64 / 1000.0).round_ties_even() as usize),
        track_offset,
        return_latency,
        latency,
        structure: h.finish(),
    })
}
