//! What the app draws: the arrangement of a revision, and which objects a
//! change touched. Positions are beats as floats, for display only; the song's
//! exact values stay in the host.

use crate::files::{FileView, Files};
use aaw_host::session::Doc;
use aaw_host::tree::{Item, Node};
use aaw_model::describe::{self, Initial, Kind};
use aaw_model::rules::{midi, synth_param, synth_params, target, Domain, Owner, TargetKind};
use aaw_model::value::{py_eq, Value};
use aaw_model::{AudioClip, Curve, Effect, Lane, Project, TempoMap};
use num_traits::ToPrimitive;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A step of the song's tempo: from `beat` on, `bpm` quarter notes a
/// minute, the step starting `seconds` into the song.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TempoStepView {
    pub beat: f64,
    pub seconds: f64,
    pub bpm: f64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Arrangement {
    pub revision: u64,
    pub project_sha256: String,
    pub title: String,
    /// The tempo at beat 0.
    pub tempo: f64,
    /// The song's tempo through time, a step from each beat on, the first at
    /// beat 0: one step for a song that keeps one tempo.
    pub tempo_steps: Vec<TempoStepView>,
    /// The time signature as written, `4/4`.
    pub time_signature: String,
    /// A bar in beats as the song writes them: 3 in 3/4 and 6/8, 3.5 in 7/8.
    pub bar_beats: f64,
    /// The note the time signature counts, in those beats: 1 in 3/4, 0.5 in 6/8.
    pub beat_unit: f64,
    pub length_beats: f64,
    /// Frames a second, which an equalizer's curve is drawn against.
    pub sample_rate: u32,
    pub tracks: Vec<TrackView>,
    pub groups: Vec<GroupView>,
    pub returns: Vec<ReturnView>,
    pub master: MasterView,
    pub sections: Vec<SectionView>,
    /// The person's markers, in time order.
    pub markers: Vec<MarkerView>,
    /// The files the tracks' audio clips play.
    pub files: Vec<FileView>,
    /// The song's samples by ID, placed or not, in the song's order.
    pub samples: Vec<SampleView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FieldKind {
    /// A number from `min` to `max`.
    Number,
    /// A whole number from `min` to `max`, or one of `choices`.
    Integer,
    /// One of `choices`.
    Choice,
    Flag,
    /// A length in beats, written as a number or a fraction such as `3/4`.
    Beats,
    /// One of `choices`, the tracks that can key the effect, or none.
    Track,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FieldValue {
    Number { value: f64 },
    Text { value: String },
    Flag { value: bool },
    /// Left out: an optional field that is off.
    Absent,
}

/// One field of an effect, with what a control for it needs: a device panel
/// is drawn from these without knowing the effects one by one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FieldView {
    /// The field within its effect, such as `cutoff_hz` or `bands.0.gain_db`.
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub value: FieldValue,
    pub min: f64,
    pub max: f64,
    pub unit: String,
    /// Whether the value is best moved in equal ratios, as a frequency is.
    pub log: bool,
    pub choices: Vec<String>,
    /// Whether the field may be `Absent`.
    pub optional: bool,
    /// The value a reset gives: the default, or a place to start.
    pub initial: FieldValue,
    /// Whether a playing song glides to a new value. Other fields give the
    /// device new state, which the song fades through, so a control for one
    /// sends its value when the drag ends.
    pub live: bool,
    /// The parameter a lane for this field has; None where automation cannot
    /// move the field.
    pub param: Option<String>,
    /// The key of the lane that moves the field.
    pub lane: Option<u64>,
    /// The equalizer band the field belongs to.
    pub band: Option<u32>,
}

/// An effect in a chain.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectView {
    /// The effect's handle.
    pub key: u64,
    pub kind: String,
    pub id: Option<String>,
    pub bypass: bool,
    pub fields: Vec<FieldView>,
    /// An equalizer's bands.
    pub bands: u32,
    /// A rack's title.
    pub name: Option<String>,
    /// A rack's effects, in order, each drawn as its own panel inside the
    /// rack's frame; empty for any other effect.
    pub effects: Vec<EffectView>,
    /// A line the panel says under a device of the person's own: why it is
    /// not installed. What a device is doing while the song plays comes by
    /// `SongObserver::devices`.
    pub note: Option<String>,
}

/// The devices of the person's own installed for a project, by slug.
pub type Devices = HashMap<String, aaw_host::devices::Installed>;

/// The devices installed for the project in `directory`, read again at
/// most once a second, since an arrangement is drawn after every edit.
pub fn devices_in(directory: &Path) -> Devices {
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};
    static KNOWN: LazyLock<Mutex<HashMap<PathBuf, (Instant, Devices)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, found)) = known.get(directory) {
        if at.elapsed() < Duration::from_secs(1) {
            return found.clone();
        }
    }
    let found: Devices = aaw_host::devices::list(Some(directory)).devices.into_iter().map(|d| (d.manifest.slug.clone(), d)).collect();
    known.insert(directory.to_path_buf(), (Instant::now(), found.clone()));
    found
}

/// A device's fields as controls need them, from its manifest: a number
/// with its range, a choice or a switch, each with the song's value or the
/// manifest's default, and a lane where the manifest allows one.
fn device_fields(d: &aaw_model::Device, device: &aaw_host::devices::Installed, index: usize, reference: &str, driven: &Driven, within: Option<(usize, &str)>) -> Vec<FieldView> {
    use aaw_host::devices::FieldKind as K;
    device
        .manifest
        .fields
        .iter()
        .map(|f| {
            let name = format!("fields.{}", f.name);
            let lane = match within {
                Some((rack, _)) => driven.effects.get(&(rack, format!("effects.{index}.{name}"))).copied(),
                None => driven.effects.get(&(index, name.clone())).copied(),
            };
            let value = d.fields.get(&f.name).map_or_else(|| f.default.to_value(), aaw_model::FieldValue::to_value);
            FieldView {
                label: f.label.clone(),
                kind: match f.kind {
                    K::Switch => FieldKind::Flag,
                    K::Choice => FieldKind::Choice,
                    _ => FieldKind::Number,
                },
                value: field_value(Some(&value)),
                min: f.min,
                max: f.max,
                unit: f.unit.clone(),
                log: f.log,
                choices: f.choices.clone(),
                optional: false,
                initial: field_value(Some(&f.default.to_value())),
                live: true,
                param: (f.lane && f.kind.numeric()).then(|| format!("effects.{reference}.{name}")),
                lane,
                band: None,
                name,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PointView {
    pub key: u64,
    pub at: f64,
    pub value: f64,
    /// Whether the value holds until the next point instead of moving to it.
    pub hold: bool,
    /// How the segment to the next point bends, from -1 to 1: above zero it
    /// starts slowly, below zero it finishes slowly, and zero is straight.
    pub shape: f64,
}

/// An automation lane.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LaneView {
    pub key: u64,
    pub param: String,
    pub label: String,
    pub unit: String,
    /// The range to draw and drag in. Levels show -60 to +6 dB as the faders
    /// do; the song allows more, and points outside are drawn at the edge.
    pub min: f64,
    pub max: f64,
    pub log: bool,
    pub points: Vec<PointView>,
}

/// A parameter that could have a lane and has none.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LaneTarget {
    pub param: String,
    pub label: String,
}

/// A pad of a MIDI track's sampler.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PadView {
    pub name: String,
    pub sample: String,
    pub gain_db: f64,
    /// Whether notes hold the sample for their duration.
    pub gate: bool,
    /// The sample's root note as a MIDI number, for a pad that notes can
    /// play at other pitches.
    pub root: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TrackView {
    /// The track's handle: the same for as long as the host runs, through
    /// renames and moves.
    pub key: u64,
    pub id: String,
    /// What the header shows: the track's name, or its ID without one.
    pub name: String,
    /// Its own color, one of `palette()` by name, if it has one.
    pub color: Option<String>,
    /// The color it is drawn in: its own, or one by its place in the song.
    pub shown_color: String,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    pub effects: Vec<EffectView>,
    pub sends: Vec<SendView>,
    pub lanes: Vec<LaneView>,
    pub lane_targets: Vec<LaneTarget>,
    /// A MIDI track's sampler's pads; an audio track has none.
    pub pads: Vec<PadView>,
    pub audio: Vec<AudioClipView>,
    /// Whether it is a MIDI track, whose clips are `note_clips`, or else an
    /// audio track, whose clips are `audio`.
    pub midi: bool,
    /// A MIDI track's MIDI effects, before its instrument, in order; none
    /// of their fields takes a lane.
    pub midi_effects: Vec<EffectView>,
    /// The kind of a MIDI track's instrument, such as `sampler`; None
    /// without one.
    pub instrument: Option<String>,
    /// Which notes play which of a MIDI track's sampler's pads.
    pub map: Vec<NoteMapView>,
    /// The instrument as the Sampler device, when it is one.
    pub sampler: Option<SamplerView>,
    /// The instrument as a Drum Rack, when it is one: a sampler flagged
    /// `drum_rack`, or of several pads.
    pub drum_rack: Option<DrumRackView>,
    /// The instrument as the Synth, when it is one.
    pub synth: Option<SynthView>,
    /// The instrument when it is one of the person's own, drawn as a device
    /// of the person's own is in a chain: its fields from its manifest.
    pub plugin: Option<EffectView>,
    pub note_clips: Vec<NoteClipView>,
    /// The key of the group the track is in, if any. A group's tracks are
    /// next to each other among the tracks.
    pub group: Option<u64>,
    /// Where the track records from, if anywhere.
    pub input: Option<crate::edits::InputChoice>,
    /// The input in a few words, for the header.
    pub input_label: Option<String>,
    /// Whether the track is frozen: its file plays in its devices' place,
    /// and its clips and devices cannot be edited until it is unfrozen.
    pub frozen: bool,
}

/// A group: the tracks and groups that name it summed through its own
/// chain, gain and pan, drawn as a row above them, set in under the group
/// it is in.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupView {
    pub key: u64,
    pub id: String,
    /// What the header shows: the group's name, or its ID without one.
    pub name: String,
    /// Its own color, one of `palette()` by name, if it has one.
    pub color: Option<String>,
    /// The color it is drawn in: its own, or one by its place in the song.
    pub shown_color: String,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    pub effects: Vec<EffectView>,
    pub sends: Vec<SendView>,
    pub lanes: Vec<LaneView>,
    pub lane_targets: Vec<LaneTarget>,
    /// The keys of its tracks, in their order: the ones that name it.
    pub tracks: Vec<u64>,
    /// The keys of the groups in it, in their order.
    pub groups: Vec<u64>,
    /// The key of the group it is in, if any.
    pub group: Option<u64>,
}

/// A MIDI track's Synth as the panel draws it: every part's fields as
/// controls need them, each field named by its path in the patch, so a
/// control's edit is `SynthSet` of that path.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SynthView {
    /// The patch's name, when the sound came from one.
    pub patch: Option<String>,
    /// The Synth's own fields: voices, glide, velocity and seed.
    pub fields: Vec<FieldView>,
    pub oscillators: Vec<SynthGroup>,
    pub filter: Vec<FieldView>,
    pub envelopes: Vec<SynthGroup>,
    pub lfos: Vec<SynthGroup>,
    /// A field for each macro, named `macros.NAME`.
    pub macros: Vec<FieldView>,
    pub modulation: Vec<ModulationView>,
    /// The patch's own effects, each as an effect's panel draws it; a
    /// field's `param` is `instrument.effects.REF.FIELD`.
    pub effects: Vec<EffectView>,
}

/// A part of the Synth that there are several of, by its ID: an oscillator,
/// an envelope or an LFO, with its fields.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SynthGroup {
    pub name: String,
    pub fields: Vec<FieldView>,
    /// For a wavetable oscillator, its table's cycle at 64 points, -1 to 1,
    /// for the drawing; empty for any other wave or a table that cannot be
    /// read.
    pub cycle: Vec<f64>,
}

/// An entry of the Synth's matrix, with the unit of its amount.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ModulationView {
    pub source: String,
    pub target: String,
    pub amount: f64,
    pub unit: String,
    /// The field of the panel the entry moves, by its path, for the mark on
    /// its control: an oscillator's pitch is its `semitones`. None for
    /// `pitch`, which moves every oscillator.
    pub field: Option<String>,
}

/// The field of the panel a matrix target moves, by its path in the patch:
/// `oscillators.a.pitch` moves `oscillators.a.semitones`, and every other
/// target is a field of its own name. None for `pitch`, which is every
/// oscillator's, and for a name that is no target.
pub fn mod_field(target: &str) -> Option<String> {
    let parts: Vec<&str> = target.split('.').collect();
    match parts.as_slice() {
        ["oscillators", id, "pitch"] => Some(format!("oscillators.{id}.semitones")),
        ["oscillators", _, "level_db" | "pan" | "pulse_width" | "unison_detune_cents"] => Some(target.to_string()),
        ["width_percent"] => Some(target.to_string()),
        ["filter", "cutoff_hz" | "resonance_percent" | "drive_db"] => Some(target.to_string()),
        ["envelopes", _, "attack_ms" | "decay_ms" | "sustain_percent" | "release_ms"] => Some(target.to_string()),
        _ => None,
    }
}

/// One of the named colors a track, a group, a return or a clip takes, with
/// its RGB as 0xRRGGBB.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Swatch {
    pub name: String,
    pub rgb: u32,
}

/// The named colors, in the order the grid of swatches shows them: two rows
/// of twelve.
#[uniffi::export]
pub fn palette() -> Vec<Swatch> {
    aaw_model::COLORS.iter().map(|(name, rgb)| Swatch { name: name.to_string(), rgb: *rgb }).collect()
}

/// The matrix target a field of the panel stands for, by the field's path,
/// for a source dropped on its control: `oscillators.a.semitones` is the
/// target `oscillators.a.pitch`. None for a field the matrix cannot move.
#[uniffi::export]
pub fn synth_mod_target(field: String) -> Option<String> {
    let parts: Vec<&str> = field.split('.').collect();
    match parts.as_slice() {
        ["oscillators", id, "semitones"] => Some(format!("oscillators.{id}.pitch")),
        ["oscillators", _, "level_db" | "pan" | "pulse_width" | "unison_detune_cents"] => Some(field.clone()),
        ["width_percent"] => Some(field.clone()),
        ["filter", "cutoff_hz" | "resonance_percent" | "drive_db"] => Some(field.clone()),
        ["envelopes", _, "attack_ms" | "decay_ms" | "sustain_percent" | "release_ms"] => Some(field.clone()),
        _ => None,
    }
}

/// A MIDI track's Sampler device: a sampler that is empty, or one pad played
/// on every note at its pitch, as the app's panel draws it. A sampler of
/// several pads, such as a kit, is listed instead and has none of this.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SamplerView {
    /// The pad and its sample, once a sample is loaded, and the sample's
    /// file, relative to the song's folder, for measuring its pitch.
    pub pad: Option<String>,
    pub sample: Option<String>,
    pub path: String,
    /// The pad's fields as the panel's controls need them, from the model's
    /// description of a pad; none while the Sampler is empty. The start and
    /// the end go as far as the file does.
    pub fields: Vec<FieldView>,
    /// The sample's root note as a MIDI number and as the song writes it,
    /// when it has one; without one the keys play it as it is at middle C.
    pub root: Option<i32>,
    pub root_text: String,
    /// The identity of the sample's file among the arrangement's `files`,
    /// or 0 when there is none or it cannot be read, and its length.
    pub file: u64,
    pub seconds: f64,
    /// The seconds of the file the pad plays from and to; the end is the
    /// file's when the pad has none of its own.
    pub start_seconds: f64,
    pub end_seconds: f64,
}

/// A MIDI track's sampler drawn as a Drum Rack: a pad a key.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrumRackView {
    /// Each key that plays a pad, low to high, and after them each pad no
    /// key plays.
    pub keys: Vec<DrumKeyView>,
    /// Whether any pad is soloed.
    pub soloed: bool,
}

/// A key of a Drum Rack and its pad, drawn as the Sampler draws its one
/// pad.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrumKeyView {
    /// The key, or None for a pad that no key plays.
    pub note: Option<i32>,
    /// Whether the key plays its pad at its pitch, as part of a range.
    pub pitched: bool,
    pub pad: SamplerView,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Whether the pad sounds: not muted, and soloed if any pad is.
    pub sounds: bool,
    /// The fields no Sampler panel shows: the group whose pads cut each
    /// other off, whether it plays as one channel, and the tempo its file
    /// was made at, which a key plays it at the song's, by `stretch`.
    pub choke_group: Option<String>,
    pub mono: bool,
    pub source_bpm: Option<f64>,
    pub stretch: String,
}

/// Notes a sampler's pad plays: from `low` to `high`, inclusive, at their
/// pitches when `pitched`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteMapView {
    pub low: i32,
    pub high: i32,
    pub pad: String,
    pub pitched: bool,
}

/// A note of a note clip.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteView {
    pub key: u64,
    pub id: String,
    pub pitch: i32,
    /// Beats from the clip's start; negative before it.
    pub at: f64,
    pub duration: f64,
    pub velocity: u32,
    /// The place and length as the song writes them, such as `1/3`.
    pub at_text: String,
    pub duration_text: String,
}

/// A clip of a MIDI track, with the notes it owns.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteClipView {
    pub key: u64,
    /// How commands address the clip, such as `@12`.
    pub reference: String,
    pub id: String,
    pub at: f64,
    pub length_beats: f64,
    /// The loop's length when the clip loops: its first so many beats play
    /// again at each wrap until its end.
    pub loop_beats: Option<f64>,
    /// How far into its loop a looped clip starts: it plays from there to the
    /// loop's end, then the whole loop from each wrap. 0 for most clips.
    pub loop_offset_beats: f64,
    pub notes: Vec<NoteView>,
    /// False when the clip is deactivated: it is drawn and plays nothing.
    pub active: bool,
    /// Its own color, one of `palette()` by name, if it has one.
    pub color: Option<String>,
    /// The color it is drawn in: its own, or its track's.
    pub shown_color: String,
}

/// A send from a track to a return.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SendView {
    /// The return's ID.
    pub to: String,
    pub gain_db: f64,
}

/// An audio clip: part of a sample file on a track's timeline.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AudioClipView {
    pub key: u64,
    /// How commands address the clip, such as `@12`.
    pub reference: String,
    pub sample: String,
    /// The beat its start plays on.
    pub at: f64,
    /// How long before that its sound starts, in beats: its lead, no earlier
    /// than its file's start or the song's. A clip is drawn from where its
    /// sound starts.
    pub lead_beats: f64,
    /// How long it plays before it leaves, in beats: to its end, or to its
    /// file's; a looped clip's own length.
    pub length_beats: f64,
    /// The loop's length when the clip loops: its first so many beats of the
    /// file play again at each wrap until its end.
    pub loop_beats: Option<f64>,
    /// How far into its loop a looped clip starts, in beats: it plays the file
    /// from there to the loop's end, then the whole loop from each wrap.
    pub loop_offset_beats: f64,
    /// How long it sounds after that while it fades out, in beats: its fade
    /// out, as far as its file goes. A clip is drawn to where its sound ends.
    pub tail_beats: f64,
    /// The seconds of its file it plays from and to; the end is the file's
    /// when the clip has none of its own.
    pub source_start_seconds: f64,
    pub source_end_seconds: f64,
    /// Seconds of its file that go by in a beat of the song.
    pub seconds_per_beat: f64,
    pub gain_db: f64,
    pub fade_in_ms: f64,
    pub fade_out_ms: f64,
    /// `equal_power` or `linear`.
    pub fade_curve: String,
    /// The file's tempo, when the clip follows the song's.
    pub source_bpm: Option<f64>,
    /// `repitch`, `preserve_pitch` or `preserve_formants`.
    pub stretch: String,
    /// Semitones it is moved by, a fraction a part of one.
    pub transpose: f64,
    /// The identity of its file among the arrangement's `files`, or 0 when
    /// the file cannot be read.
    pub file: u64,
    /// False when the clip is deactivated: it is drawn and plays nothing.
    pub active: bool,
    /// Its own color, one of `palette()` by name, if it has one.
    pub color: Option<String>,
    /// The color it is drawn in: its own, or its track's.
    pub shown_color: String,
    /// Its warp markers in order, none when it is not warped: between two
    /// it plays at the one speed that takes each second to its beat.
    pub warp: Vec<WarpMarkerView>,
}

/// A warp marker of an audio clip: the second of its file that plays on a
/// beat counted from the clip's `at`, before it when negative.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WarpMarkerView {
    pub beat: f64,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReturnView {
    pub key: u64,
    pub id: String,
    /// What the header shows: the return's name, or its ID without one.
    pub name: String,
    /// Its color, one of `palette()` by name; a return without one has none.
    pub color: Option<String>,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    /// The key of the group its output goes into; None for the master.
    pub group: Option<u64>,
    pub effects: Vec<EffectView>,
    pub lanes: Vec<LaneView>,
    pub lane_targets: Vec<LaneTarget>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MasterView {
    pub gain_db: f64,
    pub effects: Vec<EffectView>,
    pub lanes: Vec<LaneView>,
    pub lane_targets: Vec<LaneTarget>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SectionView {
    pub key: u64,
    pub id: String,
    pub at: f64,
    pub length_beats: f64,
}

/// A sample the song lists, as `samples.ID` names it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SampleView {
    pub id: String,
    /// Its file, relative to the song's folder.
    pub path: String,
    pub root_note: Option<String>,
}

/// A note the person left at a beat while listening.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MarkerView {
    pub key: u64,
    pub id: String,
    pub at: f64,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Part {
    /// Title, tempo or length.
    Session,
    Track,
    Clip,
    Group,
    Return,
    Master,
    Section,
    Marker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Delta {
    Added,
    Changed,
    Removed,
}

/// An object a change affected. `key` is 0 for the session and the master.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Touch {
    pub part: Part,
    pub key: u64,
    pub delta: Delta,
}

fn field_value(v: Option<&Value>) -> FieldValue {
    match v {
        Some(Value::Float(x)) => FieldValue::Number { value: *x },
        Some(Value::Int(n)) => FieldValue::Number {
            value: n.to_f64().unwrap_or(0.0),
        },
        Some(Value::Str(s)) => FieldValue::Text { value: s.clone() },
        Some(Value::Bool(b)) => FieldValue::Flag { value: *b },
        _ => FieldValue::Absent,
    }
}

fn initial(i: Initial) -> FieldValue {
    match i {
        Initial::Number(value) => FieldValue::Number { value },
        Initial::Text(s) => FieldValue::Text { value: s.to_string() },
        Initial::Flag(value) => FieldValue::Flag { value },
        Initial::Required | Initial::Absent => FieldValue::Absent,
    }
}

use aaw_model::rules::effect_ref;
use aaw_model::Place;

/// An owner's lanes by what they drive, as (effect index, field name) for an
/// effect's and the lane's own parameter otherwise, with each lane's handle.
#[derive(Default)]
struct Driven {
    effects: HashMap<(usize, String), u64>,
    /// A synth's fields by their path in the patch.
    instrument: HashMap<String, u64>,
    others: HashSet<String>,
}

impl Driven {
    fn new(owner: Owner, lanes: &[Lane], handles: &[Item]) -> Driven {
        let mut out = Driven {
            effects: HashMap::new(),
            instrument: HashMap::new(),
            others: HashSet::new(),
        };
        for (i, lane) in lanes.iter().enumerate() {
            match target(owner, &lane.param) {
                Ok(t) => match &t.kind {
                    TargetKind::Effect { index, .. } => {
                        out.effects.insert((*index, t.name()), handle(handles, i));
                    }
                    TargetKind::Instrument => {
                        out.instrument.insert(t.field.clone(), handle(handles, i));
                    }
                    _ => {
                        out.others.insert(t.key());
                    }
                },
                Err(_) => {}
            }
        }
        out
    }
}

/// An effect's fields, drawn from the model's description of its type.
/// `instrument` is set for an effect of a Synth's patch, whose lanes are the
/// track's on `instrument.effects.REF.FIELD`. `within` is the rack the
/// effect is in, for one inside a rack: the rack's place and its
/// reference, so that the field's lane is the owner's on
/// `effects.RACK.effects.REF.FIELD`.
fn fields(e: &Effect, index: usize, tracks: &[String], driven: &Driven, instrument: bool, within: Option<(usize, &str)>, devices: &Devices) -> Vec<FieldView> {
    let dump = e.dump(false);
    let reference = match within {
        Some((_, rack)) => format!("{rack}.effects.{}", effect_ref(e, index)),
        None => effect_ref(e, index),
    };
    if let Effect::Device(d) = e {
        return match devices.get(&d.name) {
            Some(device) => device_fields(d, device, index, &reference, driven, within),
            None => Vec::new(),
        };
    }
    let prefix = if instrument { "instrument." } else { "" };
    let field = |f: &describe::Field, value: Option<&Value>, name: String, band: Option<u32>| {
        let automatable = match band {
            Some(_) => describe::band_automatable(f.name).is_some(),
            None => describe::automatable(e.kind(), f.name).is_some(),
        };
        let lane = if instrument {
            driven.instrument.get(&format!("effects.{index}.{name}")).copied()
        } else {
            match within {
                Some((rack, _)) => driven.effects.get(&(rack, format!("effects.{index}.{name}"))).copied(),
                None => driven.effects.get(&(index, name.clone())).copied(),
            }
        };
        FieldView {
            label: f.label.to_string(),
            kind: match f.kind {
                Kind::Number => FieldKind::Number,
                Kind::Integer => FieldKind::Integer,
                Kind::Choice => FieldKind::Choice,
                Kind::Flag => FieldKind::Flag,
                Kind::Beats => FieldKind::Beats,
                Kind::Track => FieldKind::Track,
            },
            value: field_value(value),
            min: f.min,
            max: f.max,
            unit: f.unit.to_string(),
            log: f.log,
            choices: match f.kind {
                Kind::Track => tracks.to_vec(),
                _ => f.choices.iter().map(|c| c.to_string()).collect(),
            },
            optional: f.default == Initial::Absent,
            initial: initial(if f.default == Initial::Required || f.default == Initial::Absent { f.suggested } else { f.default }),
            live: !f.structural,
            param: automatable.then(|| format!("{prefix}effects.{reference}.{name}")),
            lane,
            band,
            name,
        }
    };
    match e {
        Effect::Eq(eq) => {
            let Some(Value::List(bands)) = dump.get("bands") else { return Vec::new() };
            // The bands' fields, then the equalizer's own.
            (0..eq.bands.len())
                .flat_map(|j| describe::BAND.iter().map(move |f| (j, f)))
                .map(|(j, f)| field(f, bands[j].get(f.name), format!("bands.{j}.{}", f.name), Some(j as u32)))
                .chain(describe::effect("eq").iter().map(|f| field(f, dump.get(f.name), f.name.to_string(), None)))
                .collect()
        }
        _ => describe::effect(e.kind()).iter().map(|f| field(f, dump.get(f.name), f.name.to_string(), None)).collect(),
    }
}

/// A MIDI track's MIDI effects, each with its fields from the model's
/// description of its kind, or a device of the person's own's from its
/// manifest; no field is a lane target.
fn midi_effects(midi: Option<&aaw_model::Midi>, handles: &[Item], devices: &Devices) -> Vec<EffectView> {
    let Some(midi) = midi else { return Vec::new() };
    midi.midi_effects
        .iter()
        .enumerate()
        .map(|(i, e)| {
            if let aaw_model::MidiEffect::Device(d) = e {
                return midi_device_view(d, handle(handles, i), devices);
            }
            let dump = e.dump(false);
            let fields = describe::effect(e.kind())
                .iter()
                .map(|f| FieldView {
                    label: f.label.to_string(),
                    kind: match f.kind {
                        Kind::Number => FieldKind::Number,
                        Kind::Integer => FieldKind::Integer,
                        Kind::Choice => FieldKind::Choice,
                        Kind::Flag => FieldKind::Flag,
                        Kind::Beats => FieldKind::Beats,
                        Kind::Track => FieldKind::Track,
                    },
                    value: field_value(dump.get(f.name)),
                    min: f.min,
                    max: f.max,
                    unit: f.unit.to_string(),
                    log: f.log,
                    choices: f.choices.iter().map(|c| c.to_string()).collect(),
                    optional: false,
                    initial: initial(f.default),
                    live: true,
                    param: None,
                    lane: None,
                    band: None,
                    name: f.name.to_string(),
                })
                .collect();
            EffectView {
                key: handle(handles, i),
                kind: e.kind().to_string(),
                id: e.id().filter(|id| !id.is_empty()).map(str::to_string),
                bypass: e.bypass(),
                fields,
                bands: 0,
                name: None,
                effects: Vec::new(),
                note: None,
            }
        })
        .collect()
}

/// A MIDI effect of the person's own as its panel draws it: titled as its
/// manifest names it, a control for each of its fields, set by its handle
/// as `fields.F`, none a lane target.
fn midi_device_view(d: &aaw_model::Device, key: u64, devices: &Devices) -> EffectView {
    let installed = devices.get(&d.name).filter(|x| x.midi());
    let fields = match installed {
        Some(device) => device_fields(d, device, 0, "", &Driven::default(), None)
            .into_iter()
            .map(|mut f| {
                f.param = None;
                f.lane = None;
                f
            })
            .collect(),
        None => Vec::new(),
    };
    EffectView {
        key,
        kind: "device".into(),
        id: d.id.clone().filter(|id| !id.is_empty()),
        bypass: d.bypass,
        fields,
        bands: 0,
        name: Some(installed.map_or_else(|| d.name.clone(), |x| x.manifest.name.clone())),
        effects: Vec::new(),
        note: match (devices.get(&d.name), installed) {
            (None, _) => Some(format!("{} is not installed under the project's or the workspace's devices/; the notes pass through", d.name)),
            (Some(_), None) => Some(format!("{} is not a MIDI effect; the notes pass through", d.name)),
            _ => None,
        },
    }
}

/// `tracks` are the tracks that may key the chain's compressors; a patch's
/// chain (`instrument`) has none. A rack's effects are drawn under it.
/// `devices` are the devices of the person's own installed for the project.
fn effects(chain: &[Effect], handles: &[Item], tracks: &[String], driven: &Driven, instrument: bool, devices: &Devices) -> Vec<EffectView> {
    effects_within(chain, handles, tracks, driven, instrument, None, devices)
}

fn effects_within(chain: &[Effect], handles: &[Item], tracks: &[String], driven: &Driven, instrument: bool, within: Option<(usize, &str)>, devices: &Devices) -> Vec<EffectView> {
    chain
        .iter()
        .enumerate()
        .map(|(i, e)| EffectView {
            key: handle(handles, i),
            kind: e.kind().to_string(),
            id: e.id().filter(|id| !id.is_empty()).map(str::to_string),
            bypass: e.bypass(),
            fields: fields(e, i, tracks, driven, instrument, within, devices),
            bands: match e {
                Effect::Eq(eq) => eq.bands.len() as u32,
                _ => 0,
            },
            // A device of the person's own is titled as its manifest names
            // it, or by its slug while it is not installed.
            name: match e {
                Effect::Device(d) => Some(devices.get(&d.name).map_or_else(|| d.name.clone(), |x| x.manifest.name.clone())),
                _ => e.name().map(str::to_string),
            },
            effects: match e {
                Effect::Rack(r) => {
                    let inner = handles.get(i).map(|item| items(&item.node, "effects")).unwrap_or(&[]);
                    let reference = effect_ref(e, i);
                    effects_within(&r.effects, inner, tracks, driven, instrument, Some((i, &reference)), devices)
                }
                _ => Vec::new(),
            },
            note: match e {
                Effect::Device(d) if !devices.contains_key(&d.name) => Some(format!("{} is not installed under the project's or the workspace's devices/; the sound passes through", d.name)),
                _ => None,
            },
        })
        .collect()
}

/// What an effect goes by in a lane's label: its ID, or its type.
fn effect_name(e: &Effect) -> &str {
    e.id().filter(|id| !id.is_empty()).unwrap_or(e.kind())
}

/// A synth field's label and unit, by its path in the patch: `Filter
/// cutoff`, `Osc a level`, `Macro tone`, `Chorus mix` for an effect of the
/// patch, which `synth` names.
pub fn synth_label(synth: &aaw_model::Synth, path: &str) -> (String, String) {
    let parts: Vec<&str> = path.split('.').collect();
    let spec = |table: &'static [describe::Field], name: &str| table.iter().find(|f| f.name == name).map(|f| (f.label, f.unit));
    if path.starts_with("effects.") {
        return match aaw_model::rules::synth_effect_param(synth, path) {
            Ok((index, name, _, _)) => {
                let e = &synth.effects[index];
                let field = name.rsplit('.').next().unwrap_or(&name);
                let f = match e {
                    Effect::Eq(_) if name.starts_with("bands.") => spec(describe::BAND, field),
                    _ => spec(describe::effect(e.kind()), field),
                };
                let band = name.split('.').nth(1).filter(|_| name.starts_with("bands.")).and_then(|b| b.parse::<usize>().ok()).map_or(String::new(), |b| format!(" band {}", b + 1));
                (
                    format!("{}{band} {}", effect_name(e), f.map_or(field, |f| f.0).to_lowercase()).trim().to_string(),
                    f.map_or("", |f| f.1).to_string(),
                )
            }
            Err(_) => (path.to_string(), String::new()),
        };
    }
    let (part, found) = match parts.as_slice() {
        [name] => ("".to_string(), spec(describe::SYNTH, name)),
        ["oscillators", id, name] => (format!("Osc {id} "), spec(describe::OSCILLATOR, name)),
        ["filter", name] => ("Filter ".to_string(), spec(describe::SYNTH_FILTER, name)),
        ["envelopes", id, name] => (format!("Env {id} "), spec(describe::ENVELOPE, name)),
        ["lfos", id, name] => (format!("LFO {id} "), spec(describe::LFO, name)),
        ["macros", name] => (format!("Macro {name}"), Some(("", ""))),
        _ => (path.to_string(), Some(("", ""))),
    };
    match found {
        Some((label, unit)) => (format!("{part}{}", if part.is_empty() { label.to_string() } else { label.to_lowercase() }).trim().to_string(), unit.to_string()),
        None => (path.to_string(), String::new()),
    }
}

/// A lane parameter as a person reads it, with its unit.
fn lane_label(owner: Owner, kind: &TargetKind, field: &str, devices: &Devices) -> (String, String) {
    match kind {
        TargetKind::Tempo => ("Tempo".into(), "BPM".into()),
        TargetKind::Channel if field == "pan" => ("Pan".into(), String::new()),
        TargetKind::Channel => ("Volume".into(), "dB".into()),
        TargetKind::Send(to) => (format!("Send {to}"), "dB".into()),
        TargetKind::Instrument => {
            // An instrument of the person's own: its manifest's label, after
            // its name.
            if let Some(d) = match owner {
                Owner::Track(t) => t.midi.as_ref().and_then(|m| m.device()),
                _ => None,
            } {
                let name = field.strip_prefix("fields.").unwrap_or(field);
                let installed = devices.get(&d.name);
                let spec = installed.and_then(|x| x.manifest.field(name).cloned());
                return (
                    format!("{} {}", installed.map_or(d.name.as_str(), |x| x.manifest.name.as_str()), spec.as_ref().map_or(name, |s| s.label.as_str())),
                    spec.map_or(String::new(), |s| s.unit),
                );
            }
            let synth = match owner {
                Owner::Track(t) => t.midi.as_ref().and_then(|m| m.synth()),
                _ => None,
            };
            let (label, unit) = match synth {
                Some(s) => synth_label(s, field),
                None => (field.to_string(), String::new()),
            };
            (format!("Synth {}", label.to_lowercase()), unit)
        }
        TargetKind::Effect { index, inner, band } => {
            let chain = owner.effects();
            let Some(e) = Effect::at(chain, Place::new(*index, *inner)) else {
                return (field.to_string(), String::new());
            };
            if let Effect::Device(d) = e {
                let spec = devices.get(&d.name).and_then(|x| x.manifest.field(field.strip_prefix("fields.").unwrap_or(field)).cloned());
                return (
                    format!("{} {}", effect_name(e), spec.as_ref().map_or(field.strip_prefix("fields.").unwrap_or(field), |s| s.label.as_str())),
                    spec.map_or(String::new(), |s| s.unit),
                );
            }
            // An effect inside a rack is named after the rack: "Drum Glue
            // › duck threshold".
            let rack = match inner {
                Some(_) => chain.get(*index).map(|r| format!("{} › ", r.name().or_else(|| r.id()).unwrap_or("Rack"))).unwrap_or_default(),
                None => String::new(),
            };
            let spec = |fields: &'static [describe::Field]| fields.iter().find(|f| f.name == field);
            match band {
                Some(b) => {
                    let f = spec(describe::BAND);
                    (
                        format!("{rack}{} band {} {}", effect_name(e), b + 1, f.map_or(field, |f| f.label)),
                        f.map_or("", |f| f.unit).to_string(),
                    )
                }
                None => {
                    let f = spec(describe::effect(e.kind()));
                    (
                        format!("{rack}{} {}", effect_name(e), f.map_or(field, |f| f.label)),
                        f.map_or("", |f| f.unit).to_string(),
                    )
                }
            }
        }
    }
}

fn lanes(owner: Owner, lanes: &[Lane], handles: &[Item], devices: &Devices) -> Vec<LaneView> {
    lanes
        .iter()
        .enumerate()
        .filter_map(|(i, lane)| {
            let t = target(owner, &lane.param).ok()?;
            let (label, unit) = lane_label(owner, &t.kind, &t.field, devices);
            // Levels show the range the faders cover; a device's field the
            // range its manifest gives it.
            let (min, max) = match &t.kind {
                TargetKind::Channel if t.field == "gain_db" => (-60.0, 6.0),
                // The tempo's own span, in tens, with room above and below.
                TargetKind::Tempo => {
                    let values = lane.points.iter().map(|p| p.value);
                    let (lo, hi) = (values.clone().fold(f64::INFINITY, f64::min), values.fold(f64::NEG_INFINITY, f64::max));
                    (((lo - 10.0) / 10.0).floor().max(2.0) * 10.0, ((hi + 10.0) / 10.0).ceil().min(40.0) * 10.0)
                }
                TargetKind::Send(_) => (-60.0, 0.0),
                TargetKind::Instrument if t.field.starts_with("fields.") => match owner {
                    Owner::Track(x) => x
                        .midi
                        .as_ref()
                        .and_then(|m| m.device())
                        .and_then(|d| devices.get(&d.name))
                        .and_then(|d| d.manifest.field(&t.field["fields.".len()..]).map(|f| (f.min, f.max)))
                        .unwrap_or((0.0, 1.0)),
                    _ => (0.0, 1.0),
                },
                TargetKind::Effect { index, inner, .. } => match Effect::at(owner.effects(), Place::new(*index, *inner)) {
                    Some(Effect::Device(d)) => devices
                        .get(&d.name)
                        .and_then(|x| x.manifest.field(t.field.strip_prefix("fields.").unwrap_or(&t.field)).map(|f| (f.min, f.max)))
                        .unwrap_or((0.0, 1.0)),
                    _ => (t.range.low, t.range.high),
                },
                _ => (t.range.low, t.range.high),
            };
            let point_handles = handles.get(i).map(|item| items(&item.node, "points")).unwrap_or(&[]);
            Some(LaneView {
                key: handle(handles, i),
                param: lane.param.clone(),
                label,
                unit,
                min,
                max,
                log: t.domain == Domain::Log,
                points: lane
                    .points
                    .iter()
                    .enumerate()
                    .map(|(j, p)| PointView {
                        key: handle(point_handles, j),
                        at: p.at_exact().to_f64().unwrap_or(0.0),
                        value: p.value,
                        hold: p.curve == Curve::Hold,
                        shape: p.shape,
                    })
                    .collect(),
            })
        })
        .collect()
}

/// The parameters of an owner that could have a lane and have none.
fn lane_targets(owner: Owner, sends: &[String], driven: &Driven, devices: &Devices) -> Vec<LaneTarget> {
    let mut params: Vec<String> = vec!["gain_db".into()];
    if !matches!(owner, Owner::Master(_)) {
        params.push("pan".into());
    }
    // The song's tempo, whose lane is the master's: a step from each beat on.
    if matches!(owner, Owner::Master(_)) {
        params.push(aaw_model::TEMPO_PARAM.into());
    }
    params.extend(sends.iter().map(|to| format!("sends.{to}.gain_db")));
    let mut out: Vec<LaneTarget> = params
        .into_iter()
        .filter_map(|param| {
            let t = target(owner, &param).ok()?;
            (!driven.others.contains(&t.key())).then(|| LaneTarget {
                label: lane_label(owner, &t.kind, &t.field, devices).0,
                param,
            })
        })
        .collect();
    if let Owner::Track(t) = owner {
        // An instrument of the person's own: the fields its manifest lets a
        // lane move.
        if let Some(installed) = t.midi.as_ref().and_then(|m| m.device()).and_then(|d| devices.get(&d.name)) {
            for f in installed.manifest.fields.iter().filter(|f| f.lane && f.kind.numeric()) {
                let field = format!("fields.{}", f.name);
                if driven.instrument.contains_key(&field) {
                    continue;
                }
                out.push(LaneTarget {
                    label: lane_label(owner, &TargetKind::Instrument, &field, devices).0,
                    param: format!("instrument.{field}"),
                });
            }
        }
        if let Some(synth) = t.midi.as_ref().and_then(|m| m.synth()) {
            for path in synth_params(synth) {
                let param = format!("instrument.{path}");
                // A patch effect's lane is keyed by the effect's index,
                // whatever it was named by.
                if let Ok(t) = target(owner, &param) {
                    if driven.instrument.contains_key(&t.field) {
                        continue;
                    }
                    out.push(LaneTarget {
                        label: lane_label(owner, &t.kind, &t.field, devices).0,
                        param,
                    });
                }
            }
        }
    }
    let chain = owner.effects();
    for (place, e, _) in Effect::flat(chain) {
        let (reference, lane_key) = match place.inner {
            Some(j) => {
                let rack = &chain[place.index];
                (format!("{}.effects.{}", effect_ref(rack, place.index), effect_ref(e, j)), format!("effects.{j}."))
            }
            None => (effect_ref(e, place.index), String::new()),
        };
        let names: Vec<String> = match e {
            Effect::Eq(eq) => (0..eq.bands.len())
                .flat_map(|j| describe::BAND.iter().map(move |f| (j, f)))
                .filter(|(_, f)| describe::band_automatable(f.name).is_some())
                .map(|(j, f)| format!("bands.{j}.{}", f.name))
                .chain(describe::effect("eq").iter().filter(|f| describe::automatable("eq", f.name).is_some()).map(|f| f.name.to_string()))
                .collect(),
            Effect::Device(d) => devices
                .get(&d.name)
                .map(|x| x.manifest.fields.iter().filter(|f| f.lane && f.kind.numeric()).map(|f| format!("fields.{}", f.name)).collect())
                .unwrap_or_default(),
            _ => describe::effect(e.kind())
                .iter()
                .filter(|f| describe::automatable(e.kind(), f.name).is_some())
                .map(|f| f.name.to_string())
                .collect(),
        };
        for name in names {
            if driven.effects.contains_key(&(place.index, format!("{lane_key}{name}"))) {
                continue;
            }
            let param = format!("effects.{reference}.{name}");
            if let Ok(t) = target(owner, &param) {
                out.push(LaneTarget {
                    label: lane_label(owner, &t.kind, &t.field, devices).0,
                    param,
                });
            }
        }
    }
    out
}

/// A channel's effects, lanes and what could still be automated, and a
/// MIDI track's Synth. `samples` are the project's samples, which a
/// wavetable may name, under `directory`.
/// What a channel shows: its effects, its lanes, the parameters it could
/// have a lane on, a track's Synth and a track's instrument of the person's
/// own.
type Channel = (Vec<EffectView>, Vec<LaneView>, Vec<LaneTarget>, Option<SynthView>, Option<EffectView>);

fn channel(owner: Owner, node: Option<&Node>, tracks: &[String], sends: &[String], samples: &Project, directory: &Path) -> Channel {
    let (effect_items, lane_items) = match node {
        Some(n) => (items(n, "effects"), items(n, "automation")),
        None => (&[][..], &[][..]),
    };
    let driven = Driven::new(owner, owner.automation(), lane_items);
    let synth = match owner {
        Owner::Track(t) => t.midi.as_ref().and_then(|m| m.synth()).map(|s| {
            let synth_items = node.and_then(|n| n.get("instrument")).and_then(|i| i.get("synth")).map(|n| items(n, "effects")).unwrap_or(&[]);
            synth_view(s, &driven, synth_items, samples, directory)
        }),
        _ => None,
    };
    let devices = devices_in(directory);
    let plugin = match owner {
        Owner::Track(t) => t.midi.as_ref().and_then(|m| m.device()).map(|d| plugin_view(d, &driven, &devices)),
        _ => None,
    };
    // A send's lane by the return's name, where it has one.
    let send_label = |param: &str, label: &mut String| {
        let to = param.strip_prefix("sends.").and_then(|r| r.strip_suffix(".gain_db"));
        if let Some(name) = to.and_then(|to| samples.returns.iter().find(|r| r.id == to)).and_then(|r| r.name.as_deref()) {
            *label = format!("Send {name}");
        }
    };
    let mut lanes = lanes(owner, owner.automation(), lane_items, &devices);
    lanes.iter_mut().for_each(|l| send_label(&l.param, &mut l.label));
    let mut targets = lane_targets(owner, sends, &driven, &devices);
    targets.iter_mut().for_each(|t| send_label(&t.param, &mut t.label));
    (effects(owner.effects(), effect_items, tracks, &driven, false, &devices), lanes, targets, synth, plugin)
}

/// A track's instrument of the person's own as its panel draws it, as a
/// device effect is drawn: titled as its manifest names it, a control for
/// each of its fields, whose lanes are the track's on
/// `instrument.fields.F`. It has no handle of its own: it is edited by its
/// track's (`Edit::PluginInstrumentSet`).
fn plugin_view(d: &aaw_model::Device, driven: &Driven, devices: &Devices) -> EffectView {
    let installed = devices.get(&d.name).filter(|x| x.instrument());
    let fields = match installed {
        Some(device) => device_fields(d, device, 0, "", driven, None)
            .into_iter()
            .map(|mut f| {
                f.lane = driven.instrument.get(&f.name).copied();
                f.param = f.param.map(|_| format!("instrument.{}", f.name));
                f
            })
            .collect(),
        None => Vec::new(),
    };
    EffectView {
        key: 0,
        kind: "device".into(),
        id: None,
        bypass: false,
        fields,
        bands: 0,
        name: Some(installed.map_or_else(|| d.name.clone(), |x| x.manifest.name.clone())),
        effects: Vec::new(),
        note: match (devices.get(&d.name), installed) {
            (None, _) => Some(format!("{} is not installed under the project's or the workspace's devices/; the notes play nothing", d.name)),
            (Some(_), None) => Some(format!("{} is an effect, not an instrument; the notes play nothing", d.name)),
            _ => None,
        },
    }
}

/// A field of a synth as a control needs it. `path` is its path in the
/// patch and `value` what the patch holds there. `samples` are the
/// project's, which join the built-in tables as a `table`'s choices.
fn synth_field(synth: &aaw_model::Synth, f: &describe::Field, path: String, value: Option<&Value>, driven: &Driven, samples: &[String]) -> FieldView {
    let automatable = synth_param(synth, &path).is_ok();
    let mut choices: Vec<String> = f.choices.iter().map(|c| c.to_string()).collect();
    if f.name == "table" && path.starts_with("oscillators.") {
        choices.extend(samples.iter().cloned());
    }
    FieldView {
        label: f.label.to_string(),
        kind: match f.kind {
            Kind::Number => FieldKind::Number,
            Kind::Integer => FieldKind::Integer,
            Kind::Choice => FieldKind::Choice,
            Kind::Flag => FieldKind::Flag,
            Kind::Beats => FieldKind::Beats,
            Kind::Track => FieldKind::Track,
        },
        value: field_value(value),
        min: f.min,
        max: f.max,
        unit: f.unit.to_string(),
        log: f.log,
        choices,
        optional: f.default == Initial::Absent,
        initial: initial(if f.default == Initial::Required || f.default == Initial::Absent { f.suggested } else { f.default }),
        live: !f.structural,
        param: automatable.then(|| format!("instrument.{path}")),
        lane: driven.instrument.get(&path).copied(),
        band: None,
        name: path,
    }
}

/// The cycle a wavetable oscillator reads, at 64 points, for its drawing:
/// a built-in table's, or a sample's file read as one cycle.
fn table_cycle(o: &aaw_model::Oscillator, p: &Project, directory: &Path) -> Vec<f64> {
    use aaw_dsp::wavetable::Wavetable;
    if o.wave != aaw_model::Wave::Wavetable {
        return Vec::new();
    }
    if let Some(t) = Wavetable::builtin(&o.table) {
        return t.cycle(64);
    }
    let Some(asset) = p.samples.get(&o.table) else { return Vec::new() };
    match aaw_engine::sndfile::read(&directory.join(&asset.path)) {
        Ok(audio) => Wavetable::from_cycle(&o.table, &audio.data, audio.channels).map_or_else(|_| Vec::new(), |t| t.cycle(64)),
        Err(_) => Vec::new(),
    }
}

/// A track's Synth, every part's fields drawn from the model's description.
/// `effect_items` are the tree's items of the patch's effects, for their
/// handles.
fn synth_view(synth: &aaw_model::Synth, driven: &Driven, effect_items: &[Item], p: &Project, directory: &Path) -> SynthView {
    let dump = synth.dump(false);
    let samples: Vec<String> = p.samples.keys().cloned().collect();
    let own = |table: &'static [describe::Field], prefix: &str, holder: Option<&Value>| -> Vec<FieldView> {
        table
            .iter()
            .map(|f| {
                let path = if prefix.is_empty() { f.name.to_string() } else { format!("{prefix}.{}", f.name) };
                synth_field(synth, f, path, holder.and_then(|h| h.get(f.name)), driven, &samples)
            })
            .collect()
    };
    let groups = |table: &'static [describe::Field], part: &str| -> Vec<SynthGroup> {
        match dump.get(part) {
            Some(Value::Dict(d)) => d
                .iter()
                .filter_map(|(k, v)| k.as_str().map(|id| (id.to_string(), v)))
                .map(|(id, v)| SynthGroup {
                    fields: own(table, &format!("{part}.{id}"), Some(v)),
                    cycle: if part == "oscillators" { synth.oscillators.get(&id).map_or_else(Vec::new, |o| table_cycle(o, p, directory)) } else { Vec::new() },
                    name: id,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    SynthView {
        patch: synth.patch.clone(),
        fields: own(describe::SYNTH, "", Some(&dump)),
        oscillators: groups(describe::OSCILLATOR, "oscillators"),
        filter: own(describe::SYNTH_FILTER, "filter", dump.get("filter")),
        envelopes: groups(describe::ENVELOPE, "envelopes"),
        lfos: groups(describe::LFO, "lfos"),
        macros: synth
            .macros
            .iter()
            .map(|(name, value)| {
                let f = describe::Field {
                    name: "macro",
                    label: "",
                    ..describe::MACRO
                };
                let mut field = synth_field(synth, &f, format!("macros.{name}"), Some(&Value::Float(*value)), driven, &samples);
                field.label = name.clone();
                field
            })
            .collect(),
        effects: effects(&synth.effects, effect_items, &[], driven, true, &Devices::new()),
        modulation: synth
            .modulation
            .iter()
            .map(|m| ModulationView {
                source: m.source.clone(),
                target: m.target.clone(),
                amount: m.amount,
                unit: aaw_model::rules::mod_target(synth, &m.target).map_or(String::new(), |t| t.unit().to_string()),
                field: mod_field(&m.target),
            })
            .collect(),
    }
}

/// An input in a few words, a track or a group by what the app calls it.
fn input_label(p: &Project, input: &aaw_model::Input) -> String {
    match input {
        aaw_model::Input::Track(id) => format!("track {}", p.track(id).and_then(|t| t.name.as_deref()).unwrap_or(id)),
        aaw_model::Input::Group(id) => format!("group {}", p.group(id).and_then(|g| g.name.as_deref()).unwrap_or(id)),
        other => other.label(),
    }
}

/// The tracks that may key a compressor of `owner`: every other track.
fn keys(p: &Project, owner: Option<&str>) -> Vec<String> {
    p.tracks.iter().map(|t| t.id.clone()).filter(|id| Some(id.as_str()) != owner).collect()
}

fn items<'a>(node: &'a Node, key: &str) -> &'a [Item] {
    node.get(key).map(Node::items).unwrap_or(&[])
}

fn handle(items: &[Item], index: usize) -> u64 {
    items.get(index).map_or(0, |i| i.handle)
}

/// A sample's root note as a MIDI number.
pub fn root(p: &Project, sample: &str) -> Option<i32> {
    let note = p.samples.get(sample)?.root_note.as_deref().filter(|n| !n.is_empty())?;
    midi(note).ok().map(|n| n as i32)
}

/// The pad a MIDI track's sampler plays as the Sampler device: Some(None)
/// for an empty sampler, Some(the pad) for one pad on every note at its
/// pitch, and None for a sampler of several pads or no sampler at all.
pub fn device(track: &aaw_model::Track) -> Option<Option<(&str, &aaw_model::Pad)>> {
    let s = track.midi.as_ref()?.sampler()?;
    if s.drum_rack {
        return None;
    }
    if s.pads.is_empty() && s.map.is_empty() {
        return Some(None);
    }
    let (name, pad) = s.pads.iter().next().filter(|_| s.pads.len() == 1)?;
    match &s.map[..] {
        [m] if m.low == 0 && m.high == 127 && m.pitched && &m.pad == name => Some(Some((name, pad))),
        _ => None,
    }
}

/// The sample a track's Sampler device plays, when it has one.
pub fn device_sample(track: &aaw_model::Track) -> Option<&str> {
    device(track).flatten().map(|(_, pad)| pad.sample.as_str())
}

/// A pad's field as the song holds it.
fn pad_value(pad: &aaw_model::Pad, name: &str) -> Option<Value> {
    Some(match name {
        "mode" => Value::str(pad.mode.as_str()),
        "gain_db" => Value::Float(pad.gain_db),
        "pan" => Value::Float(pad.pan),
        "transpose" => Value::Float(pad.transpose),
        "start_seconds" => Value::Float(pad.start_seconds),
        "end_seconds" => Value::Float(pad.end_seconds?),
        "attack_ms" => Value::Float(pad.attack_ms),
        "release_ms" => Value::Float(pad.release_ms),
        "reverse" => Value::Bool(pad.reverse),
        _ => return None,
    })
}

/// A track's Sampler device, with its file at `seconds` long and `file` its
/// identity, when the file can be read.
fn sampler(p: &Project, track: &aaw_model::Track, file: Option<(u64, f64)>) -> Option<SamplerView> {
    let loaded = device(track)?;
    let Some((name, pad)) = loaded else {
        return Some(SamplerView {
            pad: None,
            sample: None,
            path: String::new(),
            fields: Vec::new(),
            root: None,
            root_text: String::new(),
            file: 0,
            seconds: 0.0,
            start_seconds: 0.0,
            end_seconds: 0.0,
        });
    };
    Some(pad_view(p, name, pad, file))
}

/// A track's sampler as a Drum Rack, when it is not the Sampler device:
/// each key a pad, with `file` finding each pad's sample.
fn drum_rack(p: &Project, track: &aaw_model::Track, file: &mut impl FnMut(&str) -> Option<(u64, f64)>) -> Option<DrumRackView> {
    let s = track.midi.as_ref()?.sampler()?;
    if device(track).is_some() {
        return None;
    }
    let mut keys = Vec::new();
    let view = |name: &str, note: Option<i32>, pitched: bool, file: &mut dyn FnMut(&str) -> Option<(u64, f64)>| {
        let pad = &s.pads[name];
        DrumKeyView {
            note,
            pitched,
            pad: pad_view(p, name, pad, file(&pad.sample)),
            gain_db: pad.gain_db,
            pan: pad.pan,
            mute: pad.mute,
            solo: pad.solo,
            sounds: s.sounds(name),
            choke_group: pad.choke_group.clone(),
            mono: pad.mono,
            source_bpm: pad.source_bpm,
            stretch: pad.stretch.as_str().to_string(),
        }
    };
    for note in 0..128i64 {
        let Some(entry) = s.entry(note).filter(|e| s.pads.contains_key(&e.pad)) else { continue };
        keys.push(view(&entry.pad, Some(note as i32), entry.pitched, &mut *file));
    }
    for name in s.pads.keys().filter(|n| !s.map.iter().any(|m| &m.pad == *n)) {
        keys.push(view(name, None, false, &mut *file));
    }
    Some(DrumRackView { keys, soloed: s.pads.values().any(|p| p.solo) })
}

/// A pad as the Sampler's panel draws it, with its file at `seconds` long
/// and `file` its identity, when the file can be read.
fn pad_view(p: &Project, name: &str, pad: &aaw_model::Pad, file: Option<(u64, f64)>) -> SamplerView {
    let (identity, seconds) = file.unwrap_or((0, 0.0));
    let fields = describe::PAD
        .iter()
        .map(|f| {
            let value = pad_value(pad, f.name);
            FieldView {
                name: f.name.to_string(),
                label: f.label.to_string(),
                kind: match f.kind {
                    Kind::Number => FieldKind::Number,
                    Kind::Choice => FieldKind::Choice,
                    Kind::Flag => FieldKind::Flag,
                    Kind::Integer => FieldKind::Integer,
                    Kind::Beats => FieldKind::Beats,
                    Kind::Track => FieldKind::Track,
                },
                value: field_value(value.as_ref()),
                min: f.min,
                // The start and the end go as far as the file does.
                max: if f.max > 0.0 { f.max } else { seconds },
                unit: f.unit.to_string(),
                log: f.log,
                choices: f.choices.iter().map(|c| c.to_string()).collect(),
                optional: f.default == Initial::Absent,
                initial: initial(if f.default == Initial::Absent { Initial::Number(seconds) } else { f.default }),
                live: !f.structural,
                param: None,
                lane: None,
                band: None,
            }
        })
        .collect();
    let root_text = p.samples.get(&pad.sample).and_then(|s| s.root_note.clone()).unwrap_or_default();
    SamplerView {
        pad: Some(name.to_string()),
        sample: Some(pad.sample.clone()),
        path: p.samples.get(&pad.sample).map(|s| s.path.clone()).unwrap_or_default(),
        fields,
        root: root(p, &pad.sample),
        root_text,
        file: identity,
        seconds,
        start_seconds: pad.start_seconds,
        end_seconds: match pad.end_seconds {
            Some(end) if identity == 0 => end,
            Some(end) => end.min(seconds),
            None => seconds,
        },
    }
}

/// Seconds of an audio clip's file that go by in a beat of the song. A clip
/// with a tempo of its own follows the song's, so a beat of the song is a beat
/// of its file.
pub fn seconds_per_beat(clip: &AudioClip, map: &TempoMap) -> f64 {
    clip.seconds_per_beat_at_start(map)
}

/// How long an audio clip sounds after it leaves, in beats: its fade out, as
/// far as its file goes. `file` is the file's length in seconds, when known.
pub fn tail_beats(clip: &AudioClip, map: &TempoMap, file: Option<f64>) -> f64 {
    clip.tail_beats(map, file)
}

/// The arrangement of a revision of the song in `directory`.
pub fn arrangement(doc: &Doc, revision: u64, files: &Files, directory: &Path) -> Arrangement {
    let p = &doc.project;
    let tempo_map = p.tempo_map();
    let tree = doc.tree();
    let float = |x: num_rational::BigRational| x.to_f64().unwrap_or(0.0);
    let track_items = items(&tree, "tracks");
    // Each file once, however many clips play it.
    let mut used: Vec<FileView> = Vec::new();
    let mut file = |sample: &str| -> Option<(u64, f64)> {
        let view = files.of(directory, p.samples.get(sample)?)?;
        let found = (view.identity, view.seconds);
        if used.iter().all(|f| f.identity != view.identity) {
            used.push(view);
        }
        Some(found)
    };
    let tracks: Vec<TrackView> = p
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let node = track_items.get(i).map(|item| &item.node);
            let clip_items = node.map(|n| items(n, "clips")).unwrap_or(&[]);
            let audio_items = node.map(|n| items(n, "audio")).unwrap_or(&[]);
            let sends: Vec<String> = t.sends.iter().map(|s| s.to.clone()).collect();
            let (effects, lanes, lane_targets, synth, plugin) = channel(Owner::Track(t), node, &keys(p, Some(&t.id)), &sends, p, directory);
            TrackView {
                key: handle(track_items, i),
                id: t.id.clone(),
                name: t.name.clone().unwrap_or_else(|| t.id.clone()),
                color: t.color.clone(),
                shown_color: p.track_color(i).to_string(),
                gain_db: t.gain_db,
                pan: t.pan,
                mute: t.mute,
                solo: t.solo,
                effects,
                sends: t
                    .sends
                    .iter()
                    .map(|s| SendView {
                        to: s.to.clone(),
                        gain_db: s.gain_db,
                    })
                    .collect(),
                lanes,
                lane_targets,
                pads: t
                    .sound_pads()
                    .iter()
                    .map(|(name, pad)| PadView {
                        name: name.clone(),
                        sample: pad.sample.clone(),
                        gain_db: pad.gain_db,
                        gate: pad.mode == aaw_model::PadMode::Gate,
                        root: root(p, &pad.sample),
                    })
                    .collect(),
                midi: t.midi.is_some(),
                midi_effects: midi_effects(t.midi.as_ref(), node.map(|n| items(n, "midi_effects")).unwrap_or(&[]), &devices_in(directory)),
                instrument: t.midi.as_ref().and_then(|m| m.instrument.as_ref()).map(|i| i.kind().to_string()),
                sampler: sampler(p, t, device_sample(t).and_then(&mut file)),
                drum_rack: drum_rack(p, t, &mut file),
                synth,
                plugin,
                map: t
                    .midi
                    .as_ref()
                    .and_then(|m| m.sampler())
                    .map(|s| &s.map[..])
                    .unwrap_or(&[])
                    .iter()
                    .map(|m| NoteMapView {
                        low: m.low as i32,
                        high: m.high as i32,
                        pad: m.pad.clone(),
                        pitched: m.pitched,
                    })
                    .collect(),
                note_clips: t
                    .midi
                    .iter()
                    .flat_map(|m| &m.clips)
                    .enumerate()
                    .map(|(j, c)| {
                        let key = handle(clip_items, j);
                        let note_items = clip_items.get(j).map(|item| items(&item.node, "notes")).unwrap_or(&[]);
                        NoteClipView {
                            key,
                            reference: aaw_host::tree::handle_text(key),
                            id: c.id.clone(),
                            at: float(c.at_exact()),
                            length_beats: float(c.length_exact()),
                            loop_beats: c.loop_exact().map(&float),
                            loop_offset_beats: float(c.offset_exact()),
                            notes: c
                                .notes
                                .iter()
                                .enumerate()
                                .map(|(k, n)| NoteView {
                                    key: handle(note_items, k),
                                    id: n.id.clone(),
                                    pitch: n.pitch as i32,
                                    at: float(n.at_exact()),
                                    duration: float(n.duration_exact()),
                                    velocity: n.velocity.clamp(0, 127) as u32,
                                    at_text: n.at.text(),
                                    duration_text: n.duration.text(),
                                })
                                .collect(),
                            active: c.active,
                            color: c.color.clone(),
                            shown_color: c.color.clone().unwrap_or_else(|| p.track_color(i).to_string()),
                        }
                    })
                    .collect(),
                audio: t
                    .audio
                    .iter()
                    .enumerate()
                    .map(|(j, c)| {
                        let key = handle(audio_items, j);
                        let per_beat = seconds_per_beat(c, &tempo_map);
                        let (identity, seconds) = file(&c.sample).unwrap_or((0, 0.0));
                        // A file that cannot be read has no length to end on.
                        let end = c.source_end_seconds.map_or(seconds, |end| if identity == 0 { end } else { end.min(seconds) });
                        AudioClipView {
                            key,
                            reference: aaw_host::tree::handle_text(key),
                            sample: c.sample.clone(),
                            at: float(c.at_exact()),
                            lead_beats: c.lead_beats(&tempo_map),
                            length_beats: c.length_exact().map_or_else(|| c.beats_for_file(&tempo_map, end - c.source_start_seconds).max(0.0), &float),
                            loop_beats: c.loop_exact().map(&float),
                            loop_offset_beats: float(c.offset_exact()),
                            tail_beats: tail_beats(c, &tempo_map, (identity != 0).then_some(seconds)),
                            source_start_seconds: c.source_start_seconds,
                            source_end_seconds: end,
                            seconds_per_beat: per_beat,
                            gain_db: c.gain_db,
                            fade_in_ms: c.fade_in_ms,
                            fade_out_ms: c.fade_out_ms,
                            fade_curve: c.fade_curve.as_str().to_string(),
                            source_bpm: c.source_bpm,
                            stretch: c.stretch.as_str().to_string(),
                            transpose: c.transpose,
                            file: identity,
                            active: c.active,
                            color: c.color.clone(),
                            shown_color: c.color.clone().unwrap_or_else(|| p.track_color(i).to_string()),
                            warp: c.warp_map().map_or_else(Vec::new, |w| {
                                w.points().iter().map(|(b, s)| WarpMarkerView { beat: float(b.clone()), seconds: *s }).collect()
                            }),
                        }
                    })
                    .collect(),
                group: t.group.as_deref().and_then(|g| p.groups.iter().position(|x| x.id == g)).map(|i| handle(items(&tree, "groups"), i)),
                input: t.input.as_ref().map(|input| match input {
                    aaw_model::Input::Device { device, channels } => crate::edits::InputChoice::Device {
                        name: (device != "default").then(|| device.clone()),
                        channels: channels.iter().map(|c| *c as u32).collect(),
                    },
                    aaw_model::Input::Track(id) => crate::edits::InputChoice::Track {
                        key: p.tracks.iter().position(|x| &x.id == id).map_or(0, |i| handle(track_items, i)),
                    },
                    aaw_model::Input::Group(id) => crate::edits::InputChoice::Group {
                        key: p.groups.iter().position(|x| &x.id == id).map_or(0, |i| handle(items(&tree, "groups"), i)),
                    },
                    aaw_model::Input::Master => crate::edits::InputChoice::Master,
                }),
                input_label: t.input.as_ref().map(|i| input_label(p, i)),
                frozen: t.frozen.is_some(),
            }
        })
        .collect();
    let group_items = items(&tree, "groups");
    let groups = p
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let node = group_items.get(i).map(|item| &item.node);
            let sends: Vec<String> = g.sends.iter().map(|s| s.to.clone()).collect();
            let (effects, lanes, lane_targets, _, _) = channel(Owner::Group(g), node, &keys(p, None), &sends, p, directory);
            GroupView {
                key: handle(group_items, i),
                id: g.id.clone(),
                name: g.name.clone().unwrap_or_else(|| g.id.clone()),
                color: g.color.clone(),
                shown_color: p.group_color(i).to_string(),
                gain_db: g.gain_db,
                pan: g.pan,
                mute: g.mute,
                solo: g.solo,
                effects,
                sends: g
                    .sends
                    .iter()
                    .map(|s| SendView {
                        to: s.to.clone(),
                        gain_db: s.gain_db,
                    })
                    .collect(),
                lanes,
                lane_targets,
                tracks: tracks.iter().filter(|t| t.group == Some(handle(group_items, i))).map(|t| t.key).collect(),
                groups: p.groups.iter().enumerate().filter(|(_, c)| c.group.as_deref() == Some(&g.id)).map(|(j, _)| handle(group_items, j)).collect(),
                group: g.group.as_deref().and_then(|parent| p.groups.iter().position(|x| x.id == parent)).map(|j| handle(group_items, j)),
            }
        })
        .collect();
    let return_items = items(&tree, "returns");
    let returns = p
        .returns
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let node = return_items.get(i).map(|item| &item.node);
            let (effects, lanes, lane_targets, _, _) = channel(Owner::Return(r), node, &keys(p, None), &[], p, directory);
            ReturnView {
                key: handle(return_items, i),
                id: r.id.clone(),
                name: r.name.clone().unwrap_or_else(|| r.id.clone()),
                color: r.color.clone(),
                gain_db: r.gain_db,
                pan: r.pan,
                mute: r.mute,
                group: r.group.as_deref().and_then(|g| p.groups.iter().position(|x| x.id == g)).map(|i| handle(items(&tree, "groups"), i)),
                effects,
                lanes,
                lane_targets,
            }
        })
        .collect();
    let section_items = items(&tree, "sections");
    let sections = p
        .sections
        .iter()
        .enumerate()
        .map(|(i, s)| SectionView {
            key: handle(section_items, i),
            id: s.id.clone(),
            at: float(s.at_exact()),
            length_beats: float(s.length_exact()),
        })
        .collect();
    let marker_items = items(&tree, "markers");
    let mut markers: Vec<MarkerView> = p
        .markers
        .iter()
        .enumerate()
        .map(|(i, m)| MarkerView {
            key: handle(marker_items, i),
            id: m.id.clone(),
            at: float(m.at_exact()),
            text: m.text.clone(),
        })
        .collect();
    // A song edited as a file may list them in any order.
    markers.sort_by(|a, b| a.at.total_cmp(&b.at));
    // A master compressor cannot be keyed.
    let (master_effects, master_lanes, master_targets, _, _) = channel(Owner::Master(&p.master), tree.get("master"), &[], &[], p, directory);
    Arrangement {
        revision,
        project_sha256: doc.sha.clone(),
        title: p.session.title.clone(),
        tempo: tempo_map.opening(),
        tempo_steps: tempo_map.steps().iter().map(|s| TempoStepView { beat: s.beat_f64(), seconds: s.seconds_f64(), bpm: s.bpm }).collect(),
        time_signature: p.session.meter().text(),
        bar_beats: p.session.meter().bar_f64(),
        beat_unit: p.session.meter().beat_f64(),
        length_beats: float(p.session.length_exact()),
        sample_rate: p.session.sample_rate as u32,
        tracks,
        groups,
        returns,
        master: MasterView {
            gain_db: p.session.master_gain_db,
            effects: master_effects,
            lanes: master_lanes,
            lane_targets: master_targets,
        },
        sections,
        markers,
        files: used,
        samples: p
            .samples
            .iter()
            .map(|(id, s)| SampleView { id: id.clone(), path: s.path.clone(), root_note: s.root_note.clone() })
            .collect(),
    }
}

fn same(a: Option<&Node>, b: Option<&Node>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => py_eq(&a.value(), &b.value()),
        (None, None) => true,
        _ => false,
    }
}

/// A map node without one of its keys.
fn without(node: &Node, key: &str) -> Node {
    let mut n = node.clone();
    if let Some(m) = n.map_mut() {
        m.shift_remove(key);
    }
    n
}

/// Compares two lists by handle. `changed` decides for items in both.
fn list_delta(part: Part, old: &[Item], new: &[Item], changed: impl Fn(&Item, &Item) -> bool, out: &mut Vec<Touch>) {
    let before: HashMap<u64, (usize, &Item)> = old.iter().enumerate().map(|(i, item)| (item.handle, (i, item))).collect();
    let after: HashSet<u64> = new.iter().map(|i| i.handle).collect();
    for (i, item) in new.iter().enumerate() {
        let delta = match before.get(&item.handle) {
            None => Delta::Added,
            Some((j, o)) if *j != i || changed(o, item) => Delta::Changed,
            Some(_) => continue,
        };
        out.push(Touch {
            part,
            key: item.handle,
            delta,
        });
    }
    for item in old.iter().filter(|i| !after.contains(&i.handle)) {
        out.push(Touch {
            part,
            key: item.handle,
            delta: Delta::Removed,
        });
    }
}

/// Every clip by handle, note clips and audio clips alike, with the handle
/// of its track.
fn clips(tree: &Node) -> Vec<(u64, &Item)> {
    items(tree, "tracks")
        .iter()
        .flat_map(|t| items(&t.node, "clips").iter().chain(items(&t.node, "audio")).map(move |c| (t.handle, c)))
        .collect()
}

/// The objects that differ between two revisions, for highlighting. A track's
/// clips count separately from the track.
pub fn touched(old: &Doc, new: &Doc) -> Vec<Touch> {
    let (a, b) = (old.tree(), new.tree());
    let mut out = Vec::new();
    let whole = |part: Part| Touch {
        part,
        key: 0,
        delta: Delta::Changed,
    };
    let session = |t: &Node| t.get("session").map(|s| without(s, "master_gain_db"));
    if !same(session(&a).as_ref(), session(&b).as_ref()) {
        out.push(whole(Part::Session));
    }
    let master_gain = |t: &'_ Node| t.get("session").and_then(|s| s.get("master_gain_db")).cloned();
    if !same(a.get("master"), b.get("master")) || !same(master_gain(&a).as_ref(), master_gain(&b).as_ref()) {
        out.push(whole(Part::Master));
    }
    let differs = |o: &Item, n: &Item| !same(Some(&o.node), Some(&n.node));
    list_delta(
        Part::Track,
        items(&a, "tracks"),
        items(&b, "tracks"),
        |o, n| {
            let rest = |node: &Node| without(&without(node, "clips"), "audio");
            !same(Some(&rest(&o.node)), Some(&rest(&n.node)))
        },
        &mut out,
    );

    let (old_clips, new_clips) = (clips(&a), clips(&b));
    let before: HashMap<u64, (u64, &Item)> = old_clips.iter().map(|(track, c)| (c.handle, (*track, *c))).collect();
    let after: HashSet<u64> = new_clips.iter().map(|(_, c)| c.handle).collect();
    for (track, clip) in &new_clips {
        let delta = match before.get(&clip.handle) {
            None => Delta::Added,
            Some((old_track, o)) => {
                if old_track != track || differs(o, clip) {
                    Delta::Changed
                } else {
                    continue;
                }
            }
        };
        out.push(Touch {
            part: Part::Clip,
            key: clip.handle,
            delta,
        });
    }
    for (_, clip) in old_clips.iter().filter(|(_, c)| !after.contains(&c.handle)) {
        out.push(Touch {
            part: Part::Clip,
            key: clip.handle,
            delta: Delta::Removed,
        });
    }

    list_delta(Part::Group, items(&a, "groups"), items(&b, "groups"), differs, &mut out);
    list_delta(Part::Return, items(&a, "returns"), items(&b, "returns"), differs, &mut out);
    list_delta(Part::Section, items(&a, "sections"), items(&b, "sections"), differs, &mut out);
    // A marker is touched when it is new, moved or reworded, not when another
    // lands before it in the list.
    let (old_markers, new_markers) = (items(&a, "markers"), items(&b, "markers"));
    for m in new_markers {
        let delta = match old_markers.iter().find(|o| o.handle == m.handle) {
            None => Delta::Added,
            Some(o) if differs(o, m) => Delta::Changed,
            Some(_) => continue,
        };
        out.push(Touch { part: Part::Marker, key: m.handle, delta });
    }
    for o in old_markers.iter().filter(|o| !new_markers.iter().any(|m| m.handle == o.handle)) {
        out.push(Touch { part: Part::Marker, key: o.handle, delta: Delta::Removed });
    }
    out
}
