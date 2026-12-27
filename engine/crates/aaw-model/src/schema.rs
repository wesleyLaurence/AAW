//! Schema v1 types, validated as pydantic validated the Python model's and
//! dumped as its `model_dump(mode="json")` dumped them, in full or in the saved
//! form without defaults.

use crate::beat::{beat as exact_beat, Beat};
pub use crate::warp::WarpMarker;
use crate::rules;
use crate::validate::{self as v, Bounds, Ctx, Fields, Loc};
use crate::value::{Dict, Key, Value};
use indexmap::IndexMap;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};
use regex::Regex;
use std::sync::LazyLock;

pub const ID: &str = "^[a-zA-Z][a-zA-Z0-9_-]*$";
const SHA256: &str = "^[0-9a-f]{64}$";
static ID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(ID).expect("id pattern"));
static SHA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(SHA256).expect("sha pattern"));
/// A custom device's slug, the name of its folder: `tilt`, `phaser-chop`.
pub const DEVICE_SLUG: &str = "^[a-z0-9][a-z0-9-]*$";
/// A custom device's field name, as its manifest declares it: `gain_db`.
pub const DEVICE_FIELD: &str = "^[a-z][a-z0-9_]*$";
static DEVICE_SLUG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(DEVICE_SLUG).expect("slug pattern"));
static DEVICE_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(DEVICE_FIELD).expect("field pattern"));

/// Whether `s` is a custom device's slug.
pub fn valid_device_slug(s: &str) -> bool {
    DEVICE_SLUG_RE.is_match(s)
}

/// Whether `s` is a custom device's field name.
pub fn valid_device_field(s: &str) -> bool {
    DEVICE_FIELD_RE.is_match(s)
}

// ---------------------------------------------------------------------------
// Dumps

/// Builds one model's dump. The saved form (`exclude_none=True,
/// exclude_defaults=True`) leaves out None and fields equal to their default.
pub(crate) struct Out {
    saved: bool,
    dict: Dict,
}

impl Out {
    pub(crate) fn new(saved: bool) -> Out {
        Out {
            saved,
            dict: Dict::new(),
        }
    }

    fn put(&mut self, key: &str, value: Value) {
        self.dict.insert(Key::str(key), value);
    }

    /// A field without a default.
    fn req(&mut self, key: &str, value: Value) {
        self.put(key, value);
    }

    fn float(&mut self, key: &str, value: f64, default: f64) {
        if !(self.saved && value == default) {
            self.put(key, Value::Float(value));
        }
    }

    fn int(&mut self, key: &str, value: i64, default: i64) {
        if !(self.saved && value == default) {
            self.put(key, Value::int(value));
        }
    }

    fn bool(&mut self, key: &str, value: bool, default: bool) {
        if !(self.saved && value == default) {
            self.put(key, Value::Bool(value));
        }
    }

    fn str(&mut self, key: &str, value: &str, default: &str) {
        if !(self.saved && value == default) {
            self.put(key, Value::str(value));
        }
    }

    fn beat(&mut self, key: &str, value: &Beat, default: &Beat) {
        if !(self.saved && value.py_eq(default)) {
            self.put(key, value.to_value());
        }
    }

    /// A field defaulting to None.
    fn opt(&mut self, key: &str, value: Option<Value>) {
        match value {
            Some(x) => self.put(key, x),
            None if !self.saved => self.put(key, Value::None),
            None => {}
        }
    }

    /// A collection defaulting to empty.
    fn coll(&mut self, key: &str, value: Value) {
        let empty = match &value {
            Value::List(l) => l.is_empty(),
            Value::Dict(d) => d.is_empty(),
            _ => false,
        };
        if !(self.saved && empty) {
            self.put(key, value);
        }
    }

    pub(crate) fn done(self) -> Value {
        Value::Dict(self.dict)
    }
}

fn list<T>(items: &[T], saved: bool, f: impl Fn(&T, bool) -> Value) -> Value {
    Value::List(items.iter().map(|x| f(x, saved)).collect())
}

fn str_map<T>(items: &IndexMap<String, T>, saved: bool, f: impl Fn(&T, bool) -> Value) -> Value {
    Value::Dict(
        items
            .iter()
            .map(|(k, x)| (Key::str(k), f(x, saved)))
            .collect(),
    )
}

fn opt_str(s: &Option<String>) -> Option<Value> {
    s.as_deref().map(Value::str)
}

// ---------------------------------------------------------------------------
// Helpers shared by field validators

/// A beat field with the `beat()` after-validator.
pub(crate) fn beat_field(ctx: &mut Ctx, x: &Value) -> Option<Beat> {
    let b = v::beat(ctx, x)?;
    match exact_beat(&b) {
        Ok(_) => Some(b),
        Err(msg) => {
            ctx.value_error(msg);
            None
        }
    }
}

/// A beat field that may be negative.
fn signed_beat_field(ctx: &mut Ctx, x: &Value) -> Option<Beat> {
    let b = v::beat(ctx, x)?;
    match crate::beat::signed_beat(&b) {
        Ok(_) => Some(b),
        Err(msg) => {
            ctx.value_error(msg);
            None
        }
    }
}

pub(crate) fn note_field(ctx: &mut Ctx, x: &Value) -> Option<String> {
    let s = v::string(ctx, x)?;
    match rules::midi(&s) {
        Ok(_) => Some(s),
        Err(msg) => {
            ctx.value_error(msg);
            None
        }
    }
}

fn id_field(ctx: &mut Ctx, x: &Value) -> Option<String> {
    v::pattern(ctx, x, &ID_RE, ID)
}

fn opt_id(ctx: &mut Ctx, x: &Value) -> Option<Option<String>> {
    v::optional(ctx, x, id_field)
}

/// The longest name a track, a group or a return takes.
pub const MAX_NAME: usize = 64;

/// A track's, a group's or a return's name: any one line of text up to
/// MAX_NAME characters, with something besides spaces and none at its ends.
fn opt_name(ctx: &mut Ctx, x: &Value) -> Option<Option<String>> {
    v::optional(ctx, x, |c, x| {
        // A name of digits alone, as "808", reaches the song as a number
        // from `daw set` and from YAML written by hand.
        let s = match x {
            Value::Int(n) => n.to_string(),
            _ => v::string(c, x)?,
        };
        let problem = if s.trim().is_empty() {
            Some("A name needs a character besides spaces".to_string())
        } else if s.chars().count() > MAX_NAME {
            Some(format!("A name is at most {MAX_NAME} characters"))
        } else if s.chars().any(char::is_control) {
            Some("A name is one line, without tabs or control characters".to_string())
        } else if s.trim() != s {
            Some("A name does not start or end with a space".to_string())
        } else {
            None
        };
        match problem {
            Some(p) => {
                c.value_error(p);
                None
            }
            None => Some(s),
        }
    })
}

/// The colors a track, a group, a return or a clip takes, by name, with
/// each one's RGB: in the order the app's grid of swatches shows them, two
/// rows of twelve, strong hues first and soft ones and neutrals after.
pub const COLORS: &[(&str, u32)] = &[
    ("red", 0xe5534b), ("coral", 0xe8704f), ("orange", 0xf0923a), ("amber", 0xe9b44c),
    ("yellow", 0xe3d35b), ("lime", 0x8ecf5d), ("green", 0x4fb86a), ("teal", 0x4fc9b0),
    ("cyan", 0x6fc1d9), ("blue", 0x54a8e8), ("violet", 0x8d86f0), ("orchid", 0xd67fd6),
    ("rose", 0xe86a8f), ("pink", 0xf2a5c0), ("peach", 0xf2b38f), ("sand", 0xd9c39a),
    ("olive", 0xa9b86a), ("mint", 0xa8e0b8), ("sky", 0xa6d4f2), ("lavender", 0xc3b8f2),
    ("brown", 0xa87a5a), ("slate", 0x7d8ca3), ("silver", 0xb8b8b8), ("white", 0xf2f2f2),
];

/// The colors a track or a group without one of its own takes, by its place
/// in the song: the first track the first, and on round.
pub const DEFAULT_COLORS: &[&str] = &["coral", "amber", "lime", "teal", "blue", "violet", "orchid", "rose", "olive", "cyan"];

/// The color a group without one of its own takes at `i` among the groups:
/// one of DEFAULT_COLORS counted from the last, so that the first group and
/// the first track differ.
pub fn default_group_color(i: usize) -> &'static str {
    let n = DEFAULT_COLORS.len();
    DEFAULT_COLORS[n - 1 - i % n]
}

/// The color of a track, a group, a return or a clip: one of COLORS by name.
fn opt_color(ctx: &mut Ctx, x: &Value) -> Option<Option<String>> {
    v::optional(ctx, x, |c, x| {
        let s = v::string(c, x)?;
        if COLORS.iter().any(|(name, _)| *name == s) {
            Some(s)
        } else {
            let names: Vec<&str> = COLORS.iter().map(|(name, _)| *name).collect();
            c.value_error(format!("No color {s:?}; the colors are {}", names.join(", ")));
            None
        }
    })
}

fn opt_string(ctx: &mut Ctx, x: &Value) -> Option<Option<String>> {
    v::optional(ctx, x, v::string)
}

pub(crate) fn exact(b: &Beat) -> BigRational {
    exact_beat(b).expect("validated beat")
}

// ---------------------------------------------------------------------------
// Models

#[derive(Clone, Debug)]
pub struct Sample {
    pub path: String,
    pub sha256: Option<String>,
    pub source: Option<String>,
    /// The hash of `source` when the file at `path` was decoded from it.
    pub source_sha256: Option<String>,
    pub root_note: Option<String>,
}

impl Sample {
    const FIELDS: &'static [&'static str] = &["path", "sha256", "source", "source_sha256", "root_note"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Sample> {
        let f = Fields::of(ctx, x, "Sample", Self::FIELDS)?;
        let before = ctx.count();
        let path = f.req(ctx, "path", v::string);
        let sha256 = f.opt(ctx, "sha256", None, |c, x| {
            v::optional(c, x, |c, x| v::pattern(c, x, &SHA_RE, SHA256))
        });
        let source = f.opt(ctx, "source", None, opt_string);
        let source_sha256 = f.opt(ctx, "source_sha256", None, |c, x| {
            v::optional(c, x, |c, x| v::pattern(c, x, &SHA_RE, SHA256))
        });
        let root_note = f.opt(ctx, "root_note", None, |c, x| v::optional(c, x, note_field));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Sample {
            path: path?,
            sha256: sha256?,
            source: source?,
            source_sha256: source_sha256?,
            root_note: root_note?,
        })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("path", Value::str(&self.path));
        o.opt("sha256", opt_str(&self.sha256));
        o.opt("source", opt_str(&self.source));
        o.opt("source_sha256", opt_str(&self.source_sha256));
        o.opt("root_note", opt_str(&self.root_note));
        o.done()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadMode {
    OneShot,
    Gate,
}

impl PadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PadMode::OneShot => "one_shot",
            PadMode::Gate => "gate",
        }
    }
}

/// What a pad does with a sample whose tempo is not the session's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    /// Plays it faster or slower, and its pitch moves with its speed.
    Repitch,
    /// Stretches it in time and keeps its pitch.
    PreservePitch,
    /// As `PreservePitch`, and an audio clip's transpose keeps the formants
    /// of a voice where they are, so a voice moved up does not thin. Only an
    /// audio clip has it.
    PreserveFormants,
}

impl Stretch {
    pub fn as_str(self) -> &'static str {
        match self {
            Stretch::Repitch => "repitch",
            Stretch::PreservePitch => "preserve_pitch",
            Stretch::PreserveFormants => "preserve_formants",
        }
    }

    /// Whether it keeps time and pitch apart: a stretch that follows the
    /// tempo keeps the pitch, and a transpose keeps the length.
    pub fn keeps_pitch(self) -> bool {
        self != Stretch::Repitch
    }
}

/// The time stretcher a song's `preserve_pitch` pads are stretched with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stretcher {
    /// Signalsmith Stretch, built into the engine.
    Signalsmith,
    /// Rubber Band's finer engine, run as the installed `rubberband` program.
    Rubberband,
}

impl Stretcher {
    pub fn as_str(self) -> &'static str {
        match self {
            Stretcher::Signalsmith => "signalsmith",
            Stretcher::Rubberband => "rubberband",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pad {
    pub sample: String,
    pub mode: PadMode,
    pub gain_db: f64,
    pub pan: f64,
    pub transpose: f64,
    pub start_seconds: f64,
    pub end_seconds: Option<f64>,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub choke_group: Option<String>,
    pub reverse: bool,
    pub source_bpm: Option<f64>,
    pub stretch: Stretch,
    pub mono: bool,
    /// Whether the pad's notes play nothing.
    pub mute: bool,
    /// Whether the pad is soloed: when any pad of a sampler is, only those
    /// play.
    pub solo: bool,
}

impl Pad {
    const FIELDS: &'static [&'static str] = &[
        "sample", "mode", "gain_db", "pan", "transpose", "start_seconds", "end_seconds",
        "attack_ms", "release_ms", "choke_group", "reverse", "source_bpm", "stretch", "mono", "mute",
        "solo",
    ];

    pub(crate) fn validate(ctx: &mut Ctx, x: &Value) -> Option<Pad> {
        let f = Fields::of(ctx, x, "Pad", Self::FIELDS)?;
        let before = ctx.count();
        let sample = f.req(ctx, "sample", v::string);
        let mode = f.opt(ctx, "mode", PadMode::OneShot, |c, x| {
            v::literal_str(c, x, &["one_shot", "gate"]).map(|m| {
                if m == "gate" {
                    PadMode::Gate
                } else {
                    PadMode::OneShot
                }
            })
        });
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let pan = f.opt(ctx, "pan", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-1", "1")));
        let transpose = f.opt(ctx, "transpose", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-36", "36")));
        let start_seconds = f.opt(ctx, "start_seconds", 0.0, |c, x| v::float(c, x, Bounds::ge("0")));
        let end_seconds = f.opt(ctx, "end_seconds", None, |c, x| {
            v::optional(c, x, |c, x| v::float(c, x, Bounds::gt("0")))
        });
        let attack_ms = f.opt(ctx, "attack_ms", 0.3, |c, x| v::float(c, x, Bounds::ge_le("0", "10000")));
        let release_ms = f.opt(ctx, "release_ms", 8.0, |c, x| v::float(c, x, Bounds::ge_le("0", "10000")));
        let choke_group = f.opt(ctx, "choke_group", None, opt_string);
        let reverse = f.opt(ctx, "reverse", false, v::boolean);
        let source_bpm = f.opt(ctx, "source_bpm", None, |c, x| {
            v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "400")))
        });
        let stretch = f.opt(ctx, "stretch", Stretch::Repitch, |c, x| {
            v::literal_str(c, x, &["repitch", "preserve_pitch"]).map(|m| {
                if m == "preserve_pitch" {
                    Stretch::PreservePitch
                } else {
                    Stretch::Repitch
                }
            })
        });
        let mono = f.opt(ctx, "mono", false, v::boolean);
        let mute = f.opt(ctx, "mute", false, v::boolean);
        let solo = f.opt(ctx, "solo", false, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let pad = Pad {
            sample: sample?,
            mode: mode?,
            gain_db: gain_db?,
            pan: pan?,
            transpose: transpose?,
            start_seconds: start_seconds?,
            end_seconds: end_seconds?,
            attack_ms: attack_ms?,
            release_ms: release_ms?,
            choke_group: choke_group?,
            reverse: reverse?,
            source_bpm: source_bpm?,
            stretch: stretch?,
            mono: mono?,
            mute: mute?,
            solo: solo?,
        };
        if pad.end_seconds.is_some_and(|end| end <= pad.start_seconds) {
            ctx.value_error("end_seconds must exceed start_seconds");
            return None;
        }
        Some(pad)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("sample", Value::str(&self.sample));
        o.str("mode", self.mode.as_str(), "one_shot");
        o.float("gain_db", self.gain_db, 0.0);
        o.float("pan", self.pan, 0.0);
        o.float("transpose", self.transpose, 0.0);
        o.float("start_seconds", self.start_seconds, 0.0);
        o.opt("end_seconds", self.end_seconds.map(Value::Float));
        o.float("attack_ms", self.attack_ms, 0.3);
        o.float("release_ms", self.release_ms, 8.0);
        o.opt("choke_group", opt_str(&self.choke_group));
        o.bool("reverse", self.reverse, false);
        o.opt("source_bpm", self.source_bpm.map(Value::Float));
        o.str("stretch", self.stretch.as_str(), "repitch");
        o.bool("mono", self.mono, false);
        o.bool("mute", self.mute, false);
        o.bool("solo", self.solo, false);
        o.done()
    }
}

/// Python `str(Fraction)`.
pub fn fraction_str(x: &BigRational) -> String {
    if x.denom() == &1.into() {
        x.numer().to_string()
    } else {
        format!("{}/{}", x.numer(), x.denom())
    }
}

/// The shape of an audio clip's fades.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FadeCurve {
    /// A quarter of a sine: two such fades of unlike audio sum to a steady level.
    EqualPower,
    /// A straight line: two such fades of the same audio sum to a steady level.
    Linear,
}

impl FadeCurve {
    pub fn as_str(self) -> &'static str {
        match self {
            FadeCurve::EqualPower => "equal_power",
            FadeCurve::Linear => "linear",
        }
    }
}

/// Part of a sample file on a track's timeline.
#[derive(Clone, Debug)]
pub struct AudioClip {
    pub sample: String,
    /// The beat `source_start_seconds` plays on.
    pub at: Beat,
    pub source_start_seconds: f64,
    /// None plays to the end of the file.
    pub source_end_seconds: Option<f64>,
    /// How long before `at` the clip starts: a cut placed ahead of the beat, so
    /// the hit on the beat is whole. A clip that ends where another of its track
    /// begins leaves from where that one starts.
    pub lead_ms: f64,
    pub gain_db: f64,
    pub fade_in_ms: f64,
    /// The fade out follows where the clip leaves, so a clip that starts there
    /// fades in under it.
    pub fade_out_ms: f64,
    pub fade_curve: FadeCurve,
    pub source_bpm: Option<f64>,
    pub stretch: Stretch,
    /// Semitones the clip is moved by, a fraction a part of a semitone: with
    /// `repitch` it plays faster and is shorter, as a record sped up; with
    /// `preserve_pitch` or `preserve_formants` it keeps its length.
    pub transpose: f64,
    /// With it, the first `loop_beats` of the clip play again and again from
    /// the clip's start until `length_beats`, each repetition a copy of the
    /// clip with its own lead and fades, the last cut off where the clip ends.
    pub loop_beats: Option<Beat>,
    /// How far into its loop the clip starts: it plays from there to the
    /// loop's end, then the whole loop from each wrap. What a looped clip cut
    /// inside a repetition starts with. Only with `loop_beats`, and shorter.
    pub loop_offset_beats: Option<Beat>,
    /// How long a looped clip lasts on the timeline. Only with `loop_beats`.
    pub length_beats: Option<Beat>,
    /// False when the clip is deactivated: it stays where it is and plays
    /// nothing, as a deactivated clip in Ableton.
    pub active: bool,
    /// The clip's own color, one of COLORS; None takes its track's.
    pub color: Option<String>,
    /// Seconds of the file pinned to beats of the clip, counted from its
    /// start: the clip stretched between them. Its `source_start_seconds` is
    /// the second they give beat 0, kept so here.
    pub warp: Option<Vec<WarpMarker>>,
}

impl AudioClip {
    const FIELDS: &'static [&'static str] = &[
        "sample", "at", "source_start_seconds", "source_end_seconds", "lead_ms", "gain_db", "fade_in_ms",
        "fade_out_ms", "fade_curve", "source_bpm", "stretch", "transpose", "loop_beats", "loop_offset_beats",
        "length_beats", "active", "color", "warp",
    ];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<AudioClip> {
        let f = Fields::of(ctx, x, "AudioClip", Self::FIELDS)?;
        let before = ctx.count();
        let sample = f.req(ctx, "sample", v::string);
        let at = f.opt(ctx, "at", Beat::int(0), beat_field);
        let source_start_seconds = f.opt(ctx, "source_start_seconds", 0.0, |c, x| v::float(c, x, Bounds::ge("0")));
        let source_end_seconds = f.opt(ctx, "source_end_seconds", None, |c, x| {
            v::optional(c, x, |c, x| v::float(c, x, Bounds::gt("0")))
        });
        let lead_ms = f.opt(ctx, "lead_ms", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "1000")));
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let fade_in_ms = f.opt(ctx, "fade_in_ms", 0.3, |c, x| v::float(c, x, Bounds::ge_le("0", "10000")));
        let fade_out_ms = f.opt(ctx, "fade_out_ms", 8.0, |c, x| v::float(c, x, Bounds::ge_le("0", "10000")));
        let fade_curve = f.opt(ctx, "fade_curve", FadeCurve::EqualPower, |c, x| {
            v::literal_str(c, x, &["equal_power", "linear"]).map(|m| {
                if m == "linear" {
                    FadeCurve::Linear
                } else {
                    FadeCurve::EqualPower
                }
            })
        });
        let source_bpm = f.opt(ctx, "source_bpm", None, |c, x| {
            v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "400")))
        });
        let stretch = f.opt(ctx, "stretch", Stretch::Repitch, |c, x| {
            v::literal_str(c, x, &["repitch", "preserve_pitch", "preserve_formants"]).map(|m| match m {
                "preserve_pitch" => Stretch::PreservePitch,
                "preserve_formants" => Stretch::PreserveFormants,
                _ => Stretch::Repitch,
            })
        });
        let transpose = f.opt(ctx, "transpose", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-48", "48")));
        let loop_beats = f.opt(ctx, "loop_beats", None, |c, x| v::optional(c, x, beat_field));
        let loop_offset_beats = f.opt(ctx, "loop_offset_beats", None, |c, x| v::optional(c, x, beat_field));
        let length_beats = f.opt(ctx, "length_beats", None, |c, x| v::optional(c, x, beat_field));
        let active = f.opt(ctx, "active", true, v::boolean);
        let color = f.opt(ctx, "color", None, opt_color);
        let warp = f.opt(ctx, "warp", None, |c, x| v::optional(c, x, |c, x| v::list(c, x, 0, None, warp_marker)));
        let start_given = f.raw("source_start_seconds").is_some();
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let mut clip = AudioClip {
            sample: sample?,
            at: at?,
            source_start_seconds: source_start_seconds?,
            source_end_seconds: source_end_seconds?,
            lead_ms: lead_ms?,
            gain_db: gain_db?,
            fade_in_ms: fade_in_ms?,
            fade_out_ms: fade_out_ms?,
            fade_curve: fade_curve?,
            source_bpm: source_bpm?,
            stretch: stretch?,
            transpose: transpose?,
            loop_beats: loop_beats?,
            loop_offset_beats: loop_offset_beats?,
            length_beats: length_beats?,
            active: active?,
            color: color?,
            warp: warp?,
        };
        if let Some(markers) = &clip.warp {
            let warp = match crate::warp::Warp::of(markers) {
                Ok(w) => w,
                Err(why) => {
                    ctx.value_error(why);
                    return None;
                }
            };
            if clip.source_bpm.is_some() {
                ctx.value_error("A warped clip takes its speed from its markers: source_bpm must be null with warp");
                return None;
            }
            if clip.transpose != 0.0 && !clip.stretch.keeps_pitch() {
                ctx.value_error(
                    "A warped clip's beats are pinned by its markers, so a repitched transpose cannot make it shorter: give it stretch preserve_pitch to transpose it",
                );
                return None;
            }
            let start = warp.seconds_at(&BigRational::zero());
            if start < -1e-9 {
                ctx.value_error(format!(
                    "The warp markers put the clip's start, beat 0, at {} s, before its file's start",
                    crate::pyfmt::float_repr(start)
                ));
                return None;
            }
            if start_given && (clip.source_start_seconds - start).abs() > 0.001 {
                ctx.value_error(format!(
                    "source_start_seconds of a warped clip is the second its markers give beat 0, {}; move its start with daw audio trim",
                    crate::pyfmt::float_repr(start)
                ));
                return None;
            }
            clip.source_start_seconds = start.max(0.0);
        }
        if clip.source_end_seconds.is_some_and(|end| end <= clip.source_start_seconds) {
            ctx.value_error("source_end_seconds must exceed source_start_seconds");
            return None;
        }
        match (&clip.loop_beats, &clip.length_beats) {
            (Some(l), Some(n)) => {
                if !exact(l).is_positive() || !exact(n).is_positive() {
                    ctx.value_error("loop_beats and length_beats must be positive");
                    return None;
                }
            }
            (Some(_), None) => {
                ctx.value_error("A looped audio clip needs length_beats, how long it plays");
                return None;
            }
            (None, Some(_)) => {
                ctx.value_error("length_beats is how far a loop repeats; it needs loop_beats");
                return None;
            }
            (None, None) => {}
        }
        if let Some(why) = offset_error(clip.loop_exact(), clip.loop_offset_beats.as_ref()) {
            ctx.value_error(why);
            return None;
        }
        Some(clip)
    }

    pub fn at_exact(&self) -> BigRational {
        exact(&self.at)
    }

    /// The loop's length, when the clip loops.
    pub fn loop_exact(&self) -> Option<BigRational> {
        self.loop_beats.as_ref().map(exact)
    }

    /// How far into its loop the clip starts: 0 unless it was cut inside a
    /// repetition.
    pub fn offset_exact(&self) -> BigRational {
        self.loop_offset_beats.as_ref().map(exact).unwrap_or_default()
    }

    /// How long a looped clip lasts on the timeline.
    pub fn length_exact(&self) -> Option<BigRational> {
        self.length_beats.as_ref().map(exact)
    }

    /// Seconds of the clip's file that go by in a beat of the song at
    /// `tempo`: a clip with a tempo of its own follows the song's, so a beat
    /// of the song is a beat of its file; a transpose by repitching plays the
    /// file as many times faster as its pitch goes up.
    /// A warped clip's is its markers' where it starts.
    pub fn seconds_per_beat(&self, tempo: f64) -> f64 {
        if let Some(w) = self.warp_map() {
            return w.seconds_per_beat(&BigRational::zero());
        }
        60.0 / self.source_bpm.unwrap_or(tempo) * self.repitch()
    }

    /// The clip's warp markers as numbers, when it has them.
    pub fn warp_map(&self) -> Option<crate::warp::Warp> {
        self.warp.as_ref().and_then(|m| crate::warp::Warp::of(m).ok())
    }

    /// A warped clip as the engine plays it: a part a stretch between its
    /// markers, each a clip with the `source_bpm` that stretch plays at, so
    /// that it follows the song's tempo as any clip with one does. A part
    /// after the first starts `join_ms` before its beat and fades in over
    /// it, and the one before fades out over the same, so the two cross
    /// over before the marker. An unwarped clip is itself.
    pub fn warp_parts(&self, join_ms: f64) -> Vec<AudioClip> {
        let Some(warp) = self.warp_map() else { return vec![self.clone()] };
        let until = self.source_end_seconds.map(|end| warp.beat_at(end)).and_then(BigRational::from_float);
        let stretches = warp.stretches(until.as_ref());
        let at = self.at_exact();
        let n = stretches.len();
        stretches
            .iter()
            .enumerate()
            .map(|(k, (beat, seconds, per_beat))| {
                let (first, last) = (k == 0, k + 1 == n);
                AudioClip {
                    at: if first { self.at.clone() } else { Beat::from_exact(&(&at + beat)) },
                    source_start_seconds: if first { self.source_start_seconds } else { *seconds },
                    source_end_seconds: if last { self.source_end_seconds } else { Some(stretches[k + 1].1) },
                    source_bpm: Some(60.0 / per_beat),
                    lead_ms: if first { self.lead_ms } else { join_ms },
                    fade_in_ms: if first { self.fade_in_ms } else { join_ms },
                    fade_out_ms: if last { self.fade_out_ms } else { join_ms },
                    warp: None,
                    ..self.clone()
                }
            })
            .collect()
    }

    /// How many times as fast as written its transpose plays the file: one
    /// unless it is transposed by repitching.
    pub fn repitch(&self) -> f64 {
        if self.stretch.keeps_pitch() {
            1.0
        } else {
            2f64.powf(self.transpose / 12.0)
        }
    }

    /// The clip as the engine plays it: itself, or a looped clip as its
    /// repetitions, each a copy from the clip's start to the loop's end that
    /// starts a loop later, the last cut off where the clip ends. Each copy
    /// keeps the clip's lead and fades, so a repetition leaves from where the
    /// next starts, as two clips that meet do. A clip that starts into its
    /// loop plays the rest of the loop first, from there in its file and
    /// without a lead, since the cut was inside the audio.
    ///
    /// A clip without a tempo of its own plays its file at its own speed, so
    /// with a tempo that changes, each repetition plays as much of its file
    /// as its beats last where it plays.
    pub fn repetitions(&self, map: &crate::TempoMap) -> Vec<AudioClip> {
        let (Some(every), Some(length)) = (self.loop_exact(), self.length_exact()) else {
            return vec![self.clone()];
        };
        let start = self.at_exact();
        let mut out = Vec::new();
        let mut into = self.offset_exact();
        let mut from = BigRational::zero();
        let warp = self.warp_map();
        while from < length {
            let beats = (&every - &into).min(&length - &from);
            if let Some(w) = &warp {
                // A warped loop repeats its warped content: each repetition
                // the clip from `into` on, its markers as many beats earlier.
                let end = w.seconds_at(&(&into + &beats));
                out.push(AudioClip {
                    at: Beat::from_exact(&(&start + &from)),
                    source_start_seconds: w.seconds_at(&into),
                    source_end_seconds: Some(self.source_end_seconds.map_or(end, |own| own.min(end))),
                    lead_ms: if into.is_zero() { self.lead_ms } else { 0.0 },
                    loop_beats: None,
                    loop_offset_beats: None,
                    length_beats: None,
                    warp: Some(w.shifted(&into).markers()),
                    ..self.clone()
                });
                from += &every - &into;
                into = BigRational::zero();
                continue;
            }
            let here = (&start + &from).to_f64().unwrap_or(0.0);
            let per_beat = self.seconds_per_beat(map.tempo_at(here));
            let source_start = self.source_start_seconds + into.to_f64().unwrap_or(0.0) * per_beat;
            let end = match (map.constant_tempo(), self.source_bpm) {
                (None, None) => source_start + map.seconds_between(here, here + beats.to_f64().unwrap_or(0.0)) * self.repitch(),
                _ => source_start + beats.to_f64().unwrap_or(0.0) * per_beat,
            };
            out.push(AudioClip {
                at: Beat::from_exact(&(&start + &from)),
                source_start_seconds: source_start,
                source_end_seconds: Some(self.source_end_seconds.map_or(end, |own| own.min(end))),
                lead_ms: if into.is_zero() { self.lead_ms } else { 0.0 },
                loop_beats: None,
                loop_offset_beats: None,
                length_beats: None,
                ..self.clone()
            });
            from += &every - &into;
            into = BigRational::zero();
        }
        out
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("sample", Value::str(&self.sample));
        o.beat("at", &self.at, &Beat::int(0));
        o.float("source_start_seconds", self.source_start_seconds, 0.0);
        o.opt("source_end_seconds", self.source_end_seconds.map(Value::Float));
        o.float("lead_ms", self.lead_ms, 0.0);
        o.float("gain_db", self.gain_db, 0.0);
        o.float("fade_in_ms", self.fade_in_ms, 0.3);
        o.float("fade_out_ms", self.fade_out_ms, 8.0);
        o.str("fade_curve", self.fade_curve.as_str(), "equal_power");
        o.opt("source_bpm", self.source_bpm.map(Value::Float));
        o.str("stretch", self.stretch.as_str(), "repitch");
        o.float("transpose", self.transpose, 0.0);
        o.opt("loop_beats", self.loop_beats.as_ref().map(Beat::to_value));
        o.opt("loop_offset_beats", self.loop_offset_beats.as_ref().map(Beat::to_value));
        o.opt("length_beats", self.length_beats.as_ref().map(Beat::to_value));
        o.bool("active", self.active, true);
        o.opt("color", self.color.as_ref().map(|c| Value::str(c)));
        o.opt(
            "warp",
            self.warp.as_ref().map(|m| {
                Value::List(
                    m.iter()
                        .map(|w| {
                            let mut o = Out::new(saved);
                            o.req("beat", w.beat.to_value());
                            o.req("seconds", Value::Float(w.seconds));
                            o.done()
                        })
                        .collect(),
                )
            }),
        );
        o.done()
    }
}

/// A warp marker: `{beat, seconds}`, the beat of the clip, which may be
/// before its start, and the second of its file on it.
fn warp_marker(ctx: &mut Ctx, x: &Value) -> Option<WarpMarker> {
    const FIELDS: &[&str] = &["beat", "seconds"];
    let f = Fields::of(ctx, x, "WarpMarker", FIELDS)?;
    let before = ctx.count();
    let beat = f.req(ctx, "beat", signed_beat_field);
    let seconds = f.req(ctx, "seconds", |c, x| v::float(c, x, Bounds::ge("0")));
    f.finish(ctx);
    if ctx.count() > before {
        return None;
    }
    Some(WarpMarker { beat: beat?, seconds: seconds? })
}

/// A MIDI pitch, 0 to 127, given as a number or as a note name such as C4
/// (60), which is stored as its number.
fn pitch_field(ctx: &mut Ctx, x: &Value) -> Option<i64> {
    if let Value::Str(s) = x {
        if s.trim().starts_with(|c: char| c.is_ascii_alphabetic()) {
            return match rules::midi(s.trim()) {
                Ok(n) => Some(n),
                Err(msg) => {
                    ctx.value_error(msg);
                    None
                }
            };
        }
    }
    v::int(ctx, x, Bounds::ge_le("0", "127"))
}

/// The number in an ID such as `n12` or `clip3` that starts with `prefix`.
fn id_number(id: &str, prefix: &str) -> Option<u64> {
    id.strip_prefix(prefix)
        .filter(|n| !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse().ok())
}

/// Fills in the IDs left empty with `prefix` and the next number after the
/// highest such ID there is.
fn assign_ids<'a>(ids: impl Iterator<Item = &'a mut String>, prefix: &str) {
    let mut ids: Vec<&mut String> = ids.collect();
    let mut next = ids.iter().filter_map(|id| id_number(id, prefix)).max().unwrap_or(0);
    for id in ids.iter_mut().filter(|id| id.is_empty()) {
        next += 1;
        **id = format!("{prefix}{next}");
    }
}

/// A note of a note clip.
#[derive(Clone, Debug)]
pub struct Note {
    /// Unique in its clip. A note written without one is given the next free
    /// `nN` when the song is validated.
    pub id: String,
    pub pitch: i64,
    /// Beats from its clip's start. A note before the start, which a clip
    /// shortened from its left edge leaves, is negative.
    pub at: Beat,
    pub duration: Beat,
    pub velocity: i64,
}

impl Note {
    const FIELDS: &'static [&'static str] = &["id", "pitch", "at", "duration", "velocity"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Note> {
        let f = Fields::of(ctx, x, "Note", Self::FIELDS)?;
        let before = ctx.count();
        let id = f.opt(ctx, "id", String::new(), id_field);
        let pitch = f.req(ctx, "pitch", pitch_field);
        let at = f.opt(ctx, "at", Beat::int(0), signed_beat_field);
        let duration = f.req(ctx, "duration", beat_field);
        let velocity = f.opt(ctx, "velocity", 100, |c, x| v::int(c, x, Bounds::ge_le("1", "127")));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let note = Note {
            id: id?,
            pitch: pitch?,
            at: at?,
            duration: duration?,
            velocity: velocity?,
        };
        if !note.duration_exact().is_positive() {
            ctx.value_error("A note's duration must be positive");
            return None;
        }
        Some(note)
    }

    pub fn at_exact(&self) -> BigRational {
        crate::beat::signed_beat(&self.at).expect("validated beat")
    }

    pub fn duration_exact(&self) -> BigRational {
        exact(&self.duration)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.req("pitch", Value::int(self.pitch));
        o.beat("at", &self.at, &Beat::int(0));
        o.req("duration", self.duration.to_value());
        o.int("velocity", self.velocity, 100);
        o.done()
    }
}

/// Why a clip's `loop_offset_beats` cannot be: it needs a loop, and is
/// inside it.
fn offset_error(every: Option<BigRational>, offset: Option<&Beat>) -> Option<String> {
    let offset = exact(offset?);
    match every {
        None => Some("loop_offset_beats is how far into its loop a clip starts; it needs loop_beats".into()),
        Some(every) if offset.is_negative() || offset >= every => {
            Some("loop_offset_beats must be at least 0 and less than loop_beats".into())
        }
        _ => None,
    }
}

/// A clip of a MIDI track: notes it owns, placed on the song's timeline.
#[derive(Clone, Debug)]
pub struct NoteClip {
    /// Unique among the song's note clips. A clip written without one is
    /// given the next free `clipN` when the song is validated.
    pub id: String,
    pub at: Beat,
    pub length_beats: Beat,
    /// With it, the notes of the clip's first `loop_beats` play again and
    /// again from the clip's start until its end, the last repetition cut off
    /// there; a note at or after the loop's end is kept and does not play.
    pub loop_beats: Option<Beat>,
    /// How far into its loop the clip starts: the notes from there to the
    /// loop's end play first, a note sounding there from the clip's start,
    /// then the whole loop from each wrap. What a looped clip cut inside a
    /// repetition starts with. Only with `loop_beats`, and shorter.
    pub loop_offset_beats: Option<Beat>,
    /// In the order they were written. A note that starts before the clip or
    /// at or after its end, or its loop's, is kept and does not play.
    pub notes: Vec<Note>,
    /// False when the clip is deactivated: it stays where it is and plays
    /// nothing, as a deactivated clip in Ableton.
    pub active: bool,
    /// The clip's own color, one of COLORS; None takes its track's.
    pub color: Option<String>,
}

impl NoteClip {
    const FIELDS: &'static [&'static str] = &["id", "at", "length_beats", "loop_beats", "loop_offset_beats", "notes", "active", "color"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<NoteClip> {
        let f = Fields::of(ctx, x, "NoteClip", Self::FIELDS)?;
        let before = ctx.count();
        let id = f.opt(ctx, "id", String::new(), id_field);
        let at = f.opt(ctx, "at", Beat::int(0), beat_field);
        let length_beats = f.req(ctx, "length_beats", beat_field);
        let loop_beats = f.opt(ctx, "loop_beats", None, |c, x| v::optional(c, x, beat_field));
        let loop_offset_beats = f.opt(ctx, "loop_offset_beats", None, |c, x| v::optional(c, x, beat_field));
        let notes = f.opt(ctx, "notes", Vec::new(), |c, x| v::list(c, x, 0, None, Note::validate));
        let active = f.opt(ctx, "active", true, v::boolean);
        let color = f.opt(ctx, "color", None, opt_color);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let mut clip = NoteClip {
            id: id?,
            at: at?,
            length_beats: length_beats?,
            loop_beats: loop_beats?,
            loop_offset_beats: loop_offset_beats?,
            notes: notes?,
            active: active?,
            color: color?,
        };
        if !clip.length_exact().is_positive() {
            ctx.value_error("A clip's length must be positive");
            return None;
        }
        if clip.loop_exact().is_some_and(|l| !l.is_positive()) {
            ctx.value_error("A clip's loop_beats must be positive");
            return None;
        }
        if let Some(why) = offset_error(clip.loop_exact(), clip.loop_offset_beats.as_ref()) {
            ctx.value_error(why);
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        if let Some(n) = clip.notes.iter().find(|n| !n.id.is_empty() && !seen.insert(n.id.as_str())) {
            ctx.value_error(format!("Two notes of a clip have the ID {}", n.id));
            return None;
        }
        assign_ids(clip.notes.iter_mut().map(|n| &mut n.id), "n");
        Some(clip)
    }

    pub fn at_exact(&self) -> BigRational {
        exact(&self.at)
    }

    pub fn length_exact(&self) -> BigRational {
        exact(&self.length_beats)
    }

    /// The loop's length, when the clip loops.
    pub fn loop_exact(&self) -> Option<BigRational> {
        self.loop_beats.as_ref().map(exact)
    }

    /// How far into its loop the clip starts: 0 unless it was cut inside a
    /// repetition.
    pub fn offset_exact(&self) -> BigRational {
        self.loop_offset_beats.as_ref().map(exact).unwrap_or_default()
    }

    /// How many beats of the clip's notes play: its loop, or the whole clip.
    pub fn plays_until(&self) -> BigRational {
        self.loop_exact().unwrap_or_else(|| self.length_exact())
    }

    /// Whether a note of the clip plays: it starts inside the clip and, when
    /// the clip loops, inside the loop.
    pub fn plays(&self, note: &Note) -> bool {
        let at = note.at_exact();
        !at.is_negative() && at < self.plays_until()
    }

    /// Each repetition of the clip: where it starts, from the clip's start,
    /// how much of it plays, and where in the notes it starts. One of the
    /// clip's length from 0, or a loop each until the end, the last cut off
    /// there; a clip that starts into its loop plays the rest of it first.
    pub fn repetitions(&self) -> Vec<(BigRational, BigRational, BigRational)> {
        let length = self.length_exact();
        let Some(every) = self.loop_exact() else {
            return vec![(BigRational::zero(), length, BigRational::zero())];
        };
        let mut out = Vec::new();
        let mut into = self.offset_exact();
        let mut from = BigRational::zero();
        while from < length {
            let plays = (&every - &into).min(&length - &from);
            out.push((from.clone(), plays.clone(), into.clone()));
            from += plays;
            into = BigRational::zero();
        }
        out
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.beat("at", &self.at, &Beat::int(0));
        o.req("length_beats", self.length_beats.to_value());
        o.opt("loop_beats", self.loop_beats.as_ref().map(Beat::to_value));
        o.opt("loop_offset_beats", self.loop_offset_beats.as_ref().map(Beat::to_value));
        o.coll("notes", list(&self.notes, saved, Note::dump));
        o.bool("active", self.active, true);
        o.opt("color", self.color.as_ref().map(|c| Value::str(c)));
        o.done()
    }
}

/// Which notes play a pad of a sampler.
#[derive(Clone, Debug)]
pub struct NoteMap {
    /// The lowest and highest note, inclusive.
    pub low: i64,
    pub high: i64,
    /// Whether it was written as a range rather than one note.
    pub range: bool,
    pub pad: String,
    /// Whether the pad plays at the note's pitch, repitched from its sample's
    /// root note, or from middle C when it has none, rather than as it is.
    pub pitched: bool,
}

impl NoteMap {
    const FIELDS: &'static [&'static str] = &["notes", "pad", "pitched"];

    fn notes(ctx: &mut Ctx, x: &Value) -> Option<(i64, i64, bool)> {
        match x {
            Value::List(_) => {
                let both = v::list(ctx, x, 2, Some(2), pitch_field)?;
                if both[0] > both[1] {
                    ctx.value_error("A range of notes runs from the lower to the higher");
                    return None;
                }
                Some((both[0], both[1], true))
            }
            other => pitch_field(ctx, other).map(|n| (n, n, false)),
        }
    }

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<NoteMap> {
        let f = Fields::of(ctx, x, "NoteMap", Self::FIELDS)?;
        let before = ctx.count();
        let notes = f.req(ctx, "notes", Self::notes);
        let pad = f.req(ctx, "pad", v::string);
        let pitched = f.opt(ctx, "pitched", false, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let (low, high, range) = notes?;
        Some(NoteMap {
            low,
            high,
            range,
            pad: pad?,
            pitched: pitched?,
        })
    }

    pub fn contains(&self, pitch: i64) -> bool {
        (self.low..=self.high).contains(&pitch)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        let notes = if self.range {
            Value::List(vec![Value::int(self.low), Value::int(self.high)])
        } else {
            Value::int(self.low)
        };
        o.req("notes", notes);
        o.req("pad", Value::str(&self.pad));
        o.bool("pitched", self.pitched, false);
        o.done()
    }
}

/// A sampler that plays notes: its pads, and which notes play each.
#[derive(Clone, Debug, Default)]
pub struct Sampler {
    pub pads: IndexMap<String, Pad>,
    pub map: Vec<NoteMap>,
    /// Whether the app draws it as a Drum Rack, a pad a key, rather than as
    /// the Sampler; it changes nothing that plays.
    pub drum_rack: bool,
}

impl Sampler {
    const FIELDS: &'static [&'static str] = &["drum_rack", "pads", "map"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Sampler> {
        let f = Fields::of(ctx, x, "Sampler", Self::FIELDS)?;
        let before = ctx.count();
        let pads = f.opt(ctx, "pads", IndexMap::new(), |c, x| v::str_dict(c, x, Pad::validate));
        let map = f.opt(ctx, "map", Vec::new(), |c, x| v::list(c, x, 0, Some(128), NoteMap::validate));
        let drum_rack = f.opt(ctx, "drum_rack", false, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Sampler { pads: pads?, map: map?, drum_rack: drum_rack? })
    }

    /// The map entry a note plays, if any.
    pub fn entry(&self, pitch: i64) -> Option<&NoteMap> {
        self.map.iter().find(|m| m.contains(pitch))
    }

    /// Whether a pad sounds: not muted, and soloed when any pad is.
    pub fn sounds(&self, pad: &str) -> bool {
        let Some(p) = self.pads.get(pad) else { return false };
        !p.mute && (p.solo || !self.pads.values().any(|p| p.solo))
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.bool("drum_rack", self.drum_rack, false);
        o.coll("pads", str_map(&self.pads, saved, Pad::dump));
        o.coll("map", list(&self.map, saved, NoteMap::dump));
        o.done()
    }
}

// ---------------------------------------------------------------------------
// The Synth

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
    Pulse,
    Noise,
    /// One cycle read from a table: a built-in one, or a sample in the
    /// project, named by the oscillator's `table`.
    Wavetable,
}

impl Wave {
    pub const NAMES: [&'static str; 7] = ["sine", "triangle", "saw", "square", "pulse", "noise", "wavetable"];

    pub fn as_str(self) -> &'static str {
        match self {
            Wave::Sine => "sine",
            Wave::Triangle => "triangle",
            Wave::Saw => "saw",
            Wave::Square => "square",
            Wave::Pulse => "pulse",
            Wave::Noise => "noise",
            Wave::Wavetable => "wavetable",
        }
    }

    fn from_str(s: &str) -> Wave {
        match s {
            "sine" => Wave::Sine,
            "triangle" => Wave::Triangle,
            "square" => Wave::Square,
            "pulse" => Wave::Pulse,
            "noise" => Wave::Noise,
            "wavetable" => Wave::Wavetable,
            _ => Wave::Saw,
        }
    }
}

/// The wavetables built into the Synth, which an oscillator's `table` names
/// when it is not a sample of the project.
pub const WAVETABLES: [&str; 6] = ["organ", "bright", "hollow", "vowel", "fold", "steps"];

/// The most sub-oscillators an oscillator's unison stacks.
pub const MAX_UNISON: i64 = 16;

/// An oscillator of the Synth: one of up to four, each with its own wave,
/// level, pan and tuning.
#[derive(Clone, Debug, PartialEq)]
pub struct Oscillator {
    pub wave: Wave,
    /// The wavetable a `wavetable` wave reads: one of `WAVETABLES`, or the
    /// ID of a sample in the project whose file is one cycle.
    pub table: String,
    pub level_db: f64,
    pub pan: f64,
    pub octave: i64,
    pub semitones: f64,
    pub detune_cents: f64,
    /// The high part of a pulse's cycle, in percent.
    pub pulse_width: f64,
    /// Where in its cycle the wave starts, in percent; None starts each note
    /// at a random place, from the patch's seed.
    pub phase: Option<f64>,
    /// How many copies of the wave play at once, spread in detune and across
    /// the stereo field; 1 is one.
    pub unison: i64,
    /// How far the outermost copies are detuned either side of the pitch.
    pub unison_detune_cents: f64,
    /// How far the copies are spread across the stereo field from the pan.
    pub unison_width_percent: f64,
    /// Whether it goes through the filter.
    pub filter: bool,
}

impl Oscillator {
    const FIELDS: &'static [&'static str] = &[
        "wave", "table", "level_db", "pan", "octave", "semitones", "detune_cents", "pulse_width", "phase", "unison",
        "unison_detune_cents", "unison_width_percent", "filter",
    ];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Oscillator> {
        let f = Fields::of(ctx, x, "Oscillator", Self::FIELDS)?;
        let before = ctx.count();
        let wave = f.opt(ctx, "wave", Wave::Saw, |c, x| v::literal_str(c, x, &Wave::NAMES).map(Wave::from_str));
        let table = f.opt(ctx, "table", WAVETABLES[0].to_string(), |c, x| {
            let s = v::string(c, x)?;
            if WAVETABLES.contains(&s.as_str()) || ID_RE.is_match(&s) {
                Some(s)
            } else {
                c.value_error(format!(
                    "table is a built-in wavetable ({}) or the ID of a sample in the project",
                    WAVETABLES.join(", ")
                ));
                None
            }
        });
        let level_db = f.opt(ctx, "level_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let pan = f.opt(ctx, "pan", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-1", "1")));
        let octave = f.opt(ctx, "octave", 0, |c, x| v::int(c, x, Bounds::ge_le("-4", "4")));
        let semitones = f.opt(ctx, "semitones", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-36", "36")));
        let detune_cents = f.opt(ctx, "detune_cents", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-100", "100")));
        let pulse_width = f.opt(ctx, "pulse_width", 50.0, |c, x| v::float(c, x, Bounds::ge_le("1", "99")));
        let phase = f.opt(ctx, "phase", None, |c, x| v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("0", "100"))));
        let unison = f.opt(ctx, "unison", 1, |c, x| v::int(c, x, Bounds::ge_le("1", "16")));
        let unison_detune_cents = f.opt(ctx, "unison_detune_cents", 15.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let unison_width_percent = f.opt(ctx, "unison_width_percent", 100.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let filter = f.opt(ctx, "filter", true, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Oscillator {
            wave: wave?,
            table: table?,
            level_db: level_db?,
            pan: pan?,
            octave: octave?,
            semitones: semitones?,
            detune_cents: detune_cents?,
            pulse_width: pulse_width?,
            phase: phase?,
            unison: unison?,
            unison_detune_cents: unison_detune_cents?,
            unison_width_percent: unison_width_percent?,
            filter: filter?,
        })
    }

    /// The sample of the project the oscillator's table names, if it is not
    /// a built-in one; it is read when the wave is `wavetable`, and must be
    /// in the project either way.
    pub fn sample_table(&self) -> Option<&str> {
        (!WAVETABLES.contains(&self.table.as_str())).then_some(self.table.as_str())
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.str("wave", self.wave.as_str(), "saw");
        o.str("table", &self.table, WAVETABLES[0]);
        o.float("level_db", self.level_db, 0.0);
        o.float("pan", self.pan, 0.0);
        o.int("octave", self.octave, 0);
        o.float("semitones", self.semitones, 0.0);
        o.float("detune_cents", self.detune_cents, 0.0);
        o.float("pulse_width", self.pulse_width, 50.0);
        o.opt("phase", self.phase.map(Value::Float));
        o.int("unison", self.unison, 1);
        o.float("unison_detune_cents", self.unison_detune_cents, 15.0);
        o.float("unison_width_percent", self.unison_width_percent, 100.0);
        o.bool("filter", self.filter, true);
        o.done()
    }
}

impl Default for Oscillator {
    /// A plain saw at full level, in tune, through the filter.
    fn default() -> Self {
        Oscillator {
            wave: Wave::Saw,
            table: WAVETABLES[0].to_string(),
            level_db: 0.0,
            pan: 0.0,
            octave: 0,
            semitones: 0.0,
            detune_cents: 0.0,
            pulse_width: 50.0,
            phase: None,
            unison: 1,
            unison_detune_cents: 15.0,
            unison_width_percent: 100.0,
            filter: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SynthFilterMode {
    Lowpass,
    Highpass,
    Bandpass,
    Notch,
}

impl SynthFilterMode {
    pub const NAMES: [&'static str; 4] = ["lowpass", "highpass", "bandpass", "notch"];

    pub fn as_str(self) -> &'static str {
        match self {
            SynthFilterMode::Lowpass => "lowpass",
            SynthFilterMode::Highpass => "highpass",
            SynthFilterMode::Bandpass => "bandpass",
            SynthFilterMode::Notch => "notch",
        }
    }
}

/// The Synth's filter: one for each voice, after the oscillators that go
/// through it.
#[derive(Clone, Debug, PartialEq)]
pub struct SynthFilter {
    pub enabled: bool,
    pub mode: SynthFilterMode,
    /// 12 or 24.
    pub slope_db_per_octave: i64,
    pub cutoff_hz: f64,
    /// 0 is a Q of a half; 100 rings just short of self-oscillation.
    pub resonance_percent: f64,
    /// Gain into a soft clip before the filter.
    pub drive_db: f64,
    /// How far the cutoff follows the note: 100 moves it an octave an octave
    /// from middle C.
    pub keytrack_percent: f64,
}

impl SynthFilter {
    const FIELDS: &'static [&'static str] = &[
        "enabled", "mode", "slope_db_per_octave", "cutoff_hz", "resonance_percent", "drive_db", "keytrack_percent",
    ];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<SynthFilter> {
        let f = Fields::of(ctx, x, "SynthFilter", Self::FIELDS)?;
        let before = ctx.count();
        let enabled = f.opt(ctx, "enabled", true, v::boolean);
        let mode = f.opt(ctx, "mode", SynthFilterMode::Lowpass, |c, x| {
            v::literal_str(c, x, &SynthFilterMode::NAMES).map(|m| match m {
                "highpass" => SynthFilterMode::Highpass,
                "bandpass" => SynthFilterMode::Bandpass,
                "notch" => SynthFilterMode::Notch,
                _ => SynthFilterMode::Lowpass,
            })
        });
        let slope = f.opt(ctx, "slope_db_per_octave", 12, |c, x| v::literal_int(c, x, &[12, 24]));
        let cutoff_hz = f.opt(ctx, "cutoff_hz", 20000.0, |c, x| v::float(c, x, Bounds::ge_le("10", "20000")));
        let resonance_percent = f.opt(ctx, "resonance_percent", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let drive_db = f.opt(ctx, "drive_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "24")));
        let keytrack_percent = f.opt(ctx, "keytrack_percent", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(SynthFilter {
            enabled: enabled?,
            mode: mode?,
            slope_db_per_octave: slope?,
            cutoff_hz: cutoff_hz?,
            resonance_percent: resonance_percent?,
            drive_db: drive_db?,
            keytrack_percent: keytrack_percent?,
        })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.bool("enabled", self.enabled, true);
        o.str("mode", self.mode.as_str(), "lowpass");
        o.int("slope_db_per_octave", self.slope_db_per_octave, 12);
        o.float("cutoff_hz", self.cutoff_hz, 20000.0);
        o.float("resonance_percent", self.resonance_percent, 0.0);
        o.float("drive_db", self.drive_db, 0.0);
        o.float("keytrack_percent", self.keytrack_percent, 0.0);
        o.done()
    }
}

impl Default for SynthFilter {
    /// A lowpass open all the way, which passes the oscillators as they are.
    fn default() -> Self {
        SynthFilter {
            enabled: true,
            mode: SynthFilterMode::Lowpass,
            slope_db_per_octave: 12,
            cutoff_hz: 20000.0,
            resonance_percent: 0.0,
            drive_db: 0.0,
            keytrack_percent: 0.0,
        }
    }
}

/// An envelope of the Synth: `amp` shapes each voice's level, and any other
/// moves what the matrix wires it to.
#[derive(Clone, Debug, PartialEq)]
pub struct SynthEnvelope {
    pub attack_ms: f64,
    pub decay_ms: f64,
    pub sustain_percent: f64,
    pub release_ms: f64,
}

impl SynthEnvelope {
    const FIELDS: &'static [&'static str] = &["attack_ms", "decay_ms", "sustain_percent", "release_ms"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<SynthEnvelope> {
        let f = Fields::of(ctx, x, "SynthEnvelope", Self::FIELDS)?;
        let before = ctx.count();
        let ms = |ctx: &mut Ctx, name: &str, default: f64| f.opt(ctx, name, default, |c, x| v::float(c, x, Bounds::ge_le("0", "20000")));
        let attack_ms = ms(ctx, "attack_ms", 1.0);
        let decay_ms = ms(ctx, "decay_ms", 100.0);
        let sustain_percent = f.opt(ctx, "sustain_percent", 100.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let release_ms = ms(ctx, "release_ms", 50.0);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(SynthEnvelope {
            attack_ms: attack_ms?,
            decay_ms: decay_ms?,
            sustain_percent: sustain_percent?,
            release_ms: release_ms?,
        })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.float("attack_ms", self.attack_ms, 1.0);
        o.float("decay_ms", self.decay_ms, 100.0);
        o.float("sustain_percent", self.sustain_percent, 100.0);
        o.float("release_ms", self.release_ms, 50.0);
        o.done()
    }
}

impl Default for SynthEnvelope {
    /// A plain envelope: at once, held, and a short release.
    fn default() -> Self {
        SynthEnvelope {
            attack_ms: 1.0,
            decay_ms: 100.0,
            sustain_percent: 100.0,
            release_ms: 50.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LfoShape {
    Sine,
    Triangle,
    Saw,
    Square,
    SampleHold,
}

impl LfoShape {
    pub const NAMES: [&'static str; 5] = ["sine", "triangle", "saw", "square", "sample_hold"];

    pub fn as_str(self) -> &'static str {
        match self {
            LfoShape::Sine => "sine",
            LfoShape::Triangle => "triangle",
            LfoShape::Saw => "saw",
            LfoShape::Square => "square",
            LfoShape::SampleHold => "sample_hold",
        }
    }
}

/// A low-frequency oscillator of the Synth, bipolar, which moves what the
/// matrix wires it to.
#[derive(Clone, Debug, PartialEq)]
pub struct Lfo {
    pub shape: LfoShape,
    /// Cycles a second, unless `rate_beats` is given.
    pub rate_hz: f64,
    /// One cycle in so many beats at the song's tempo, in place of `rate_hz`.
    pub rate_beats: Option<Beat>,
    /// Where in its cycle it starts, in percent.
    pub phase_percent: f64,
    /// Whether each note starts the cycle over; otherwise the LFO runs from
    /// the start of the song and every voice shares it.
    pub retrigger: bool,
}

impl Lfo {
    const FIELDS: &'static [&'static str] = &["shape", "rate_hz", "rate_beats", "phase_percent", "retrigger"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Lfo> {
        let f = Fields::of(ctx, x, "Lfo", Self::FIELDS)?;
        let before = ctx.count();
        let shape = f.opt(ctx, "shape", LfoShape::Sine, |c, x| {
            v::literal_str(c, x, &LfoShape::NAMES).map(|s| match s {
                "triangle" => LfoShape::Triangle,
                "saw" => LfoShape::Saw,
                "square" => LfoShape::Square,
                "sample_hold" => LfoShape::SampleHold,
                _ => LfoShape::Sine,
            })
        });
        let rate_hz = f.opt(ctx, "rate_hz", 1.0, |c, x| v::float(c, x, Bounds::ge_le("0.01", "100")));
        let rate_beats = f.opt(ctx, "rate_beats", None, |c, x| v::optional(c, x, beat_field));
        let phase_percent = f.opt(ctx, "phase_percent", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let retrigger = f.opt(ctx, "retrigger", false, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let lfo = Lfo {
            shape: shape?,
            rate_hz: rate_hz?,
            rate_beats: rate_beats?,
            phase_percent: phase_percent?,
            retrigger: retrigger?,
        };
        if let Some(beats) = &lfo.rate_beats {
            let b = exact_beat(beats).expect("validated beat");
            if !b.is_positive() || b > BigRational::from_integer(64.into()) {
                ctx.value_error("rate_beats must be more than 0 and at most 64");
                return None;
            }
        }
        Some(lfo)
    }

    /// Beats a cycle takes, when the rate is in beats.
    pub fn beats_exact(&self) -> Option<BigRational> {
        self.rate_beats.as_ref().map(exact)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.str("shape", self.shape.as_str(), "sine");
        o.float("rate_hz", self.rate_hz, 1.0);
        o.opt("rate_beats", self.rate_beats.as_ref().map(Beat::to_value));
        o.float("phase_percent", self.phase_percent, 0.0);
        o.bool("retrigger", self.retrigger, false);
        o.done()
    }
}

/// An entry of the Synth's modulation matrix: a source moving a target by
/// `amount` at full modulation, in the target's unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Modulation {
    pub source: String,
    pub target: String,
    pub amount: f64,
}

impl Modulation {
    const FIELDS: &'static [&'static str] = &["source", "target", "amount"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Modulation> {
        let f = Fields::of(ctx, x, "Modulation", Self::FIELDS)?;
        let before = ctx.count();
        let source = f.req(ctx, "source", v::string);
        let target = f.req(ctx, "target", v::string);
        let amount = f.req(ctx, "amount", |c, x| v::float(c, x, Bounds::ge_le("-100", "100")));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Modulation {
            source: source?,
            target: target?,
            amount: amount?,
        })
    }

    pub fn dump(&self, _saved: bool) -> Value {
        let mut o = Out::new(false);
        o.req("source", Value::str(&self.source));
        o.req("target", Value::str(&self.target));
        o.req("amount", Value::Float(self.amount));
        o.done()
    }
}

/// How the Synth places its voices across the stereo field, by
/// `width_percent`: each note on the other side from the last, by its
/// pitch, or at a random place from the seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidthMode {
    Alternate,
    Pitch,
    Random,
}

impl WidthMode {
    pub const NAMES: [&'static str; 3] = ["alternate", "pitch", "random"];

    pub fn as_str(self) -> &'static str {
        match self {
            WidthMode::Alternate => "alternate",
            WidthMode::Pitch => "pitch",
            WidthMode::Random => "random",
        }
    }

    fn from_str(s: &str) -> WidthMode {
        match s {
            "pitch" => WidthMode::Pitch,
            "random" => WidthMode::Random,
            _ => WidthMode::Alternate,
        }
    }
}

/// The Synth: a polyphonic synthesizer whose whole sound is this mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct Synth {
    /// The name of the patch the sound came from; nothing reads it.
    pub patch: Option<String>,
    /// 1 to 16; 1 is monophonic.
    pub voices: i64,
    /// How long a new note slides from the last one's pitch.
    pub glide_ms: f64,
    /// How much a note's velocity moves its level: 100 is linear, 0 none.
    pub velocity_percent: f64,
    /// How far the voices are placed across the stereo field, either side
    /// of each oscillator's pan: 0 keeps every note where its oscillators
    /// are, 100 reaches the edges.
    pub width_percent: f64,
    /// Where each note lands within the width.
    pub width_mode: WidthMode,
    /// What random phases and the `random` source come from.
    pub seed: i64,
    /// One to four, by an ID the patch chooses, played in this order.
    pub oscillators: IndexMap<String, Oscillator>,
    pub filter: SynthFilter,
    /// `amp` is always there and shapes the level; up to three more.
    pub envelopes: IndexMap<String, SynthEnvelope>,
    /// Up to four.
    pub lfos: IndexMap<String, Lfo>,
    pub modulation: Vec<Modulation>,
    /// Up to eight knobs, 0 to 100, that do nothing but through the matrix.
    pub macros: IndexMap<String, f64>,
    /// The patch's own effects, the song's effect kinds in a chain run on
    /// the sum of the voices before the track's inserts. A compressor here
    /// has no sidechain.
    pub effects: Vec<Effect>,
}

impl Synth {
    const FIELDS: &'static [&'static str] = &[
        "patch", "voices", "glide_ms", "velocity_percent", "width_percent", "width_mode", "seed", "oscillators", "filter",
        "envelopes", "lfos", "modulation", "macros", "effects",
    ];
    pub const MAX_OSCILLATORS: usize = 4;
    pub const MAX_ENVELOPES: usize = 4;
    pub const MAX_LFOS: usize = 4;
    pub const MAX_MACROS: usize = 8;
    pub const MAX_MODULATION: usize = 32;

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Synth> {
        let f = Fields::of(ctx, x, "Synth", Self::FIELDS)?;
        let before = ctx.count();
        let patch = f.opt(ctx, "patch", None, opt_string);
        let voices = f.opt(ctx, "voices", 8, |c, x| v::int(c, x, Bounds::ge_le("1", "16")));
        let glide_ms = f.opt(ctx, "glide_ms", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "5000")));
        let velocity_percent = f.opt(ctx, "velocity_percent", 100.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let width_percent = f.opt(ctx, "width_percent", 0.0, |c, x| v::float(c, x, Bounds::ge_le("0", "100")));
        let width_mode = f.opt(ctx, "width_mode", WidthMode::Alternate, |c, x| {
            v::literal_str(c, x, &WidthMode::NAMES).map(WidthMode::from_str)
        });
        let seed = f.opt(ctx, "seed", 0, |c, x| v::int(c, x, Bounds::ge_le("0", "4294967295")));
        let oscillators = f.req(ctx, "oscillators", |c, x| id_dict(c, x, Oscillator::validate));
        let filter = f.opt(ctx, "filter", SynthFilter::default(), SynthFilter::validate);
        let envelopes = f.opt(ctx, "envelopes", IndexMap::new(), |c, x| id_dict(c, x, SynthEnvelope::validate));
        let lfos = f.opt(ctx, "lfos", IndexMap::new(), |c, x| id_dict(c, x, Lfo::validate));
        let modulation = f.opt(ctx, "modulation", Vec::new(), |c, x| {
            v::list(c, x, 0, Some(Self::MAX_MODULATION), Modulation::validate)
        });
        let macros = f.opt(ctx, "macros", IndexMap::new(), |c, x| {
            id_dict(c, x, |c, x| v::float(c, x, Bounds::ge_le("0", "100")))
        });
        let effects = effects_field(ctx, &f);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let mut synth = Synth {
            patch: patch?,
            voices: voices?,
            glide_ms: glide_ms?,
            velocity_percent: velocity_percent?,
            width_percent: width_percent?,
            width_mode: width_mode?,
            seed: seed?,
            oscillators: oscillators?,
            filter: filter?,
            envelopes: envelopes?,
            lfos: lfos?,
            modulation: modulation?,
            macros: macros?,
            effects: effects?,
        };
        // The amp envelope is always there, first.
        if !synth.envelopes.contains_key("amp") {
            synth.envelopes.shift_insert(0, "amp".into(), SynthEnvelope::default());
        }
        let check = || -> Result<(), String> {
            let count = |what: &str, n: usize, least: usize, most: usize| {
                if n < least || n > most {
                    return Err(format!("A synth has {least} to {most} {what}, not {n}"));
                }
                Ok(())
            };
            count("oscillators", synth.oscillators.len(), 1, Self::MAX_OSCILLATORS)?;
            count("envelopes", synth.envelopes.len(), 1, Self::MAX_ENVELOPES)?;
            count("LFOs", synth.lfos.len(), 0, Self::MAX_LFOS)?;
            count("macros", synth.macros.len(), 0, Self::MAX_MACROS)?;
            if let Some(e) = synth.effects.iter().find(|e| e.sidechain().is_some()) {
                return Err(format!(
                    "A {} inside a patch has no sidechain ({}): the patch's effects hear only the synth",
                    e.kind(),
                    e.sidechain().unwrap_or_default()
                ));
            }
            if synth.effects.iter().any(|e| matches!(e, Effect::Analyzer(_))) {
                return Err("An analyzer is not offered inside a patch: put it on the track's own chain, where the app draws it".into());
            }
            if synth.effects.iter().any(|e| matches!(e, Effect::Rack(_))) {
                return Err("A rack is not offered inside a patch: the patch's chain is the synth's own; put the rack on the track's chain".into());
            }
            if synth.effects.iter().any(|e| matches!(e, Effect::Device(_))) {
                return Err("A device of your own is not offered inside a patch: put it on the track's own chain".into());
            }
            let ids: Vec<&str> = synth.effects.iter().filter_map(Effect::id).filter(|i| !i.is_empty()).collect();
            if ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
                return Err("The patch's effect IDs must be unique".into());
            }
            rules::synth_references(&synth)
        };
        if let Err(msg) = check() {
            ctx.value_error(msg);
            return None;
        }
        Some(synth)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.opt("patch", opt_str(&self.patch));
        o.int("voices", self.voices, 8);
        o.float("glide_ms", self.glide_ms, 0.0);
        o.float("velocity_percent", self.velocity_percent, 100.0);
        o.float("width_percent", self.width_percent, 0.0);
        o.str("width_mode", self.width_mode.as_str(), "alternate");
        o.int("seed", self.seed, 0);
        o.req("oscillators", str_map(&self.oscillators, saved, Oscillator::dump));
        let filter = self.filter.dump(saved);
        if !(saved && self.filter == SynthFilter::default()) {
            o.req("filter", filter);
        }
        // The plain amp envelope alone is what a patch has when it says nothing.
        let plain_amp = self.envelopes.len() == 1 && self.envelopes.get("amp") == Some(&SynthEnvelope::default());
        if !(saved && plain_amp) {
            o.coll("envelopes", str_map(&self.envelopes, saved, SynthEnvelope::dump));
        }
        o.coll("lfos", str_map(&self.lfos, saved, Lfo::dump));
        o.coll("modulation", list(&self.modulation, saved, Modulation::dump));
        o.coll(
            "macros",
            Value::Dict(self.macros.iter().map(|(k, x)| (Key::str(k), Value::Float(*x))).collect()),
        );
        o.coll("effects", list(&self.effects, saved, Effect::dump));
        o.done()
    }
}

impl Default for Synth {
    /// The plain saw: one oscillator, the filter open, the plain envelope.
    fn default() -> Self {
        let mut oscillators = IndexMap::new();
        oscillators.insert("a".to_string(), Oscillator::default());
        let mut envelopes = IndexMap::new();
        envelopes.insert("amp".to_string(), SynthEnvelope::default());
        Synth {
            patch: None,
            voices: 8,
            glide_ms: 0.0,
            velocity_percent: 100.0,
            width_percent: 0.0,
            width_mode: WidthMode::Alternate,
            seed: 0,
            oscillators,
            filter: SynthFilter::default(),
            envelopes,
            lfos: IndexMap::new(),
            modulation: Vec::new(),
            macros: IndexMap::new(),
            effects: Vec::new(),
        }
    }
}

/// `dict[ID, T]`: a mapping whose keys are IDs, as a synth's parts are.
fn id_dict<T>(ctx: &mut Ctx, x: &Value, item: impl FnMut(&mut Ctx, &Value) -> Option<T>) -> Option<IndexMap<String, T>> {
    let out = v::str_dict(ctx, x, item)?;
    if let Some(bad) = out.keys().find(|k| !ID_RE.is_match(k)) {
        ctx.value_error(format!("{} is not an ID; use letters, digits, - and _, starting with a letter", crate::pyfmt::str_repr(bad)));
        return None;
    }
    Some(out)
}

/// A MIDI effect: a device before a MIDI track's instrument that changes
/// the notes as they play, in the schedule, so playback and export play the
/// same notes. The notes in the clips stay as written; the piano roll's
/// previews and `daw midi export` are the notes as written too.
#[derive(Clone, Debug)]
pub enum MidiEffect {
    Arpeggiator(Arpeggiator),
    Chord(Chord),
    Scale(Scale),
    Velocity(Velocity),
    /// A device of the person's own whose manifest's kind is `midi`, by its
    /// slug, as `{type: device, name, version, fields}`: the host runs its
    /// code on the notes and the schedule plays what it made
    /// (`Midi::made`).
    Device(Device),
}

/// The built-in MIDI effect kinds; `device` names one of the person's own.
pub const MIDI_EFFECT_TYPES: [&str; 4] = ["arpeggiator", "chord", "scale", "velocity"];

/// The most MIDI effects a track holds.
pub const MAX_MIDI_CHAIN: usize = 16;

/// An arpeggiator's rates: note values on the song's grid, `T` a triplet
/// and `D` dotted, each with its length in quarter-note beats.
pub const ARP_RATES: [(&str, (i64, i64)); 12] = [
    ("1/1", (4, 1)),
    ("1/2", (2, 1)),
    ("1/4", (1, 1)),
    ("1/4T", (2, 3)),
    ("1/8", (1, 2)),
    ("1/8D", (3, 4)),
    ("1/8T", (1, 3)),
    ("1/16", (1, 4)),
    ("1/16D", (3, 8)),
    ("1/16T", (1, 6)),
    ("1/32", (1, 8)),
    ("1/32T", (1, 12)),
];

pub const ARP_RATE_NAMES: [&str; 12] = ["1/1", "1/2", "1/4", "1/4T", "1/8", "1/8D", "1/8T", "1/16", "1/16D", "1/16T", "1/32", "1/32T"];

/// The orders an arpeggiator walks the held notes in.
pub const ARP_ORDERS: [&str; 8] = ["up", "down", "up_down", "down_up", "converge", "diverge", "played", "random"];

/// An arpeggiator: the notes held at each step of a grid of `rate` played
/// one at a time in `order`, over `octaves`, each `gate_percent` of a step
/// long and no longer than the note it came from. The grid is the song's,
/// from beat 0; the pattern starts over when a note begins, and a note
/// shorter than a step that no step falls on is not heard.
#[derive(Clone, Debug)]
pub struct Arpeggiator {
    pub id: Option<String>,
    pub rate: String,
    pub order: String,
    pub octaves: i64,
    pub gate_percent: f64,
    /// Which notes `random` picks; the same seed picks the same notes.
    pub seed: i64,
    pub bypass: bool,
}

impl Arpeggiator {
    /// The step, in quarter-note beats.
    pub fn step(&self) -> num_rational::BigRational {
        let (n, d) = ARP_RATES.iter().find(|(name, _)| *name == self.rate).map_or((1, 4), |(_, b)| *b);
        num_rational::BigRational::new(n.into(), d.into())
    }
}

/// A chord: each note played with up to six more at `shift_1` to
/// `shift_6` semitones from it; 0 is off.
#[derive(Clone, Debug)]
pub struct Chord {
    pub id: Option<String>,
    pub shifts: [i64; 6],
    pub bypass: bool,
}

pub const SCALE_ROOTS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The scales, each as semitones from the root.
pub const SCALES: [(&str, &[i64]); 14] = [
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("harmonic_minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic_minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("major_pentatonic", &[0, 2, 4, 7, 9]),
    ("minor_pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("whole_tone", &[0, 2, 4, 6, 8, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

pub const SCALE_NAMES: [&str; 14] = [
    "major", "minor", "harmonic_minor", "melodic_minor", "dorian", "phrygian", "lydian", "mixolydian", "locrian",
    "major_pentatonic", "minor_pentatonic", "blues", "whole_tone", "chromatic",
];

/// A scale: each note moved to the nearest note of `scale` on `root`, a
/// note halfway between two going down, then moved by `transpose` semitones.
#[derive(Clone, Debug)]
pub struct Scale {
    pub id: Option<String>,
    pub root: String,
    pub scale: String,
    pub transpose: i64,
    pub bypass: bool,
}

impl Scale {
    /// The root as a pitch class, 0 for C.
    pub fn root_class(&self) -> i64 {
        SCALE_ROOTS.iter().position(|r| *r == self.root).unwrap_or(0) as i64
    }

    /// The scale's semitones from the root.
    pub fn degrees(&self) -> &'static [i64] {
        SCALES.iter().find(|(name, _)| *name == self.scale).map_or(SCALES[0].1, |(_, d)| d)
    }
}

/// A velocity: each note's velocity scaled by `scale_percent`, moved by
/// `offset`, spread by up to `random` either way, and held between `min`
/// and `max`.
#[derive(Clone, Debug)]
pub struct Velocity {
    pub id: Option<String>,
    pub offset: i64,
    pub scale_percent: f64,
    pub random: i64,
    /// Which way each note's spread goes; the same seed spreads the same.
    pub seed: i64,
    pub min: i64,
    pub max: i64,
    pub bypass: bool,
}

impl PartialEq for MidiEffect {
    fn eq(&self, other: &MidiEffect) -> bool {
        crate::value::py_eq(&self.dump(false), &other.dump(false))
    }
}

impl MidiEffect {
    pub fn kind(&self) -> &'static str {
        match self {
            MidiEffect::Arpeggiator(_) => "arpeggiator",
            MidiEffect::Chord(_) => "chord",
            MidiEffect::Scale(_) => "scale",
            MidiEffect::Velocity(_) => "velocity",
            MidiEffect::Device(_) => "device",
        }
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            MidiEffect::Arpeggiator(e) => e.id.as_deref(),
            MidiEffect::Chord(e) => e.id.as_deref(),
            MidiEffect::Scale(e) => e.id.as_deref(),
            MidiEffect::Velocity(e) => e.id.as_deref(),
            MidiEffect::Device(e) => e.id.as_deref(),
        }
    }

    pub fn bypass(&self) -> bool {
        match self {
            MidiEffect::Arpeggiator(e) => e.bypass,
            MidiEffect::Chord(e) => e.bypass,
            MidiEffect::Scale(e) => e.bypass,
            MidiEffect::Velocity(e) => e.bypass,
            MidiEffect::Device(e) => e.bypass,
        }
    }

    /// The discriminated union on `type`.
    fn validate(ctx: &mut Ctx, x: &Value) -> Option<MidiEffect> {
        let Value::Dict(d) = x else {
            ctx.error("model_attributes_type", "Input should be a valid dictionary or object to extract fields from");
            return None;
        };
        let Some(tag) = d.get(&Key::str("type")) else {
            ctx.error("union_tag_not_found", "Unable to extract tag using discriminator 'type'");
            return None;
        };
        let kind = match tag {
            Value::Str(s) if MIDI_EFFECT_TYPES.contains(&s.as_str()) || s == "device" => s.clone(),
            Value::Str(s) if EFFECT_TYPES.contains(&s.as_str()) => {
                ctx.error(
                    "union_tag_invalid",
                    format!("{s} is an audio effect: it goes under effects, after the instrument; midi_effects take 'arpeggiator', 'chord', 'scale', 'velocity', 'device'"),
                );
                return None;
            }
            other => {
                ctx.error(
                    "union_tag_invalid",
                    format!(
                        "Input tag '{}' found using 'type' does not match any of the expected tags: 'arpeggiator', 'chord', 'scale', 'velocity', 'device'",
                        crate::value::py_str(other)
                    ),
                );
                return None;
            }
        };
        ctx.at(Loc::Key(kind.clone()), |c| Self::member(c, x, &kind))
    }

    fn member(ctx: &mut Ctx, x: &Value, kind: &str) -> Option<MidiEffect> {
        let before = ctx.count();
        let fields: &'static [&'static str] = match kind {
            "arpeggiator" => &["type", "id", "rate", "order", "octaves", "gate_percent", "seed", "bypass"],
            "chord" => &["type", "id", "shift_1", "shift_2", "shift_3", "shift_4", "shift_5", "shift_6", "bypass"],
            "scale" => &["type", "id", "root", "scale", "transpose", "bypass"],
            "device" => &["type", "id", "name", "version", "fields", "bypass"],
            _ => &["type", "id", "offset", "scale_percent", "random", "seed", "min", "max", "bypass"],
        };
        let f = Fields::member(x, fields);
        let id = f.opt(ctx, "id", None, opt_id);
        let int = |ctx: &mut Ctx, name: &str, default: i64, b: Bounds| f.opt(ctx, name, default, |c, x| v::int(c, x, b));
        let bypass = f.opt(ctx, "bypass", false, v::boolean);
        let effect = match kind {
            "arpeggiator" => {
                let rate = f.opt(ctx, "rate", "1/16", |c, x| v::literal_str(c, x, &ARP_RATE_NAMES));
                let order = f.opt(ctx, "order", "up", |c, x| v::literal_str(c, x, &ARP_ORDERS));
                let octaves = int(ctx, "octaves", 1, Bounds::ge_le("1", "4"));
                let gate_percent = f.opt(ctx, "gate_percent", 50.0, |c, x| v::float(c, x, Bounds::ge_le("1", "200")));
                let seed = int(ctx, "seed", 0, Bounds::ge_le("0", "4294967295"));
                (|| {
                    Some(MidiEffect::Arpeggiator(Arpeggiator {
                        id: id?,
                        rate: rate?.to_string(),
                        order: order?.to_string(),
                        octaves: octaves?,
                        gate_percent: gate_percent?,
                        seed: seed?,
                        bypass: bypass?,
                    }))
                })()
            }
            "chord" => {
                let mut shifts = [Some(0); 6];
                for (i, s) in shifts.iter_mut().enumerate() {
                    *s = int(ctx, &format!("shift_{}", i + 1), 0, Bounds::ge_le("-36", "36"));
                }
                (|| {
                    let mut out = [0; 6];
                    for (o, s) in out.iter_mut().zip(shifts) {
                        *o = s?;
                    }
                    Some(MidiEffect::Chord(Chord { id: id?, shifts: out, bypass: bypass? }))
                })()
            }
            "scale" => {
                let root = f.opt(ctx, "root", "C", |c, x| v::literal_str(c, x, &SCALE_ROOTS));
                let scale = f.opt(ctx, "scale", "major", |c, x| v::literal_str(c, x, &SCALE_NAMES));
                let transpose = int(ctx, "transpose", 0, Bounds::ge_le("-36", "36"));
                (|| {
                    Some(MidiEffect::Scale(Scale {
                        id: id?,
                        root: root?.to_string(),
                        scale: scale?.to_string(),
                        transpose: transpose?,
                        bypass: bypass?,
                    }))
                })()
            }
            "device" => {
                let name = f.req(ctx, "name", |c, x| v::pattern(c, x, &DEVICE_SLUG_RE, DEVICE_SLUG));
                let version = f.opt(ctx, "version", None, opt_string);
                let fields = f.opt(ctx, "fields", IndexMap::new(), device_fields);
                (|| {
                    let fields = fields?;
                    if !device_field_names(ctx, &fields) {
                        return None;
                    }
                    Some(MidiEffect::Device(Device {
                        id: id?,
                        name: name?,
                        version: version?,
                        fields,
                        bypass: bypass?,
                    }))
                })()
            }
            _ => {
                let offset = int(ctx, "offset", 0, Bounds::ge_le("-127", "127"));
                let scale_percent = f.opt(ctx, "scale_percent", 100.0, |c, x| v::float(c, x, Bounds::ge_le("0", "400")));
                let random = int(ctx, "random", 0, Bounds::ge_le("0", "127"));
                let seed = int(ctx, "seed", 0, Bounds::ge_le("0", "4294967295"));
                let min = int(ctx, "min", 1, Bounds::ge_le("1", "127"));
                let max = int(ctx, "max", 127, Bounds::ge_le("1", "127"));
                (|| {
                    let (min, max) = (min?, max?);
                    if min > max {
                        ctx.value_error("A velocity's min is at most its max");
                        return None;
                    }
                    Some(MidiEffect::Velocity(Velocity {
                        id: id?,
                        offset: offset?,
                        scale_percent: scale_percent?,
                        random: random?,
                        seed: seed?,
                        min,
                        max,
                        bypass: bypass?,
                    }))
                })()
            }
        };
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        effect
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("type", Value::str(self.kind()));
        o.opt("id", self.id().map(Value::str));
        match self {
            MidiEffect::Arpeggiator(e) => {
                o.str("rate", &e.rate, "1/16");
                o.str("order", &e.order, "up");
                o.int("octaves", e.octaves, 1);
                o.float("gate_percent", e.gate_percent, 50.0);
                o.int("seed", e.seed, 0);
            }
            MidiEffect::Chord(e) => {
                for (i, s) in e.shifts.iter().enumerate() {
                    o.int(&format!("shift_{}", i + 1), *s, 0);
                }
            }
            MidiEffect::Scale(e) => {
                o.str("root", &e.root, "C");
                o.str("scale", &e.scale, "major");
                o.int("transpose", e.transpose, 0);
            }
            MidiEffect::Velocity(e) => {
                o.int("offset", e.offset, 0);
                o.float("scale_percent", e.scale_percent, 100.0);
                o.int("random", e.random, 0);
                o.int("seed", e.seed, 0);
                o.int("min", e.min, 1);
                o.int("max", e.max, 127);
            }
            MidiEffect::Device(e) => {
                o.req("name", Value::str(&e.name));
                o.opt("version", e.version.as_deref().map(Value::str));
                o.coll("fields", Value::Dict(e.fields.iter().map(|(k, v)| (Key::str(k), v.to_value())).collect()));
            }
        }
        o.bool("bypass", self.bypass(), false);
        o.done()
    }
}

/// A device's fields by name, each a number, a switch or a choice.
fn device_fields(ctx: &mut Ctx, x: &Value) -> Option<IndexMap<String, FieldValue>> {
    v::str_dict(ctx, x, |c, x| match x {
        Value::Float(n) => Some(FieldValue::Number(*n)),
        Value::Int(n) => Some(FieldValue::Number(n.to_f64().unwrap_or(0.0))),
        Value::Bool(b) => Some(FieldValue::Flag(*b)),
        Value::Str(s) => Some(FieldValue::Text(s.clone())),
        _ => {
            c.error("value_error", "Value error, a device's field is a number, true or false, or a choice");
            None
        }
    })
}

/// Whether every field is named as a manifest names fields; says the first
/// that is not.
fn device_field_names(ctx: &mut Ctx, fields: &IndexMap<String, FieldValue>) -> bool {
    match fields.keys().find(|k| !DEVICE_FIELD_RE.is_match(k)) {
        Some(bad) => {
            ctx.value_error(format!("device field {bad}: a field's name is lowercase letters, digits and underscores, starting with a letter"));
            false
        }
        None => true,
    }
}

/// What a MIDI track's notes play: a sampler, the Synth, or an instrument
/// of the person's own.
#[derive(Clone, Debug)]
pub enum Instrument {
    Sampler(Sampler),
    Synth(Synth),
    /// A device of the person's own whose manifest's kind is `instrument`,
    /// by its slug, as `{device: {name, version, fields}}`; it has no ID and
    /// is not bypassed, so those stay unset.
    Device(Device),
}

impl Device {
    const INSTRUMENT_FIELDS: &'static [&'static str] = &["name", "version", "fields"];

    /// An instrument of the person's own, as a MIDI track's `instrument`
    /// holds it under `device`.
    fn validate_instrument(ctx: &mut Ctx, x: &Value) -> Option<Device> {
        let f = Fields::of(ctx, x, "PluginInstrument", Self::INSTRUMENT_FIELDS)?;
        let name = f.req(ctx, "name", |c, x| v::pattern(c, x, &DEVICE_SLUG_RE, DEVICE_SLUG));
        let version = f.opt(ctx, "version", None, opt_string);
        let fields = f.opt(ctx, "fields", IndexMap::new(), device_fields);
        f.finish(ctx);
        let fields = fields?;
        if !device_field_names(ctx, &fields) {
            return None;
        }
        Some(Device {
            id: None,
            name: name?,
            version: version?,
            fields,
            bypass: false,
        })
    }

    fn dump_instrument(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("name", Value::str(&self.name));
        o.opt("version", self.version.as_deref().map(Value::str));
        o.coll("fields", Value::Dict(self.fields.iter().map(|(k, v)| (Key::str(k), v.to_value())).collect()));
        o.done()
    }
}

impl Instrument {
    const FIELDS: &'static [&'static str] = &["sampler", "synth", "device"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Instrument> {
        let f = Fields::of(ctx, x, "Instrument", Self::FIELDS)?;
        let before = ctx.count();
        let sampler = f.opt(ctx, "sampler", None, |c, x| v::optional(c, x, Sampler::validate));
        let synth = f.opt(ctx, "synth", None, |c, x| v::optional(c, x, Synth::validate));
        let device = f.opt(ctx, "device", None, |c, x| v::optional(c, x, Device::validate_instrument));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        match (sampler?, synth?, device?) {
            (Some(s), None, None) => Some(Instrument::Sampler(s)),
            (None, Some(s), None) => Some(Instrument::Synth(s)),
            (None, None, Some(d)) => Some(Instrument::Device(d)),
            (None, None, None) => {
                ctx.value_error("An instrument is a sampler, a synth or a device");
                None
            }
            _ => {
                ctx.value_error("An instrument is one of a sampler, a synth or a device");
                None
            }
        }
    }

    /// An instrument from a value on its own, as validation reads it: for
    /// what checks an instrument before the song around it is validated.
    pub fn parse(x: &Value) -> Result<Instrument, crate::validate::ValidationError> {
        let mut ctx = Ctx::default();
        match Self::validate(&mut ctx, x) {
            Some(i) if ctx.errors.is_empty() => Ok(i),
            _ => Err(crate::validate::ValidationError { errors: ctx.errors }),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Instrument::Sampler(_) => "sampler",
            Instrument::Synth(_) => "synth",
            Instrument::Device(_) => "device",
        }
    }

    pub fn sampler(&self) -> Option<&Sampler> {
        match self {
            Instrument::Sampler(s) => Some(s),
            _ => None,
        }
    }

    pub fn synth(&self) -> Option<&Synth> {
        match self {
            Instrument::Synth(s) => Some(s),
            _ => None,
        }
    }

    pub fn device(&self) -> Option<&Device> {
        match self {
            Instrument::Device(d) => Some(d),
            _ => None,
        }
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        match self {
            Instrument::Sampler(s) => {
                o.req("sampler", s.dump(saved));
                o.opt("synth", None);
                o.opt("device", None);
            }
            Instrument::Synth(s) => {
                o.opt("sampler", None);
                o.req("synth", s.dump(saved));
                o.opt("device", None);
            }
            Instrument::Device(d) => {
                o.opt("sampler", None);
                o.opt("synth", None);
                o.req("device", d.dump_instrument(saved));
            }
        }
        o.done()
    }
}

/// What a MIDI track has in place of pads, pattern clips and audio clips.
#[derive(Clone, Debug, Default)]
pub struct Midi {
    /// None plays nothing; the notes are kept.
    pub instrument: Option<Instrument>,
    pub clips: Vec<NoteClip>,
    /// The devices before the instrument, in order, that change the notes
    /// as they play; written as `midi_effects`.
    pub midi_effects: Vec<MidiEffect>,
    /// What the host made of the notes for each device of the person's own
    /// among `midi_effects`, by its place; never written, and set only on
    /// the copy of a song a compile or a reader plays. A device without
    /// one, or whose input is not what it was made from, passes the notes
    /// through.
    pub made: std::collections::BTreeMap<usize, std::sync::Arc<crate::midi_effects::Made>>,
}

impl Midi {
    pub fn sampler(&self) -> Option<&Sampler> {
        self.instrument.as_ref().and_then(Instrument::sampler)
    }

    pub fn synth(&self) -> Option<&Synth> {
        self.instrument.as_ref().and_then(Instrument::synth)
    }

    /// The instrument of the person's own the notes play, if they play one.
    pub fn device(&self) -> Option<&Device> {
        self.instrument.as_ref().and_then(Instrument::device)
    }

    /// The MIDI effects of the person's own, each with its place among
    /// `midi_effects`.
    pub fn devices(&self) -> impl Iterator<Item = (usize, &Device)> {
        self.midi_effects.iter().enumerate().filter_map(|(i, e)| match e {
            MidiEffect::Device(d) => Some((i, d)),
            _ => None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    Highpass,
    Lowpass,
}

#[derive(Clone, Debug)]
pub struct Filter {
    pub id: Option<String>,
    pub mode: FilterMode,
    pub cutoff_hz: f64,
    pub slope_db_per_octave: i64,
    pub bypass: bool,
}

/// The shape of an equalizer band: a bell or a shelf with a gain, or a
/// highpass or lowpass with a slope, which has no gain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BandShape {
    Bell,
    LowShelf,
    HighShelf,
    Highpass,
    Lowpass,
}

impl BandShape {
    pub const NAMES: [&'static str; 5] = ["bell", "low_shelf", "high_shelf", "highpass", "lowpass"];

    pub fn as_str(self) -> &'static str {
        match self {
            BandShape::Bell => "bell",
            BandShape::LowShelf => "low_shelf",
            BandShape::HighShelf => "high_shelf",
            BandShape::Highpass => "highpass",
            BandShape::Lowpass => "lowpass",
        }
    }

    /// Whether the band cuts past a frequency rather than raising or
    /// lowering a region: its `slope_db_per_octave` counts and its
    /// `gain_db` does not.
    pub fn is_pass(self) -> bool {
        matches!(self, BandShape::Highpass | BandShape::Lowpass)
    }
}

/// One band of an equalizer. A bell or a shelf has a gain at its frequency,
/// with `q` its width or its slope; a highpass or a lowpass cuts past its
/// frequency at `slope_db_per_octave`, with `q` the resonance at its corner,
/// 0.71 being flat. The field a shape has no use for is kept and ignored.
/// A bell or a shelf with `dynamic_db` moves its gain by up to that much
/// while what it hears of its own frequencies passes `threshold_db`.
#[derive(Clone, Debug)]
pub struct EqBand {
    pub shape: BandShape,
    pub freq_hz: f64,
    pub gain_db: f64,
    pub q: f64,
    pub slope_db_per_octave: i64,
    pub dynamic_db: Option<f64>,
    pub threshold_db: f64,
}

impl EqBand {
    const FIELDS: &'static [&'static str] = &["shape", "freq_hz", "gain_db", "q", "slope_db_per_octave", "dynamic_db", "threshold_db"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<EqBand> {
        let f = Fields::of(ctx, x, "EqBand", Self::FIELDS)?;
        let before = ctx.count();
        let shape = f.req(ctx, "shape", |c, x| {
            v::literal_str(c, x, &BandShape::NAMES).map(|s| match s {
                "bell" => BandShape::Bell,
                "low_shelf" => BandShape::LowShelf,
                "high_shelf" => BandShape::HighShelf,
                "highpass" => BandShape::Highpass,
                _ => BandShape::Lowpass,
            })
        });
        let freq_hz = f.req(ctx, "freq_hz", |c, x| v::float(c, x, Bounds::ge_le("20", "20000")));
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-24", "24")));
        let q = f.opt(ctx, "q", 0.71, |c, x| v::float(c, x, Bounds::ge_le("0.1", "18")));
        let slope = f.opt(ctx, "slope_db_per_octave", 12, |c, x| v::literal_int(c, x, &[12, 24, 36, 48]));
        let dynamic_db = f.opt(ctx, "dynamic_db", None, |c, x| v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("-24", "24"))));
        let threshold_db = f.opt(ctx, "threshold_db", -30.0, |c, x| v::float(c, x, Bounds::ge_le("-60", "0")));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(EqBand {
            shape: shape?,
            freq_hz: freq_hz?,
            gain_db: gain_db?,
            q: q?,
            slope_db_per_octave: slope?,
            dynamic_db: dynamic_db?,
            threshold_db: threshold_db?,
        })
    }

    /// Whether the band's gain follows what it hears: a bell's or a shelf's
    /// with `dynamic_db`. A pass's is kept and ignored, as its `gain_db` is.
    pub fn is_dynamic(&self) -> bool {
        self.dynamic_db.is_some() && !self.shape.is_pass()
    }

    /// The second-order sections the band runs as: one for a bell or a
    /// shelf, and the slope's order halved for a highpass or a lowpass.
    pub fn sections(&self) -> usize {
        if self.shape.is_pass() {
            (self.slope_db_per_octave / 12) as usize
        } else {
            1
        }
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("shape", Value::str(self.shape.as_str()));
        o.req("freq_hz", Value::Float(self.freq_hz));
        // Always written, as it was while it was required, so that a saved
        // song does not change.
        o.req("gain_db", Value::Float(self.gain_db));
        o.float("q", self.q, 0.71);
        o.int("slope_db_per_octave", self.slope_db_per_octave, 12);
        o.opt("dynamic_db", self.dynamic_db.map(Value::Float));
        o.float("threshold_db", self.threshold_db, -30.0);
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Eq {
    pub id: Option<String>,
    /// A gain after the bands, in dB.
    pub output_db: f64,
    pub bands: Vec<EqBand>,
    /// How fast the dynamic bands move and come back.
    pub attack_ms: f64,
    pub release_ms: f64,
    /// The track the dynamic bands hear in place of the input.
    pub sidechain: Option<String>,
    pub bypass: bool,
}

#[derive(Clone, Debug)]
pub struct Compressor {
    pub id: Option<String>,
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub knee_db: f64,
    pub makeup_db: f64,
    /// Which kind of compressor it behaves as: its detector, its curve, its
    /// release and its color.
    pub character: CompressorCharacter,
    /// A highpass on what the detector hears, the key or the input: the low
    /// end then drives the reduction less.
    pub detector_highpass_hz: Option<f64>,
    /// The compressed signal against the input, for parallel compression.
    pub mix_percent: f64,
    pub sidechain: Option<String>,
    pub bypass: bool,
}

#[derive(Clone, Debug)]
pub struct Limiter {
    pub id: Option<String>,
    pub ceiling_db: f64,
    pub release_ms: f64,
    pub lookahead_ms: f64,
    /// Whether the ceiling holds the level between the samples, as a
    /// render's report estimates it, and not the samples alone.
    pub true_peak: bool,
    pub bypass: bool,
}

/// A clipper: the signal driven by `drive_db` into a ceiling no sample
/// passes, with no look-ahead, the curve bending from `knee_db` under it and
/// applied at `oversample` times the song's rate.
#[derive(Clone, Debug)]
pub struct Clipper {
    pub id: Option<String>,
    pub ceiling_db: f64,
    pub drive_db: f64,
    pub knee_db: f64,
    pub oversample: i64,
    pub bypass: bool,
}

#[derive(Clone, Debug)]
pub struct Delay {
    pub id: Option<String>,
    pub time_beats: Beat,
    pub feedback_percent: f64,
    pub lowcut_hz: Option<f64>,
    pub highcut_hz: Option<f64>,
    pub ping_pong: bool,
    pub mix_percent: f64,
    pub bypass: bool,
}

impl Delay {
    pub fn time_exact(&self) -> BigRational {
        exact(&self.time_beats)
    }
}

#[derive(Clone, Debug)]
pub struct Reverb {
    pub id: Option<String>,
    pub space: ReverbSpace,
    pub decay_seconds: f64,
    pub predelay_ms: f64,
    pub damping_hz: f64,
    pub lowcut_hz: f64,
    pub width_percent: f64,
    pub mix_percent: f64,
    pub seed: i64,
    pub bypass: bool,
}

/// The kind of space a reverb's impulse response is made as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReverbSpace {
    /// An even wash of noise that decays from its first 3 ms, as every
    /// reverb was before the spaces.
    Diffuse,
    /// A hall: reflections spread over 80 ms, a tail that builds slowly and
    /// lows that last longer.
    Hall,
    /// A room: dense reflections in its first 30 ms, strong against a tail
    /// that starts at once.
    Room,
    /// A plate: no reflections, dense from the first frame, bright, its
    /// lows shorter.
    Plate,
    /// A chamber: reflections over 45 ms, a tail darker than a hall's with
    /// its middle lasting longest.
    Chamber,
    /// A spring: echoes of a round trip, each spread by dispersion, the highs
    /// first, bandlimited.
    Spring,
    /// A gated reverb: dense noise held for the decay time, then cut.
    Gated,
}

impl ReverbSpace {
    pub const NAMES: [&'static str; 7] = ["diffuse", "hall", "room", "plate", "chamber", "spring", "gated"];

    pub fn as_str(self) -> &'static str {
        match self {
            ReverbSpace::Diffuse => "diffuse",
            ReverbSpace::Hall => "hall",
            ReverbSpace::Room => "room",
            ReverbSpace::Plate => "plate",
            ReverbSpace::Chamber => "chamber",
            ReverbSpace::Spring => "spring",
            ReverbSpace::Gated => "gated",
        }
    }
}

/// The kind of compressor a `compressor` behaves as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompressorCharacter {
    /// A sample-peak detector, the curve as set and no color.
    Clean,
    /// An RMS detector: steadier on dense material, easier on a spike.
    Vca,
    /// The peak detector, and harmonics that grow as it takes more off.
    Fet,
    /// A release in two stages, slower the longer it has compressed, and a
    /// little even color.
    Opto,
    /// A ratio that rises with the level over the threshold, and even color
    /// that grows as it takes more off.
    VariMu,
}

impl CompressorCharacter {
    pub const NAMES: [&'static str; 5] = ["clean", "vca", "fet", "opto", "vari_mu"];

    pub fn as_str(self) -> &'static str {
        match self {
            CompressorCharacter::Clean => "clean",
            CompressorCharacter::Vca => "vca",
            CompressorCharacter::Fet => "fet",
            CompressorCharacter::Opto => "opto",
            CompressorCharacter::VariMu => "vari_mu",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SaturationMode {
    /// A soft clip, `tanh`: odd harmonics.
    Soft,
    /// A hard clip at full scale.
    Hard,
    /// An asymmetric curve: even harmonics too, as a valve's.
    Tube,
}

impl SaturationMode {
    pub const NAMES: [&'static str; 3] = ["soft", "hard", "tube"];

    pub fn as_str(self) -> &'static str {
        match self {
            SaturationMode::Soft => "soft",
            SaturationMode::Hard => "hard",
            SaturationMode::Tube => "tube",
        }
    }
}

/// Where a de-esser turns down what its detector hears over the threshold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeEsserMode {
    /// The top alone: a high shelf from `frequency_hz` up.
    Split,
    /// The whole signal.
    Wide,
}

impl DeEsserMode {
    pub const NAMES: [&'static str; 2] = ["split", "wide"];

    pub fn as_str(self) -> &'static str {
        match self {
            DeEsserMode::Split => "split",
            DeEsserMode::Wide => "wide",
        }
    }
}

/// A de-esser: the signal over `frequency_hz` heard against `threshold_db`,
/// and what passes it turned down, by `range_db` at most, in the top alone or
/// in all of it. `listen` plays what the detector hears.
#[derive(Clone, Debug)]
pub struct DeEsser {
    pub id: Option<String>,
    pub frequency_hz: f64,
    pub threshold_db: f64,
    pub range_db: f64,
    pub mode: DeEsserMode,
    pub listen: bool,
    pub bypass: bool,
}

/// A gate: what its detector hears, its input or a sidechain's key through
/// an optional highpass and lowpass, against `threshold_db`. It opens there,
/// stays open within `hysteresis_db` under it, and closes `hold_ms` after the
/// level falls further, turning the signal down by `range_db`; `attack_ms` and
/// `release_ms` are the times to open and close all the way.
#[derive(Clone, Debug)]
pub struct Gate {
    pub id: Option<String>,
    pub threshold_db: f64,
    pub range_db: f64,
    pub attack_ms: f64,
    pub hold_ms: f64,
    pub release_ms: f64,
    pub hysteresis_db: f64,
    pub detector_highpass_hz: Option<f64>,
    pub detector_lowpass_hz: Option<f64>,
    pub sidechain: Option<String>,
    pub bypass: bool,
}

/// A stereo chorus: each channel through a delay of `delay_ms` moved by
/// `depth_ms` either side at `rate_hz`, the right channel a quarter cycle
/// behind the left, mixed under the dry signal.
#[derive(Clone, Debug)]
pub struct Chorus {
    pub id: Option<String>,
    pub rate_hz: f64,
    pub depth_ms: f64,
    pub delay_ms: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// The low-frequency oscillator a tremolo, a phaser and a flanger share:
/// its rate in Hz or, when `rate_beats` is given, one cycle in so many beats
/// locked to the song's beats; its shape; where the left channel starts in
/// its cycle; and how far the right channel's cycle is behind the left's.
#[derive(Clone, Debug)]
pub struct Sweep {
    pub rate_hz: f64,
    pub rate_beats: Option<Beat>,
    pub shape: LfoShape,
    pub phase_percent: f64,
    pub stereo_phase_degrees: f64,
}

impl Sweep {
    /// Beats a cycle takes, when the rate is in beats.
    pub fn beats_exact(&self) -> Option<BigRational> {
        self.rate_beats.as_ref().map(exact)
    }

    /// Each kind's defaults: its rate in Hz and its stereo phase.
    pub fn defaults(kind: &str) -> (f64, f64) {
        match kind {
            "tremolo" => (4.0, 0.0),
            "phaser" => (0.5, 90.0),
            _ => (0.25, 90.0),
        }
    }

    fn dump(&self, kind: &str, o: &mut Out) {
        let (rate, stereo) = Sweep::defaults(kind);
        o.float("rate_hz", self.rate_hz, rate);
        o.opt("rate_beats", self.rate_beats.as_ref().map(Beat::to_value));
        o.str("shape", self.shape.as_str(), "sine");
        o.float("phase_percent", self.phase_percent, 0.0);
        o.float("stereo_phase_degrees", self.stereo_phase_degrees, stereo);
    }
}

/// A tremolo: the level turned down by up to `depth_percent` and up again
/// each cycle of its LFO. At 180 degrees between the sides, an auto-pan.
#[derive(Clone, Debug)]
pub struct Tremolo {
    pub id: Option<String>,
    pub sweep: Sweep,
    pub depth_percent: f64,
    pub bypass: bool,
}

/// A phaser: the signal through `stages` first-order allpasses turned to a
/// frequency its LFO moves from `low_hz` to `high_hz`, fed back and mixed
/// under the dry signal.
#[derive(Clone, Debug)]
pub struct Phaser {
    pub id: Option<String>,
    pub sweep: Sweep,
    pub low_hz: f64,
    pub high_hz: f64,
    pub stages: i64,
    pub feedback_percent: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// A flanger: the signal through a delay its LFO moves from `delay_ms` to
/// `delay_ms + depth_ms`, fed back and mixed under the dry signal.
#[derive(Clone, Debug)]
pub struct Flanger {
    pub id: Option<String>,
    pub sweep: Sweep,
    pub delay_ms: f64,
    pub depth_ms: f64,
    pub feedback_percent: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// Saturation: the signal driven by `drive_db` into a curve, trimmed by
/// `output_db` and mixed under the dry signal.
#[derive(Clone, Debug)]
pub struct Saturation {
    pub id: Option<String>,
    pub mode: SaturationMode,
    pub drive_db: f64,
    pub output_db: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// An overdrive: the signal driven by `drive_db` into a curve harder than
/// the saturation's soft one, a lowpass at `tone_hz` after it, trimmed by
/// `output_db` and mixed under the dry signal.
#[derive(Clone, Debug)]
pub struct Overdrive {
    pub id: Option<String>,
    pub drive_db: f64,
    pub tone_hz: f64,
    pub output_db: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// An amp's voicing: its gain stages, the bands its tone knobs turn and the
/// tone it has with them at 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AmpVoicing {
    /// One stage with headroom, a scooped middle and a bright top.
    Clean,
    /// Two stages that break up, the middle pushed.
    Crunch,
    /// Three stages, the lows cut before them, the middle scooped.
    Lead,
    /// One stage for a bass, the lows kept before it.
    Bass,
}

impl AmpVoicing {
    pub const NAMES: [&'static str; 4] = ["clean", "crunch", "lead", "bass"];

    pub fn as_str(self) -> &'static str {
        match self {
            AmpVoicing::Clean => "clean",
            AmpVoicing::Crunch => "crunch",
            AmpVoicing::Lead => "lead",
            AmpVoicing::Bass => "bass",
        }
    }
}

/// The speaker cabinet an amp plays through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AmpCabinet {
    /// The voicing's own: a 1x12 for clean, a 4x12 for crunch and lead, an
    /// 8x10 for bass.
    Matched,
    /// No cabinet: the amp's output as it is.
    None,
    /// One 12-inch speaker, open at the back.
    OneByTwelve,
    /// Two 12-inch speakers.
    TwoByTwelve,
    /// Four 12-inch speakers, closed at the back.
    FourByTwelve,
    /// A bass cabinet of eight 10-inch speakers.
    EightByTen,
}

impl AmpCabinet {
    pub const NAMES: [&'static str; 6] = ["matched", "none", "1x12", "2x12", "4x12", "8x10"];

    pub fn as_str(self) -> &'static str {
        match self {
            AmpCabinet::Matched => "matched",
            AmpCabinet::None => "none",
            AmpCabinet::OneByTwelve => "1x12",
            AmpCabinet::TwoByTwelve => "2x12",
            AmpCabinet::FourByTwelve => "4x12",
            AmpCabinet::EightByTen => "8x10",
        }
    }

    /// The cabinet a voicing plays through, `matched` resolved.
    pub fn resolved(self, voicing: AmpVoicing) -> AmpCabinet {
        match (self, voicing) {
            (AmpCabinet::Matched, AmpVoicing::Clean) => AmpCabinet::OneByTwelve,
            (AmpCabinet::Matched, AmpVoicing::Bass) => AmpCabinet::EightByTen,
            (AmpCabinet::Matched, _) => AmpCabinet::FourByTwelve,
            (c, _) => c,
        }
    }
}

/// An amp: the signal driven by `gain_db` through a voicing's gain stages,
/// its bass, middle and treble, a speaker cabinet, trimmed by `output_db`,
/// the dry signal under it below `clean_below_hz` when given, and mixed
/// under the dry signal.
#[derive(Clone, Debug)]
pub struct Amp {
    pub id: Option<String>,
    pub voicing: AmpVoicing,
    pub gain_db: f64,
    pub bass_db: f64,
    pub mid_db: f64,
    pub treble_db: f64,
    pub cabinet: AmpCabinet,
    pub clean_below_hz: Option<f64>,
    pub output_db: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// Which band an exciter makes its harmonics of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExciterBand {
    /// What lies above its frequency, for a top that is clearer.
    Above,
    /// What lies under it, whose upper harmonics are added over it, for a
    /// bass heard on a small speaker.
    Below,
}

impl ExciterBand {
    pub const NAMES: [&'static str; 2] = ["above", "below"];

    pub fn as_str(self) -> &'static str {
        match self {
            ExciterBand::Above => "above",
            ExciterBand::Below => "below",
        }
    }
}

/// Which harmonics an exciter adds: those of a rectifier's curve, of
/// `tanh`'s, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExciterHarmonics {
    Even,
    Odd,
    Both,
}

impl ExciterHarmonics {
    pub const NAMES: [&'static str; 3] = ["even", "odd", "both"];

    pub fn as_str(self) -> &'static str {
        match self {
            ExciterHarmonics::Even => "even",
            ExciterHarmonics::Odd => "odd",
            ExciterHarmonics::Both => "both",
        }
    }
}

/// An exciter: the harmonics of the band above or below `frequency_hz`,
/// shaped by `drive_db`, added to the signal by `mix_percent`.
#[derive(Clone, Debug)]
pub struct Exciter {
    pub id: Option<String>,
    pub band: ExciterBand,
    pub frequency_hz: f64,
    pub harmonics: ExciterHarmonics,
    pub drive_db: f64,
    pub mix_percent: f64,
    pub bypass: bool,
}

/// A pitch correction: one voice's pitch moved to the nearest note of
/// `scale` on `root`, at `speed_ms`, keeping `vibrato_percent` of its
/// vibrato and `drift_percent` of its slow wander.
#[derive(Clone, Debug)]
pub struct PitchCorrection {
    pub id: Option<String>,
    pub root: String,
    pub scale: String,
    pub speed_ms: f64,
    pub vibrato_percent: f64,
    pub drift_percent: f64,
    pub bypass: bool,
}

impl PitchCorrection {
    /// The root as a pitch class, 0 for C.
    pub fn root_class(&self) -> i64 {
        SCALE_ROOTS.iter().position(|r| *r == self.root).unwrap_or(0) as i64
    }

    /// The scale's semitones from the root.
    pub fn degrees(&self) -> &'static [i64] {
        SCALES.iter().find(|(name, _)| *name == self.scale).map_or(SCALES[13].1, |(_, d)| d)
    }
}

/// Which channels a utility flips the polarity of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Invert {
    None,
    Left,
    Right,
    Both,
}

impl Invert {
    pub const NAMES: [&'static str; 4] = ["none", "left", "right", "both"];

    pub fn as_str(self) -> &'static str {
        match self {
            Invert::None => "none",
            Invert::Left => "left",
            Invert::Right => "right",
            Invert::Both => "both",
        }
    }
}

/// A utility: gain, pan, width, mono below a frequency or altogether, and
/// polarity, the small channel moves that need no other device.
#[derive(Clone, Debug)]
pub struct Utility {
    pub id: Option<String>,
    pub gain_db: f64,
    pub pan: f64,
    pub width_percent: f64,
    pub mono: bool,
    pub mono_below_hz: Option<f64>,
    pub invert: Invert,
    /// How long the signal is held back, in milliseconds, as a whole number
    /// of frames at the song's rate: a track lined up with another of the
    /// same source (`daw align`). Not a latency, so nothing makes it up.
    pub delay_ms: f64,
    pub bypass: bool,
}

/// An analyzer: an effect that changes nothing and shows the sound passing
/// through it in the app. It has no fields of its own.
#[derive(Clone, Debug)]
pub struct Analyzer {
    pub id: Option<String>,
    pub bypass: bool,
}

/// A rack: a device that holds a chain of effects, one title and one bypass
/// over them, in a track's, a group's, a return's or the master's chain. The
/// engine runs its effects as if they were laid in the chain where it is,
/// so the sound of a rack is the sound of its effects and its latency is
/// their sum; its bypass bypasses them all. `name` is what the rack is
/// called in the window, such as the saved rack it was loaded from. An
/// effect inside is addressed as `effects.RACK.effects.REF.FIELD`. A rack
/// holds no rack, and a Synth patch's chain holds none.
#[derive(Clone, Debug)]
pub struct Rack {
    pub id: Option<String>,
    pub name: Option<String>,
    pub effects: Vec<Effect>,
    pub bypass: bool,
}

/// The value of a custom device's field: a number, a switch or a choice.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Number(f64),
    Flag(bool),
    Text(String),
}

impl FieldValue {
    pub fn to_value(&self) -> Value {
        match self {
            FieldValue::Number(x) => Value::Float(*x),
            FieldValue::Flag(b) => Value::Bool(*b),
            FieldValue::Text(s) => Value::str(s),
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            FieldValue::Number(x) => Some(*x),
            _ => None,
        }
    }
}

/// A device anyone builds: an effect written to the device spec, a folder
/// named by its slug under the project's or the workspace's `devices/`,
/// with a manifest that declares its fields and the code that makes its
/// sound. `name` is the slug, `version` the manifest's version when the
/// device was added, and `fields` the values of the fields the manifest
/// declares: the song checks their shape, and a host their ranges against
/// the manifest. A device sits in a track's, a group's, a return's or the
/// master's chain, not in a rack or a patch.
#[derive(Clone, Debug)]
pub struct Device {
    pub id: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub fields: IndexMap<String, FieldValue>,
    pub bypass: bool,
}

/// The most effects a chain holds, a rack's included.
pub const MAX_CHAIN: usize = 32;

#[derive(Clone, Debug)]
pub enum Effect {
    Filter(Filter),
    Eq(Eq),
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
    Amp(Amp),
    Exciter(Exciter),
    PitchCorrection(PitchCorrection),
    Utility(Utility),
    Analyzer(Analyzer),
    Rack(Rack),
    Device(Device),
}

pub const EFFECT_TYPES: [&str; 22] = ["filter", "eq", "compressor", "limiter", "clipper", "de_esser", "gate", "delay", "reverb", "chorus", "tremolo", "phaser", "flanger", "saturation", "overdrive", "amp", "exciter", "pitch_correction", "utility", "analyzer", "rack", "device"];

/// An effect of a chain with where it is: its place in the chain, and for an
/// effect inside a rack, the rack's place and its own within the rack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub index: usize,
    pub inner: Option<usize>,
}

impl Place {
    pub fn new(index: usize, inner: Option<usize>) -> Place {
        Place { index, inner }
    }
}

impl PartialEq for Effect {
    /// Two effects are equal when the song would write them the same.
    fn eq(&self, other: &Effect) -> bool {
        crate::value::py_eq(&self.dump(false), &other.dump(false))
    }
}

impl Effect {
    pub fn kind(&self) -> &'static str {
        match self {
            Effect::Filter(_) => "filter",
            Effect::Eq(_) => "eq",
            Effect::Compressor(_) => "compressor",
            Effect::Limiter(_) => "limiter",
            Effect::Clipper(_) => "clipper",
            Effect::DeEsser(_) => "de_esser",
            Effect::Gate(_) => "gate",
            Effect::Delay(_) => "delay",
            Effect::Reverb(_) => "reverb",
            Effect::Chorus(_) => "chorus",
            Effect::Tremolo(_) => "tremolo",
            Effect::Phaser(_) => "phaser",
            Effect::Flanger(_) => "flanger",
            Effect::Saturation(_) => "saturation",
            Effect::Overdrive(_) => "overdrive",
            Effect::Amp(_) => "amp",
            Effect::Exciter(_) => "exciter",
            Effect::PitchCorrection(_) => "pitch_correction",
            Effect::Utility(_) => "utility",
            Effect::Analyzer(_) => "analyzer",
            Effect::Rack(_) => "rack",
            Effect::Device(_) => "device",
        }
    }

    /// The effect with its bypass set.
    pub fn with_bypass(&self, bypass: bool) -> Effect {
        let mut e = self.clone();
        match &mut e {
            Effect::Filter(x) => x.bypass = bypass,
            Effect::Eq(x) => x.bypass = bypass,
            Effect::Compressor(x) => x.bypass = bypass,
            Effect::Limiter(x) => x.bypass = bypass,
            Effect::Clipper(x) => x.bypass = bypass,
            Effect::DeEsser(x) => x.bypass = bypass,
            Effect::Gate(x) => x.bypass = bypass,
            Effect::Delay(x) => x.bypass = bypass,
            Effect::Reverb(x) => x.bypass = bypass,
            Effect::Chorus(x) => x.bypass = bypass,
            Effect::Tremolo(x) => x.bypass = bypass,
            Effect::Phaser(x) => x.bypass = bypass,
            Effect::Flanger(x) => x.bypass = bypass,
            Effect::Saturation(x) => x.bypass = bypass,
            Effect::Overdrive(x) => x.bypass = bypass,
            Effect::Amp(x) => x.bypass = bypass,
            Effect::Exciter(x) => x.bypass = bypass,
            Effect::PitchCorrection(x) => x.bypass = bypass,
            Effect::Utility(x) => x.bypass = bypass,
            Effect::Analyzer(x) => x.bypass = bypass,
            Effect::Rack(x) => x.bypass = bypass,
            Effect::Device(x) => x.bypass = bypass,
        }
        e
    }

    /// The chain with every rack laid out into its effects where it was,
    /// each bypassed where the rack was: what a file saves of a chain, since
    /// a rack loaded from a file is one rack.
    pub fn laid_out(chain: &[Effect]) -> Vec<Effect> {
        Self::flat(chain).into_iter().map(|(_, e, silent)| if silent { e.with_bypass(true) } else { e.clone() }).collect()
    }

    /// The rack this effect is, if it is one.
    pub fn rack(&self) -> Option<&Rack> {
        match self {
            Effect::Rack(r) => Some(r),
            _ => None,
        }
    }

    /// A rack's title, for one that has one.
    pub fn name(&self) -> Option<&str> {
        self.rack().and_then(|r| r.name.as_deref()).filter(|n| !n.is_empty())
    }

    /// The effects a chain runs, in order, each with its place: a rack's
    /// effects where the rack is, each bypassed when the rack is. What the
    /// engine builds devices from.
    pub fn flat(chain: &[Effect]) -> Vec<(Place, &Effect, bool)> {
        let mut out = Vec::new();
        for (i, e) in chain.iter().enumerate() {
            match e {
                Effect::Rack(r) => {
                    for (j, inner) in r.effects.iter().enumerate() {
                        out.push((Place::new(i, Some(j)), inner, r.bypass || inner.bypass()));
                    }
                }
                other => out.push((Place::new(i, None), other, other.bypass())),
            }
        }
        out
    }

    /// The effect at a place in a chain, if there is one.
    pub fn at(chain: &[Effect], place: Place) -> Option<&Effect> {
        let outer = chain.get(place.index)?;
        match place.inner {
            None => Some(outer),
            Some(j) => outer.rack()?.effects.get(j),
        }
    }

    /// Whether the effect at a place is heard: not bypassed, nor inside a
    /// bypassed rack.
    pub fn silent_at(chain: &[Effect], place: Place) -> bool {
        let Some(outer) = chain.get(place.index) else { return true };
        match place.inner {
            None => outer.bypass(),
            Some(j) => outer.bypass() || outer.rack().and_then(|r| r.effects.get(j)).is_none_or(Effect::bypass),
        }
    }

    /// Where an effect of a chain sits among the effects the chain runs,
    /// counting a rack's effects one by one: the index the engine's taps
    /// and reports use.
    pub fn flat_index(chain: &[Effect], place: Place) -> Option<usize> {
        Self::flat(chain).iter().position(|(p, _, _)| *p == place)
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            Effect::Filter(e) => e.id.as_deref(),
            Effect::Eq(e) => e.id.as_deref(),
            Effect::Compressor(e) => e.id.as_deref(),
            Effect::Limiter(e) => e.id.as_deref(),
            Effect::Clipper(e) => e.id.as_deref(),
            Effect::DeEsser(e) => e.id.as_deref(),
            Effect::Gate(e) => e.id.as_deref(),
            Effect::Delay(e) => e.id.as_deref(),
            Effect::Reverb(e) => e.id.as_deref(),
            Effect::Chorus(e) => e.id.as_deref(),
            Effect::Tremolo(e) => e.id.as_deref(),
            Effect::Phaser(e) => e.id.as_deref(),
            Effect::Flanger(e) => e.id.as_deref(),
            Effect::Saturation(e) => e.id.as_deref(),
            Effect::Overdrive(e) => e.id.as_deref(),
            Effect::Amp(e) => e.id.as_deref(),
            Effect::Exciter(e) => e.id.as_deref(),
            Effect::PitchCorrection(e) => e.id.as_deref(),
            Effect::Utility(e) => e.id.as_deref(),
            Effect::Analyzer(e) => e.id.as_deref(),
            Effect::Rack(e) => e.id.as_deref(),
            Effect::Device(e) => e.id.as_deref(),
        }
    }

    pub fn bypass(&self) -> bool {
        match self {
            Effect::Filter(e) => e.bypass,
            Effect::Eq(e) => e.bypass,
            Effect::Compressor(e) => e.bypass,
            Effect::Limiter(e) => e.bypass,
            Effect::Clipper(e) => e.bypass,
            Effect::DeEsser(e) => e.bypass,
            Effect::Gate(e) => e.bypass,
            Effect::Delay(e) => e.bypass,
            Effect::Reverb(e) => e.bypass,
            Effect::Chorus(e) => e.bypass,
            Effect::Tremolo(e) => e.bypass,
            Effect::Phaser(e) => e.bypass,
            Effect::Flanger(e) => e.bypass,
            Effect::Saturation(e) => e.bypass,
            Effect::Overdrive(e) => e.bypass,
            Effect::Amp(e) => e.bypass,
            Effect::Exciter(e) => e.bypass,
            Effect::PitchCorrection(e) => e.bypass,
            Effect::Utility(e) => e.bypass,
            Effect::Analyzer(e) => e.bypass,
            Effect::Rack(e) => e.bypass,
            Effect::Device(e) => e.bypass,
        }
    }

    /// The sidechain track of a compressor, a gate or an equalizer, if it
    /// names one.
    pub fn sidechain(&self) -> Option<&str> {
        match self {
            Effect::Eq(e) => e.sidechain.as_deref().filter(|s| !s.is_empty()),
            Effect::Compressor(c) => c.sidechain.as_deref().filter(|s| !s.is_empty()),
            Effect::Gate(g) => g.sidechain.as_deref().filter(|s| !s.is_empty()),
            _ => None,
        }
    }

    /// A chain of effects from a list on its own, as a song's `effects` is
    /// validated, its IDs unique within it: for an effect rack read from a
    /// file before any song holds it.
    pub fn parse_chain(x: &Value) -> Result<Vec<Effect>, crate::validate::ValidationError> {
        let mut ctx = Ctx::default();
        let chain = ctx.at(Loc::Key("effects".into()), |c| v::list(c, x, 0, Some(32), Effect::validate));
        if let Some(chain) = &chain {
            let ids: Vec<&str> = chain.iter().filter_map(Effect::id).filter(|i| !i.is_empty()).collect();
            if ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
                ctx.at(Loc::Key("effects".into()), |c| c.error("value_error", "effect IDs must be unique"));
            }
        }
        match chain {
            Some(chain) if ctx.errors.is_empty() => Ok(chain),
            _ => Err(crate::validate::ValidationError { errors: ctx.errors }),
        }
    }

    /// The discriminated union on `type`.
    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Effect> {
        let Value::Dict(d) = x else {
            ctx.error(
                "model_attributes_type",
                "Input should be a valid dictionary or object to extract fields from",
            );
            return None;
        };
        let Some(tag) = d.get(&Key::str("type")) else {
            ctx.error(
                "union_tag_not_found",
                "Unable to extract tag using discriminator 'type'",
            );
            return None;
        };
        let kind = match tag {
            Value::Str(s) if EFFECT_TYPES.contains(&s.as_str()) => s.clone(),
            other => {
                ctx.error(
                    "union_tag_invalid",
                    format!(
                        "Input tag '{}' found using 'type' does not match any of the expected tags: 'filter', 'eq', 'compressor', 'limiter', 'clipper', 'de_esser', 'gate', 'delay', 'reverb', 'chorus', 'tremolo', 'phaser', 'flanger', 'saturation', 'overdrive', 'amp', 'exciter', 'pitch_correction', 'utility', 'analyzer', 'rack', 'device'",
                        crate::value::py_str(other)
                    ),
                );
                return None;
            }
        };
        ctx.at(Loc::Key(kind.clone()), |c| Self::member(c, x, &kind))
    }

    fn member(ctx: &mut Ctx, x: &Value, kind: &str) -> Option<Effect> {
        let before = ctx.count();
        let fields: &'static [&'static str] = match kind {
            "filter" => &["type", "id", "mode", "cutoff_hz", "slope_db_per_octave", "bypass"],
            "eq" => &["type", "id", "output_db", "bands", "attack_ms", "release_ms", "sidechain", "bypass"],
            "compressor" => &[
                "type", "id", "threshold_db", "ratio", "attack_ms", "release_ms", "knee_db",
                "makeup_db", "character", "detector_highpass_hz", "mix_percent", "sidechain", "bypass",
            ],
            "limiter" => &["type", "id", "ceiling_db", "release_ms", "lookahead_ms", "true_peak", "bypass"],
            "clipper" => &["type", "id", "ceiling_db", "drive_db", "knee_db", "oversample", "bypass"],
            "de_esser" => &["type", "id", "frequency_hz", "threshold_db", "range_db", "mode", "listen", "bypass"],
            "gate" => &[
                "type", "id", "threshold_db", "range_db", "attack_ms", "hold_ms", "release_ms", "hysteresis_db",
                "detector_highpass_hz", "detector_lowpass_hz", "sidechain", "bypass",
            ],
            "delay" => &[
                "type", "id", "time_beats", "feedback_percent", "lowcut_hz", "highcut_hz",
                "ping_pong", "mix_percent", "bypass",
            ],
            "chorus" => &["type", "id", "rate_hz", "depth_ms", "delay_ms", "mix_percent", "bypass"],
            "tremolo" => &["type", "id", "rate_hz", "rate_beats", "shape", "phase_percent", "stereo_phase_degrees", "depth_percent", "bypass"],
            "phaser" => &[
                "type", "id", "rate_hz", "rate_beats", "shape", "phase_percent", "stereo_phase_degrees",
                "low_hz", "high_hz", "stages", "feedback_percent", "mix_percent", "bypass",
            ],
            "flanger" => &[
                "type", "id", "rate_hz", "rate_beats", "shape", "phase_percent", "stereo_phase_degrees",
                "delay_ms", "depth_ms", "feedback_percent", "mix_percent", "bypass",
            ],
            "saturation" => &["type", "id", "mode", "drive_db", "output_db", "mix_percent", "bypass"],
            "overdrive" => &["type", "id", "drive_db", "tone_hz", "output_db", "mix_percent", "bypass"],
            "amp" => &[
                "type", "id", "voicing", "gain_db", "bass_db", "mid_db", "treble_db", "cabinet",
                "clean_below_hz", "output_db", "mix_percent", "bypass",
            ],
            "exciter" => &["type", "id", "band", "frequency_hz", "harmonics", "drive_db", "mix_percent", "bypass"],
            "pitch_correction" => &["type", "id", "root", "scale", "speed_ms", "vibrato_percent", "drift_percent", "bypass"],
            "utility" => &["type", "id", "gain_db", "pan", "width_percent", "mono", "mono_below_hz", "invert", "delay_ms", "bypass"],
            "analyzer" => &["type", "id", "bypass"],
            "rack" => &["type", "id", "name", "effects", "bypass"],
            "device" => &["type", "id", "name", "version", "fields", "bypass"],
            _ => &[
                "type", "id", "space", "decay_seconds", "predelay_ms", "damping_hz", "lowcut_hz",
                "width_percent", "mix_percent", "seed", "bypass",
            ],
        };
        let f = Fields::member(x, fields);
        let id = f.opt(ctx, "id", None, opt_id);
        let float = |ctx: &mut Ctx, name: &str, default: f64, b: Bounds| {
            f.opt(ctx, name, default, |c, x| v::float(c, x, b))
        };
        let effect = match kind {
            "filter" => {
                let mode = f.req(ctx, "mode", |c, x| {
                    v::literal_str(c, x, &["highpass", "lowpass"]).map(|m| {
                        if m == "highpass" {
                            FilterMode::Highpass
                        } else {
                            FilterMode::Lowpass
                        }
                    })
                });
                let cutoff_hz = f.req(ctx, "cutoff_hz", |c, x| v::float(c, x, Bounds::ge_le("10", "20000")));
                let slope = f.opt(ctx, "slope_db_per_octave", 12, |c, x| v::literal_int(c, x, &[12, 24, 36, 48]));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Filter(Filter {
                        id: id?,
                        mode: mode?,
                        cutoff_hz: cutoff_hz?,
                        slope_db_per_octave: slope?,
                        bypass: bypass?,
                    }))
                })()
            }
            "eq" => {
                let output_db = float(ctx, "output_db", 0.0, Bounds::ge_le("-24", "24"));
                let bands = f.req(ctx, "bands", |c, x| v::list(c, x, 1, Some(16), EqBand::validate));
                let attack_ms = float(ctx, "attack_ms", 5.0, Bounds::ge_le("0", "500"));
                let release_ms = float(ctx, "release_ms", 100.0, Bounds::ge_le("1", "5000"));
                let sidechain = f.opt(ctx, "sidechain", None, opt_string);
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Eq(Eq {
                        id: id?,
                        output_db: output_db?,
                        bands: bands?,
                        attack_ms: attack_ms?,
                        release_ms: release_ms?,
                        sidechain: sidechain?,
                        bypass: bypass?,
                    }))
                })()
            }
            "compressor" => {
                let threshold_db = f.req(ctx, "threshold_db", |c, x| v::float(c, x, Bounds::ge_le("-60", "0")));
                let ratio = float(ctx, "ratio", 4.0, Bounds::ge_le("1", "20"));
                let attack_ms = float(ctx, "attack_ms", 10.0, Bounds::ge_le("0", "500"));
                let release_ms = float(ctx, "release_ms", 120.0, Bounds::ge_le("1", "5000"));
                let knee_db = float(ctx, "knee_db", 6.0, Bounds::ge_le("0", "24"));
                let makeup_db = float(ctx, "makeup_db", 0.0, Bounds::ge_le("-24", "24"));
                let character = f.opt(ctx, "character", CompressorCharacter::Clean, |c, x| {
                    v::literal_str(c, x, &CompressorCharacter::NAMES).map(|m| match m {
                        "vca" => CompressorCharacter::Vca,
                        "fet" => CompressorCharacter::Fet,
                        "opto" => CompressorCharacter::Opto,
                        "vari_mu" => CompressorCharacter::VariMu,
                        _ => CompressorCharacter::Clean,
                    })
                });
                let detector_highpass_hz = f.opt(ctx, "detector_highpass_hz", None, |c, x| {
                    v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "500")))
                });
                let mix_percent = float(ctx, "mix_percent", 100.0, Bounds::ge_le("0", "100"));
                let sidechain = f.opt(ctx, "sidechain", None, opt_string);
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Compressor(Compressor {
                        id: id?,
                        threshold_db: threshold_db?,
                        ratio: ratio?,
                        attack_ms: attack_ms?,
                        release_ms: release_ms?,
                        knee_db: knee_db?,
                        makeup_db: makeup_db?,
                        character: character?,
                        detector_highpass_hz: detector_highpass_hz?,
                        mix_percent: mix_percent?,
                        sidechain: sidechain?,
                        bypass: bypass?,
                    }))
                })()
            }
            "limiter" => {
                let ceiling_db = float(ctx, "ceiling_db", -1.0, Bounds::ge_le("-24", "-0.1"));
                let release_ms = float(ctx, "release_ms", 60.0, Bounds::ge_le("1", "2000"));
                let lookahead_ms = float(ctx, "lookahead_ms", 3.0, Bounds::ge_le("0.5", "20"));
                let true_peak = f.opt(ctx, "true_peak", false, v::boolean);
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Limiter(Limiter {
                        id: id?,
                        ceiling_db: ceiling_db?,
                        release_ms: release_ms?,
                        lookahead_ms: lookahead_ms?,
                        true_peak: true_peak?,
                        bypass: bypass?,
                    }))
                })()
            }
            "clipper" => {
                let ceiling_db = float(ctx, "ceiling_db", -1.0, Bounds::ge_le("-60", "24"));
                let drive_db = float(ctx, "drive_db", 0.0, Bounds::ge_le("0", "36"));
                let knee_db = float(ctx, "knee_db", 0.0, Bounds::ge_le("0", "24"));
                let oversample = f.opt(ctx, "oversample", 4, |c, x| v::literal_int(c, x, &[1, 2, 4]));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Clipper(Clipper {
                        id: id?,
                        ceiling_db: ceiling_db?,
                        drive_db: drive_db?,
                        knee_db: knee_db?,
                        oversample: oversample?,
                        bypass: bypass?,
                    }))
                })()
            }
            "de_esser" => {
                let frequency_hz = float(ctx, "frequency_hz", 6000.0, Bounds::ge_le("2000", "16000"));
                let threshold_db = float(ctx, "threshold_db", -30.0, Bounds::ge_le("-60", "0"));
                let range_db = float(ctx, "range_db", 6.0, Bounds::ge_le("0", "24"));
                let mode = f.opt(ctx, "mode", DeEsserMode::Split, |c, x| {
                    v::literal_str(c, x, &DeEsserMode::NAMES).map(|m| if m == "wide" { DeEsserMode::Wide } else { DeEsserMode::Split })
                });
                let listen = f.opt(ctx, "listen", false, v::boolean);
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::DeEsser(DeEsser {
                        id: id?,
                        frequency_hz: frequency_hz?,
                        threshold_db: threshold_db?,
                        range_db: range_db?,
                        mode: mode?,
                        listen: listen?,
                        bypass: bypass?,
                    }))
                })()
            }
            "gate" => {
                let threshold_db = float(ctx, "threshold_db", -40.0, Bounds::ge_le("-60", "0"));
                let range_db = float(ctx, "range_db", 40.0, Bounds::ge_le("0", "80"));
                let attack_ms = float(ctx, "attack_ms", 0.5, Bounds::ge_le("0", "100"));
                let hold_ms = float(ctx, "hold_ms", 20.0, Bounds::ge_le("0", "2000"));
                let release_ms = float(ctx, "release_ms", 100.0, Bounds::ge_le("1", "4000"));
                let hysteresis_db = float(ctx, "hysteresis_db", 3.0, Bounds::ge_le("0", "24"));
                let detector_highpass_hz = f.opt(ctx, "detector_highpass_hz", None, |c, x| {
                    v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "20000")))
                });
                let detector_lowpass_hz = f.opt(ctx, "detector_lowpass_hz", None, |c, x| {
                    v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "20000")))
                });
                let sidechain = f.opt(ctx, "sidechain", None, opt_string);
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Gate(Gate {
                        id: id?,
                        threshold_db: threshold_db?,
                        range_db: range_db?,
                        attack_ms: attack_ms?,
                        hold_ms: hold_ms?,
                        release_ms: release_ms?,
                        hysteresis_db: hysteresis_db?,
                        detector_highpass_hz: detector_highpass_hz?,
                        detector_lowpass_hz: detector_lowpass_hz?,
                        sidechain: sidechain?,
                        bypass: bypass?,
                    }))
                })()
            }
            "delay" => {
                let time_beats = f.req(ctx, "time_beats", v::beat);
                let feedback_percent = float(ctx, "feedback_percent", 35.0, Bounds::ge_le("0", "95"));
                let cut = |ctx: &mut Ctx, name: &str| {
                    f.opt(ctx, name, None, |c, x| {
                        v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("10", "20000")))
                    })
                };
                let lowcut_hz = cut(ctx, "lowcut_hz");
                let highcut_hz = cut(ctx, "highcut_hz");
                let ping_pong = f.opt(ctx, "ping_pong", false, v::boolean);
                let mix_percent = float(ctx, "mix_percent", 100.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Delay(Delay {
                        id: id?,
                        time_beats: time_beats?,
                        feedback_percent: feedback_percent?,
                        lowcut_hz: lowcut_hz?,
                        highcut_hz: highcut_hz?,
                        ping_pong: ping_pong?,
                        mix_percent: mix_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "chorus" => {
                let rate_hz = float(ctx, "rate_hz", 0.8, Bounds::ge_le("0.05", "10"));
                let depth_ms = float(ctx, "depth_ms", 3.0, Bounds::ge_le("0", "20"));
                let delay_ms = float(ctx, "delay_ms", 12.0, Bounds::ge_le("1", "40"));
                let mix_percent = float(ctx, "mix_percent", 50.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Chorus(Chorus {
                        id: id?,
                        rate_hz: rate_hz?,
                        depth_ms: depth_ms?,
                        delay_ms: delay_ms?,
                        mix_percent: mix_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "tremolo" | "phaser" | "flanger" => {
                let (rate, stereo) = Sweep::defaults(kind);
                let rate_hz = float(ctx, "rate_hz", rate, Bounds::ge_le("0.01", "40"));
                let rate_beats = f.opt(ctx, "rate_beats", None, |c, x| {
                    v::optional(c, x, |c, x| {
                        let b = beat_field(c, x)?;
                        let exact = exact_beat(&b).expect("validated beat");
                        if !exact.is_positive() || exact > BigRational::from_integer(64.into()) {
                            c.value_error("rate_beats must be more than 0 and at most 64");
                            return None;
                        }
                        Some(b)
                    })
                });
                let shape = f.opt(ctx, "shape", LfoShape::Sine, |c, x| {
                    v::literal_str(c, x, &LfoShape::NAMES).map(|s| match s {
                        "triangle" => LfoShape::Triangle,
                        "saw" => LfoShape::Saw,
                        "square" => LfoShape::Square,
                        "sample_hold" => LfoShape::SampleHold,
                        _ => LfoShape::Sine,
                    })
                });
                let phase_percent = float(ctx, "phase_percent", 0.0, Bounds::ge_le("0", "100"));
                let stereo_phase_degrees = float(ctx, "stereo_phase_degrees", stereo, Bounds::ge_le("0", "360"));
                let sweep = (|| {
                    Some(Sweep {
                        rate_hz: rate_hz?,
                        rate_beats: rate_beats?,
                        shape: shape?,
                        phase_percent: phase_percent?,
                        stereo_phase_degrees: stereo_phase_degrees?,
                    })
                })();
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                let feedback = |ctx: &mut Ctx, default: f64| float(ctx, "feedback_percent", default, Bounds::ge_le("-95", "95"));
                let mix = |ctx: &mut Ctx| float(ctx, "mix_percent", 50.0, Bounds::ge_le("0", "100"));
                match kind {
                    "tremolo" => {
                        let depth_percent = float(ctx, "depth_percent", 50.0, Bounds::ge_le("0", "100"));
                        (|| {
                            Some(Effect::Tremolo(Tremolo {
                                id: id?,
                                sweep: sweep?,
                                depth_percent: depth_percent?,
                                bypass: bypass?,
                            }))
                        })()
                    }
                    "phaser" => {
                        let low_hz = float(ctx, "low_hz", 200.0, Bounds::ge_le("20", "20000"));
                        let high_hz = float(ctx, "high_hz", 4000.0, Bounds::ge_le("20", "20000"));
                        let stages = f.opt(ctx, "stages", 4, |c, x| v::literal_int(c, x, &[2, 4, 6, 8, 10, 12]));
                        let feedback_percent = feedback(ctx, 0.0);
                        let mix_percent = mix(ctx);
                        (|| {
                            Some(Effect::Phaser(Phaser {
                                id: id?,
                                sweep: sweep?,
                                low_hz: low_hz?,
                                high_hz: high_hz?,
                                stages: stages?,
                                feedback_percent: feedback_percent?,
                                mix_percent: mix_percent?,
                                bypass: bypass?,
                            }))
                        })()
                    }
                    _ => {
                        let delay_ms = float(ctx, "delay_ms", 1.0, Bounds::ge_le("0.1", "10"));
                        let depth_ms = float(ctx, "depth_ms", 4.0, Bounds::ge_le("0", "10"));
                        let feedback_percent = feedback(ctx, 50.0);
                        let mix_percent = mix(ctx);
                        (|| {
                            Some(Effect::Flanger(Flanger {
                                id: id?,
                                sweep: sweep?,
                                delay_ms: delay_ms?,
                                depth_ms: depth_ms?,
                                feedback_percent: feedback_percent?,
                                mix_percent: mix_percent?,
                                bypass: bypass?,
                            }))
                        })()
                    }
                }
            }
            "saturation" => {
                let mode = f.opt(ctx, "mode", SaturationMode::Soft, |c, x| {
                    v::literal_str(c, x, &SaturationMode::NAMES).map(|m| match m {
                        "hard" => SaturationMode::Hard,
                        "tube" => SaturationMode::Tube,
                        _ => SaturationMode::Soft,
                    })
                });
                let drive_db = float(ctx, "drive_db", 12.0, Bounds::ge_le("0", "36"));
                let output_db = float(ctx, "output_db", 0.0, Bounds::ge_le("-24", "24"));
                let mix_percent = float(ctx, "mix_percent", 100.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Saturation(Saturation {
                        id: id?,
                        mode: mode?,
                        drive_db: drive_db?,
                        output_db: output_db?,
                        mix_percent: mix_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "overdrive" => {
                let drive_db = float(ctx, "drive_db", 24.0, Bounds::ge_le("0", "60"));
                let tone_hz = float(ctx, "tone_hz", 6000.0, Bounds::ge_le("200", "20000"));
                let output_db = float(ctx, "output_db", 0.0, Bounds::ge_le("-24", "24"));
                let mix_percent = float(ctx, "mix_percent", 100.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Overdrive(Overdrive {
                        id: id?,
                        drive_db: drive_db?,
                        tone_hz: tone_hz?,
                        output_db: output_db?,
                        mix_percent: mix_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "amp" => {
                let voicing = f.opt(ctx, "voicing", AmpVoicing::Crunch, |c, x| {
                    v::literal_str(c, x, &AmpVoicing::NAMES).map(|m| match m {
                        "clean" => AmpVoicing::Clean,
                        "lead" => AmpVoicing::Lead,
                        "bass" => AmpVoicing::Bass,
                        _ => AmpVoicing::Crunch,
                    })
                });
                let gain_db = float(ctx, "gain_db", 12.0, Bounds::ge_le("0", "60"));
                let bass_db = float(ctx, "bass_db", 0.0, Bounds::ge_le("-12", "12"));
                let mid_db = float(ctx, "mid_db", 0.0, Bounds::ge_le("-12", "12"));
                let treble_db = float(ctx, "treble_db", 0.0, Bounds::ge_le("-12", "12"));
                let cabinet = f.opt(ctx, "cabinet", AmpCabinet::Matched, |c, x| {
                    v::literal_str(c, x, &AmpCabinet::NAMES).map(|m| match m {
                        "none" => AmpCabinet::None,
                        "1x12" => AmpCabinet::OneByTwelve,
                        "2x12" => AmpCabinet::TwoByTwelve,
                        "4x12" => AmpCabinet::FourByTwelve,
                        "8x10" => AmpCabinet::EightByTen,
                        _ => AmpCabinet::Matched,
                    })
                });
                let clean_below_hz = f.opt(ctx, "clean_below_hz", None, |c, x| {
                    v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "500")))
                });
                let output_db = float(ctx, "output_db", 0.0, Bounds::ge_le("-24", "24"));
                let mix_percent = float(ctx, "mix_percent", 100.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Amp(Amp {
                        id: id?,
                        voicing: voicing?,
                        gain_db: gain_db?,
                        bass_db: bass_db?,
                        mid_db: mid_db?,
                        treble_db: treble_db?,
                        cabinet: cabinet?,
                        clean_below_hz: clean_below_hz?,
                        output_db: output_db?,
                        mix_percent: mix_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "exciter" => {
                let band = f.opt(ctx, "band", ExciterBand::Above, |c, x| {
                    v::literal_str(c, x, &ExciterBand::NAMES).map(|m| if m == "below" { ExciterBand::Below } else { ExciterBand::Above })
                });
                let frequency_hz = float(ctx, "frequency_hz", 3000.0, Bounds::ge_le("20", "16000"));
                let harmonics = f.opt(ctx, "harmonics", ExciterHarmonics::Both, |c, x| {
                    v::literal_str(c, x, &ExciterHarmonics::NAMES).map(|m| match m {
                        "even" => ExciterHarmonics::Even,
                        "odd" => ExciterHarmonics::Odd,
                        _ => ExciterHarmonics::Both,
                    })
                });
                let drive_db = float(ctx, "drive_db", 12.0, Bounds::ge_le("0", "24"));
                let mix_percent = float(ctx, "mix_percent", 50.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Exciter(Exciter {
                        id: id?,
                        band: band?,
                        frequency_hz: frequency_hz?,
                        harmonics: harmonics?,
                        drive_db: drive_db?,
                        mix_percent: mix_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "pitch_correction" => {
                let root = f.opt(ctx, "root", "C", |c, x| v::literal_str(c, x, &SCALE_ROOTS));
                let scale = f.opt(ctx, "scale", "chromatic", |c, x| v::literal_str(c, x, &SCALE_NAMES));
                let speed_ms = float(ctx, "speed_ms", 20.0, Bounds::ge_le("0", "1000"));
                let vibrato_percent = float(ctx, "vibrato_percent", 100.0, Bounds::ge_le("0", "100"));
                let drift_percent = float(ctx, "drift_percent", 50.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::PitchCorrection(PitchCorrection {
                        id: id?,
                        root: root?.to_string(),
                        scale: scale?.to_string(),
                        speed_ms: speed_ms?,
                        vibrato_percent: vibrato_percent?,
                        drift_percent: drift_percent?,
                        bypass: bypass?,
                    }))
                })()
            }
            "utility" => {
                let gain_db = float(ctx, "gain_db", 0.0, Bounds::ge_le("-96", "24"));
                let pan = float(ctx, "pan", 0.0, Bounds::ge_le("-1", "1"));
                let width_percent = float(ctx, "width_percent", 100.0, Bounds::ge_le("0", "400"));
                let mono = f.opt(ctx, "mono", false, v::boolean);
                let mono_below_hz = f.opt(ctx, "mono_below_hz", None, |c, x| {
                    v::optional(c, x, |c, x| v::float(c, x, Bounds::ge_le("20", "1000")))
                });
                let invert = f.opt(ctx, "invert", Invert::None, |c, x| {
                    v::literal_str(c, x, &Invert::NAMES).map(|m| match m {
                        "left" => Invert::Left,
                        "right" => Invert::Right,
                        "both" => Invert::Both,
                        _ => Invert::None,
                    })
                });
                let delay_ms = float(ctx, "delay_ms", 0.0, Bounds::ge_le("0", "100"));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Utility(Utility {
                        id: id?,
                        gain_db: gain_db?,
                        pan: pan?,
                        width_percent: width_percent?,
                        mono: mono?,
                        mono_below_hz: mono_below_hz?,
                        invert: invert?,
                        delay_ms: delay_ms?,
                        bypass: bypass?,
                    }))
                })()
            }
            "analyzer" => {
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| Some(Effect::Analyzer(Analyzer { id: id?, bypass: bypass? })))()
            }
            "rack" => {
                let name = f.opt(ctx, "name", None, opt_string);
                let effects = f.opt(ctx, "effects", Vec::new(), |c, x| {
                    v::list(c, x, 0, Some(MAX_CHAIN), |c, x| {
                        let e = Effect::validate(c, x)?;
                        if matches!(e, Effect::Rack(_)) {
                            c.value_error("A rack holds no rack: lay its effects in the rack");
                            return None;
                        }
                        if matches!(e, Effect::Device(_)) {
                            c.value_error("A device of your own goes in the chain itself, not in a rack");
                            return None;
                        }
                        Some(e)
                    })
                });
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    let effects = effects?;
                    let ids: Vec<&str> = effects.iter().filter_map(Effect::id).filter(|i| !i.is_empty()).collect();
                    if ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
                        ctx.value_error("effect IDs must be unique within the rack");
                        return None;
                    }
                    Some(Effect::Rack(Rack {
                        id: id?,
                        name: name?.filter(|n| !n.trim().is_empty()),
                        effects,
                        bypass: bypass?,
                    }))
                })()
            }
            "device" => {
                let name = f.req(ctx, "name", |c, x| v::pattern(c, x, &DEVICE_SLUG_RE, DEVICE_SLUG));
                let version = f.opt(ctx, "version", None, opt_string);
                let fields = f.opt(ctx, "fields", IndexMap::new(), device_fields);
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    let fields = fields?;
                    if !device_field_names(ctx, &fields) {
                        return None;
                    }
                    Some(Effect::Device(Device {
                        id: id?,
                        name: name?,
                        version: version?,
                        fields,
                        bypass: bypass?,
                    }))
                })()
            }
            _ => {
                let space = f.opt(ctx, "space", ReverbSpace::Diffuse, |c, x| {
                    v::literal_str(c, x, &ReverbSpace::NAMES).map(|m| match m {
                        "hall" => ReverbSpace::Hall,
                        "room" => ReverbSpace::Room,
                        "plate" => ReverbSpace::Plate,
                        "chamber" => ReverbSpace::Chamber,
                        "spring" => ReverbSpace::Spring,
                        "gated" => ReverbSpace::Gated,
                        _ => ReverbSpace::Diffuse,
                    })
                });
                let decay_seconds = float(ctx, "decay_seconds", 1.5, Bounds::ge_le("0.1", "12"));
                let predelay_ms = float(ctx, "predelay_ms", 10.0, Bounds::ge_le("0", "250"));
                let damping_hz = float(ctx, "damping_hz", 6000.0, Bounds::ge_le("500", "20000"));
                let lowcut_hz = float(ctx, "lowcut_hz", 100.0, Bounds::ge_le("20", "2000"));
                let width_percent = float(ctx, "width_percent", 100.0, Bounds::ge_le("0", "100"));
                let mix_percent = float(ctx, "mix_percent", 100.0, Bounds::ge_le("0", "100"));
                let seed = f.opt(ctx, "seed", 0, |c, x| v::int(c, x, Bounds::ge_le("0", "4294967295")));
                let bypass = f.opt(ctx, "bypass", false, v::boolean);
                (|| {
                    Some(Effect::Reverb(Reverb {
                        id: id?,
                        space: space?,
                        decay_seconds: decay_seconds?,
                        predelay_ms: predelay_ms?,
                        damping_hz: damping_hz?,
                        lowcut_hz: lowcut_hz?,
                        width_percent: width_percent?,
                        mix_percent: mix_percent?,
                        seed: seed?,
                        bypass: bypass?,
                    }))
                })()
            }
        };
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let effect = effect?;
        if let Effect::Delay(d) = &effect {
            let time = match exact_beat(&d.time_beats) {
                Ok(t) => t,
                Err(msg) => {
                    ctx.value_error(msg);
                    return None;
                }
            };
            if !(time.is_positive() && time <= BigRational::from_integer(16.into())) {
                ctx.value_error("delay time_beats must be greater than 0 and at most 16");
                return None;
            }
            if let (Some(low), Some(high)) = (d.lowcut_hz, d.highcut_hz) {
                if low != 0.0 && high != 0.0 && low >= high {
                    ctx.value_error("delay lowcut_hz must be below highcut_hz");
                    return None;
                }
            }
        }
        Some(effect)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("type", Value::str(self.kind()));
        o.opt("id", self.id().map(Value::str));
        match self {
            Effect::Filter(e) => {
                o.req(
                    "mode",
                    Value::str(match e.mode {
                        FilterMode::Highpass => "highpass",
                        FilterMode::Lowpass => "lowpass",
                    }),
                );
                o.req("cutoff_hz", Value::Float(e.cutoff_hz));
                o.int("slope_db_per_octave", e.slope_db_per_octave, 12);
            }
            Effect::Eq(e) => {
                o.float("output_db", e.output_db, 0.0);
                o.req("bands", list(&e.bands, saved, EqBand::dump));
                o.float("attack_ms", e.attack_ms, 5.0);
                o.float("release_ms", e.release_ms, 100.0);
                o.opt("sidechain", opt_str(&e.sidechain));
            }
            Effect::Compressor(e) => {
                o.req("threshold_db", Value::Float(e.threshold_db));
                o.float("ratio", e.ratio, 4.0);
                o.float("attack_ms", e.attack_ms, 10.0);
                o.float("release_ms", e.release_ms, 120.0);
                o.float("knee_db", e.knee_db, 6.0);
                o.float("makeup_db", e.makeup_db, 0.0);
                o.str("character", e.character.as_str(), "clean");
                o.opt("detector_highpass_hz", e.detector_highpass_hz.map(Value::Float));
                o.float("mix_percent", e.mix_percent, 100.0);
                o.opt("sidechain", opt_str(&e.sidechain));
            }
            Effect::Limiter(e) => {
                o.float("ceiling_db", e.ceiling_db, -1.0);
                o.float("release_ms", e.release_ms, 60.0);
                o.float("lookahead_ms", e.lookahead_ms, 3.0);
                o.bool("true_peak", e.true_peak, false);
            }
            Effect::Clipper(e) => {
                o.float("ceiling_db", e.ceiling_db, -1.0);
                o.float("drive_db", e.drive_db, 0.0);
                o.float("knee_db", e.knee_db, 0.0);
                o.int("oversample", e.oversample, 4);
            }
            Effect::Delay(e) => {
                o.req("time_beats", e.time_beats.to_value());
                o.float("feedback_percent", e.feedback_percent, 35.0);
                o.opt("lowcut_hz", e.lowcut_hz.map(Value::Float));
                o.opt("highcut_hz", e.highcut_hz.map(Value::Float));
                o.bool("ping_pong", e.ping_pong, false);
                o.float("mix_percent", e.mix_percent, 100.0);
            }
            Effect::DeEsser(e) => {
                o.float("frequency_hz", e.frequency_hz, 6000.0);
                o.float("threshold_db", e.threshold_db, -30.0);
                o.float("range_db", e.range_db, 6.0);
                o.str("mode", e.mode.as_str(), "split");
                o.bool("listen", e.listen, false);
            }
            Effect::Gate(e) => {
                o.float("threshold_db", e.threshold_db, -40.0);
                o.float("range_db", e.range_db, 40.0);
                o.float("attack_ms", e.attack_ms, 0.5);
                o.float("hold_ms", e.hold_ms, 20.0);
                o.float("release_ms", e.release_ms, 100.0);
                o.float("hysteresis_db", e.hysteresis_db, 3.0);
                o.opt("detector_highpass_hz", e.detector_highpass_hz.map(Value::Float));
                o.opt("detector_lowpass_hz", e.detector_lowpass_hz.map(Value::Float));
                o.opt("sidechain", opt_str(&e.sidechain));
            }
            Effect::Reverb(e) => {
                o.str("space", e.space.as_str(), "diffuse");
                o.float("decay_seconds", e.decay_seconds, 1.5);
                o.float("predelay_ms", e.predelay_ms, 10.0);
                o.float("damping_hz", e.damping_hz, 6000.0);
                o.float("lowcut_hz", e.lowcut_hz, 100.0);
                o.float("width_percent", e.width_percent, 100.0);
                o.float("mix_percent", e.mix_percent, 100.0);
                o.int("seed", e.seed, 0);
            }
            Effect::Chorus(e) => {
                o.float("rate_hz", e.rate_hz, 0.8);
                o.float("depth_ms", e.depth_ms, 3.0);
                o.float("delay_ms", e.delay_ms, 12.0);
                o.float("mix_percent", e.mix_percent, 50.0);
            }
            Effect::Tremolo(e) => {
                e.sweep.dump("tremolo", &mut o);
                o.float("depth_percent", e.depth_percent, 50.0);
            }
            Effect::Phaser(e) => {
                e.sweep.dump("phaser", &mut o);
                o.float("low_hz", e.low_hz, 200.0);
                o.float("high_hz", e.high_hz, 4000.0);
                o.int("stages", e.stages, 4);
                o.float("feedback_percent", e.feedback_percent, 0.0);
                o.float("mix_percent", e.mix_percent, 50.0);
            }
            Effect::Flanger(e) => {
                e.sweep.dump("flanger", &mut o);
                o.float("delay_ms", e.delay_ms, 1.0);
                o.float("depth_ms", e.depth_ms, 4.0);
                o.float("feedback_percent", e.feedback_percent, 50.0);
                o.float("mix_percent", e.mix_percent, 50.0);
            }
            Effect::Saturation(e) => {
                o.str("mode", e.mode.as_str(), "soft");
                o.float("drive_db", e.drive_db, 12.0);
                o.float("output_db", e.output_db, 0.0);
                o.float("mix_percent", e.mix_percent, 100.0);
            }
            Effect::Overdrive(e) => {
                o.float("drive_db", e.drive_db, 24.0);
                o.float("tone_hz", e.tone_hz, 6000.0);
                o.float("output_db", e.output_db, 0.0);
                o.float("mix_percent", e.mix_percent, 100.0);
            }
            Effect::Amp(e) => {
                o.str("voicing", e.voicing.as_str(), "crunch");
                o.float("gain_db", e.gain_db, 12.0);
                o.float("bass_db", e.bass_db, 0.0);
                o.float("mid_db", e.mid_db, 0.0);
                o.float("treble_db", e.treble_db, 0.0);
                o.str("cabinet", e.cabinet.as_str(), "matched");
                o.opt("clean_below_hz", e.clean_below_hz.map(Value::Float));
                o.float("output_db", e.output_db, 0.0);
                o.float("mix_percent", e.mix_percent, 100.0);
            }
            Effect::Exciter(e) => {
                o.str("band", e.band.as_str(), "above");
                o.float("frequency_hz", e.frequency_hz, 3000.0);
                o.str("harmonics", e.harmonics.as_str(), "both");
                o.float("drive_db", e.drive_db, 12.0);
                o.float("mix_percent", e.mix_percent, 50.0);
            }
            Effect::PitchCorrection(e) => {
                o.str("root", &e.root, "C");
                o.str("scale", &e.scale, "chromatic");
                o.float("speed_ms", e.speed_ms, 20.0);
                o.float("vibrato_percent", e.vibrato_percent, 100.0);
                o.float("drift_percent", e.drift_percent, 50.0);
            }
            Effect::Utility(e) => {
                o.float("gain_db", e.gain_db, 0.0);
                o.float("pan", e.pan, 0.0);
                o.float("width_percent", e.width_percent, 100.0);
                o.bool("mono", e.mono, false);
                o.opt("mono_below_hz", e.mono_below_hz.map(Value::Float));
                o.str("invert", e.invert.as_str(), "none");
                o.float("delay_ms", e.delay_ms, 0.0);
            }
            Effect::Analyzer(_) => {}
            Effect::Rack(e) => {
                o.opt("name", opt_str(&e.name));
                o.coll("effects", list(&e.effects, saved, Effect::dump));
            }
            Effect::Device(e) => {
                o.req("name", Value::str(&e.name));
                o.opt("version", e.version.as_deref().map(Value::str));
                o.coll("fields", Value::Dict(e.fields.iter().map(|(k, v)| (Key::str(k), v.to_value())).collect()));
            }
        }
        o.bool("bypass", self.bypass(), false);
        o.done()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    Linear,
    Hold,
}

#[derive(Clone, Debug)]
pub struct Point {
    pub at: Beat,
    pub value: f64,
    pub curve: Curve,
    /// How a linear segment bends: above zero it starts slowly and finishes
    /// fast, below zero the other way, and at zero it is straight.
    pub shape: f64,
}

impl Point {
    const FIELDS: &'static [&'static str] = &["at", "value", "curve", "shape"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Point> {
        let f = Fields::of(ctx, x, "Point", Self::FIELDS)?;
        let before = ctx.count();
        let at = f.req(ctx, "at", beat_field);
        let value = f.req(ctx, "value", |c, x| v::float(c, x, Bounds::NONE));
        let curve = f.opt(ctx, "curve", Curve::Linear, |c, x| {
            v::literal_str(c, x, &["linear", "hold"]).map(|s| {
                if s == "hold" {
                    Curve::Hold
                } else {
                    Curve::Linear
                }
            })
        });
        let shape = f.opt(ctx, "shape", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-1", "1")));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Point {
            at: at?,
            value: value?,
            curve: curve?,
            shape: shape?,
        })
    }

    pub fn at_exact(&self) -> BigRational {
        exact(&self.at)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("at", self.at.to_value());
        o.req("value", Value::Float(self.value));
        o.str(
            "curve",
            match self.curve {
                Curve::Linear => "linear",
                Curve::Hold => "hold",
            },
            "linear",
        );
        o.float("shape", self.shape, 0.0);
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Lane {
    pub param: String,
    pub points: Vec<Point>,
}

impl Lane {
    const FIELDS: &'static [&'static str] = &["param", "points"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Lane> {
        let f = Fields::of(ctx, x, "Lane", Self::FIELDS)?;
        let before = ctx.count();
        let param = f.req(ctx, "param", v::string);
        let points = f.req(ctx, "points", |c, x| v::list(c, x, 1, Some(10000), Point::validate));
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let lane = Lane {
            param: param?,
            points: points?,
        };
        let times: Vec<BigRational> = lane.points.iter().map(Point::at_exact).collect();
        if times.windows(2).any(|w| w[1] < w[0]) {
            ctx.value_error(format!("{}: automation points must be in time order", lane.param));
            return None;
        }
        if times.windows(3).any(|w| w[0] == w[2]) {
            ctx.value_error(format!("{}: at most two points may share a position", lane.param));
            return None;
        }
        Some(lane)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("param", Value::str(&self.param));
        o.req("points", list(&self.points, saved, Point::dump));
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Send {
    pub to: String,
    pub gain_db: f64,
    pub pre_fader: bool,
}

impl Send {
    const FIELDS: &'static [&'static str] = &["to", "gain_db", "pre_fader"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Send> {
        let f = Fields::of(ctx, x, "Send", Self::FIELDS)?;
        let before = ctx.count();
        let to = f.req(ctx, "to", v::string);
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "12")));
        let pre_fader = f.opt(ctx, "pre_fader", false, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Send {
            to: to?,
            gain_db: gain_db?,
            pre_fader: pre_fader?,
        })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("to", Value::str(&self.to));
        o.float("gain_db", self.gain_db, 0.0);
        o.bool("pre_fader", self.pre_fader, false);
        o.done()
    }
}

fn effects_field(ctx: &mut Ctx, f: &Fields) -> Option<Vec<Effect>> {
    f.opt(ctx, "effects", Vec::new(), |c, x| v::list(c, x, 0, Some(32), Effect::validate))
}

fn automation_field(ctx: &mut Ctx, f: &Fields) -> Option<Vec<Lane>> {
    f.opt(ctx, "automation", Vec::new(), |c, x| v::list(c, x, 0, Some(64), Lane::validate))
}

/// Where an audio track records from: an input device's channel or pair,
/// or the song's own sound, a track, a group or the mix, which is
/// resampling. Kept in the song, since a session's input setup is part of
/// it; whether the track is armed is the host's.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// `{device: NAME, channels: [1]}`: part of an input device's name,
    /// ignoring case, or `default` for the input chosen in the audio
    /// settings, else the Mac's default; one channel for a mono take or two
    /// for a stereo one, counted from 1. `{}` is `{device: default}`.
    Device { device: String, channels: Vec<i64> },
    /// `{track: ID}`: another track's sound after its fader, its stem.
    Track(String),
    /// `{group: ID}`: a group's sound after its chain, gain and pan.
    Group(String),
    /// `{master: true}`: the mix after the master's effects.
    Master,
}

impl Input {
    const FIELDS: &'static [&'static str] = &["device", "channels", "track", "group", "master"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Input> {
        let f = Fields::of(ctx, x, "Input", Self::FIELDS)?;
        let before = ctx.count();
        let device = f.opt(ctx, "device", None, opt_string);
        let channels = f.opt(ctx, "channels", None, |c, x| {
            v::optional(c, x, |c, x| v::list(c, x, 1, Some(2), |c, x| v::int(c, x, Bounds::ge_le("1", "64"))))
        });
        let track = f.opt(ctx, "track", None, opt_id);
        let group = f.opt(ctx, "group", None, opt_id);
        let master = f.opt(ctx, "master", false, v::boolean);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let (device, channels, track, group, master) = (device?, channels?, track?, group?, master?);
        let given = [device.is_some(), track.is_some(), group.is_some(), master].iter().filter(|g| **g).count();
        if given > 1 {
            ctx.value_error("An input is one of device, track, group or master: true");
            return None;
        }
        // Nothing given is the input device chosen in the audio settings.
        let device = if given == 0 { Some("default".to_string()) } else { device };
        if channels.is_some() && device.is_none() {
            ctx.value_error("channels go with a device");
            return None;
        }
        Some(match (device, track, group) {
            (Some(device), _, _) => {
                let channels = channels.unwrap_or_else(|| vec![1]);
                if channels.len() == 2 && channels[0] == channels[1] {
                    ctx.value_error("A stereo input is two different channels");
                    return None;
                }
                Input::Device { device, channels }
            }
            (_, Some(track), _) => Input::Track(track),
            (_, _, Some(group)) => Input::Group(group),
            _ => Input::Master,
        })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        let (device, channels, track, group, master) = match self {
            Input::Device { device, channels } => (Some(device.as_str()), Some(channels), None, None, false),
            Input::Track(id) => (None, None, Some(id.as_str()), None, false),
            Input::Group(id) => (None, None, None, Some(id.as_str()), false),
            Input::Master => (None, None, None, None, true),
        };
        o.opt("device", device.map(Value::str));
        // One channel, the first, is what an input has unless told otherwise.
        o.opt(
            "channels",
            channels.filter(|c| c.as_slice() != [1]).map(|c| Value::List(c.iter().map(|n| Value::int(*n)).collect())),
        );
        o.opt("track", track.map(Value::str));
        o.opt("group", group.map(Value::str));
        o.bool("master", master, false);
        o.done()
    }

    /// The input in a few words, as a header or a reply names it.
    pub fn label(&self) -> String {
        match self {
            Input::Device { device, channels } => {
                let name = if device == "default" { "the input device".to_string() } else { device.clone() };
                match channels.as_slice() {
                    [c] => format!("{name} channel {c}"),
                    [a, b] => format!("{name} channels {a}+{b}"),
                    _ => name,
                }
            }
            Input::Track(id) => format!("track {id}"),
            Input::Group(id) => format!("group {id}"),
            Input::Master => "the mix".into(),
        }
    }

    /// Whether the input is the song's own sound rather than a device.
    pub fn resamples(&self) -> bool {
        !matches!(self, Input::Device { .. })
    }
}

/// A track frozen to audio: its instrument and effects rendered to a file
/// that plays in their place, before its fader, until it is unfrozen. What
/// the file was rendered from stays in the song and cannot be edited while
/// it is frozen; the fader, pan, mute, solo and sends stay live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frozen {
    /// The rendered file, relative to the project: `frozen/TRACK.wav`,
    /// stereo 32-bit float at the song's rate.
    pub path: String,
}

impl Frozen {
    const FIELDS: &'static [&'static str] = &["path"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Frozen> {
        let f = Fields::of(ctx, x, "Frozen", Self::FIELDS)?;
        let before = ctx.count();
        let path = f.req(ctx, "path", v::string);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Frozen { path: path? })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("path", Value::str(&self.path));
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub id: String,
    /// What the person calls the track, any text the app shows in place of
    /// the ID; None where the ID is its name. `daw` finds the track by it.
    pub name: Option<String>,
    /// The track's color, one of COLORS; None takes one of DEFAULT_COLORS
    /// by its place among the tracks.
    pub color: Option<String>,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// An audio track's audio clips; a MIDI track has none.
    pub audio: Vec<AudioClip>,
    pub effects: Vec<Effect>,
    pub sends: Vec<Send>,
    pub automation: Vec<Lane>,
    /// A MIDI track's instrument and note clips. Such a track has no audio
    /// clips of its own; it is written with `type: midi` and its note clips
    /// under `clips`. A track without it is an audio track.
    pub midi: Option<Midi>,
    /// The group the track's output goes into instead of the master sum,
    /// one of `groups[]`; None for a track that goes to the master.
    pub group: Option<String>,
    /// Where an audio track records from; None for a track that records
    /// nothing. A MIDI track has none.
    pub input: Option<Input>,
    /// The track frozen to audio, or None while it plays its own content.
    pub frozen: Option<Frozen>,
}

static NO_PADS: LazyLock<IndexMap<String, Pad>> = LazyLock::new(IndexMap::new);

/// What a key that songs before note clips had must hold now: nothing. An
/// audio track was written with `pads: {}` until patterns were removed
/// (D191), so an empty one is read and not written again.
fn gone(ctx: &mut Ctx, x: &Value, what: &str) -> Option<()> {
    let empty = match x {
        Value::Dict(d) => d.is_empty(),
        Value::List(l) => l.is_empty(),
        Value::None => true,
        _ => false,
    };
    if empty {
        return Some(());
    }
    ctx.value_error(format!(
        "{what} are how songs before note clips played drums, and are gone: a kit is a Drum Rack on a MIDI track played by note clips (daw describe sampler.drum_rack). A song that holds them is converted when it is read from its file."
    ));
    None
}

impl Track {
    const FIELDS: &'static [&'static str] = &[
        "id", "name", "color", "gain_db", "pan", "mute", "solo", "group", "input", "frozen", "pads", "clips", "audio", "effects", "sends", "automation",
    ];
    const MIDI_FIELDS: &'static [&'static str] = &[
        "id", "name", "color", "type", "gain_db", "pan", "mute", "solo", "group", "frozen", "instrument", "midi_effects", "clips", "effects", "sends", "automation",
    ];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Track> {
        let midi = match x {
            Value::Dict(d) => match d.get(&Key::str("type")) {
                Some(tag) => {
                    ctx.key("type", |c| v::literal_str(c, tag, &["midi"]))?;
                    true
                }
                None => false,
            },
            _ => false,
        };
        let known = if midi { Self::MIDI_FIELDS } else { Self::FIELDS };
        let f = Fields::of(ctx, x, "Track", known)?;
        let before = ctx.count();
        let id = f.req(ctx, "id", id_field);
        let name = f.opt(ctx, "name", None, opt_name);
        let color = f.opt(ctx, "color", None, opt_color);
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let pan = f.opt(ctx, "pan", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-1", "1")));
        let mute = f.opt(ctx, "mute", false, v::boolean);
        let solo = f.opt(ctx, "solo", false, v::boolean);
        let group = f.opt(ctx, "group", None, opt_id);
        let input = if midi { Some(None) } else { f.opt(ctx, "input", None, |c, x| v::optional(c, x, Input::validate)) };
        let frozen = f.opt(ctx, "frozen", None, |c, x| v::optional(c, x, Frozen::validate));
        let (audio, notes) = if midi {
            let instrument = f.opt(ctx, "instrument", None, |c, x| v::optional(c, x, Instrument::validate));
            let clips = f.opt(ctx, "clips", Vec::new(), |c, x| v::list(c, x, 0, None, NoteClip::validate));
            let midi_effects = f.opt(ctx, "midi_effects", Vec::new(), |c, x| {
                let list = v::list(c, x, 0, Some(MAX_MIDI_CHAIN), MidiEffect::validate)?;
                let ids: Vec<&str> = list.iter().filter_map(MidiEffect::id).filter(|i| !i.is_empty()).collect();
                if ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
                    c.value_error("MIDI effect IDs must be unique within the track");
                    return None;
                }
                Some(list)
            });
            let notes = match (instrument, clips, midi_effects) {
                (Some(instrument), Some(clips), Some(midi_effects)) => Some(Some(Midi { instrument, clips, midi_effects, made: Default::default() })),
                _ => None,
            };
            (Some(Vec::new()), notes)
        } else {
            f.opt(ctx, "pads", (), |c, x| gone(c, x, "Pads on a track"));
            f.opt(ctx, "clips", (), |c, x| gone(c, x, "Pattern clips"));
            let audio = f.opt(ctx, "audio", Vec::new(), |c, x| v::list(c, x, 0, None, AudioClip::validate));
            (audio, Some(None))
        };
        let effects = effects_field(ctx, &f);
        let sends = f.opt(ctx, "sends", Vec::new(), |c, x| v::list(c, x, 0, Some(16), Send::validate));
        let automation = automation_field(ctx, &f);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Track {
            id: id?,
            name: name?,
            color: color?,
            gain_db: gain_db?,
            pan: pan?,
            mute: mute?,
            solo: solo?,
            audio: audio?,
            effects: effects?,
            sends: sends?,
            automation: automation?,
            midi: notes?,
            group: group?,
            input: input?,
            frozen: frozen?,
        })
    }

    pub fn sidechains(&self) -> Vec<&str> {
        self.effects.iter().filter_map(Effect::sidechain).collect()
    }

    /// The pads its sounds come from: a MIDI track's sampler's, or none.
    pub fn sound_pads(&self) -> &IndexMap<String, Pad> {
        self.midi.as_ref().and_then(Midi::sampler).map_or(&NO_PADS, |s| &s.pads)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.opt("name", self.name.as_ref().map(|n| Value::str(n)));
        o.opt("color", self.color.as_ref().map(|c| Value::str(c)));
        if self.midi.is_some() {
            o.req("type", Value::str("midi"));
        }
        o.float("gain_db", self.gain_db, 0.0);
        o.float("pan", self.pan, 0.0);
        o.bool("mute", self.mute, false);
        o.bool("solo", self.solo, false);
        o.opt("group", self.group.as_ref().map(|g| Value::str(g)));
        if self.midi.is_none() {
            o.opt("input", self.input.as_ref().map(|i| i.dump(saved)));
        }
        o.opt("frozen", self.frozen.as_ref().map(|z| z.dump(saved)));
        match &self.midi {
            Some(m) => {
                o.opt("instrument", m.instrument.as_ref().map(|i| i.dump(saved)));
                o.coll("midi_effects", list(&m.midi_effects, saved, MidiEffect::dump));
                o.coll("clips", list(&m.clips, saved, NoteClip::dump));
            }
            None => o.coll("audio", list(&self.audio, saved, AudioClip::dump)),
        }
        o.coll("effects", list(&self.effects, saved, Effect::dump));
        o.coll("sends", list(&self.sends, saved, Send::dump));
        o.coll("automation", list(&self.automation, saved, Lane::dump));
        o.done()
    }
}

/// A group: the tracks and groups that name it summed through its own
/// chain, gain and pan, then to its own group or the master and to the
/// returns it sends to, as a drum bus.
#[derive(Clone, Debug)]
pub struct Group {
    pub id: String,
    /// What the person calls the group, shown in place of the ID.
    pub name: Option<String>,
    /// The group's color, one of COLORS; None takes one of DEFAULT_COLORS.
    pub color: Option<String>,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// The group this group's output goes into instead of the master sum,
    /// one of `groups[]`; None for a group that goes to the master.
    pub group: Option<String>,
    pub effects: Vec<Effect>,
    pub sends: Vec<Send>,
    pub automation: Vec<Lane>,
}

impl Group {
    const FIELDS: &'static [&'static str] = &["id", "name", "color", "gain_db", "pan", "mute", "solo", "group", "effects", "sends", "automation"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Group> {
        let f = Fields::of(ctx, x, "Group", Self::FIELDS)?;
        let before = ctx.count();
        let id = f.req(ctx, "id", id_field);
        let name = f.opt(ctx, "name", None, opt_name);
        let color = f.opt(ctx, "color", None, opt_color);
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let pan = f.opt(ctx, "pan", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-1", "1")));
        let mute = f.opt(ctx, "mute", false, v::boolean);
        let solo = f.opt(ctx, "solo", false, v::boolean);
        let group = f.opt(ctx, "group", None, opt_id);
        let effects = effects_field(ctx, &f);
        let sends = f.opt(ctx, "sends", Vec::new(), |c, x| v::list(c, x, 0, Some(16), Send::validate));
        let automation = automation_field(ctx, &f);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Group {
            id: id?,
            name: name?,
            color: color?,
            gain_db: gain_db?,
            pan: pan?,
            mute: mute?,
            solo: solo?,
            group: group?,
            effects: effects?,
            sends: sends?,
            automation: automation?,
        })
    }

    pub fn sidechains(&self) -> Vec<&str> {
        self.effects.iter().filter_map(Effect::sidechain).collect()
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.opt("name", self.name.as_ref().map(|n| Value::str(n)));
        o.opt("color", self.color.as_ref().map(|c| Value::str(c)));
        o.float("gain_db", self.gain_db, 0.0);
        o.float("pan", self.pan, 0.0);
        o.bool("mute", self.mute, false);
        o.bool("solo", self.solo, false);
        o.opt("group", self.group.as_ref().map(|g| Value::str(g)));
        o.coll("effects", list(&self.effects, saved, Effect::dump));
        o.coll("sends", list(&self.sends, saved, Send::dump));
        o.coll("automation", list(&self.automation, saved, Lane::dump));
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Return {
    pub id: String,
    /// What the person calls the return, shown in place of the ID.
    pub name: Option<String>,
    /// The return's color, one of COLORS; None has none.
    pub color: Option<String>,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    /// The group this return's output goes into instead of the master sum,
    /// one of `groups[]`; None for a return that goes to the master.
    pub group: Option<String>,
    pub effects: Vec<Effect>,
    pub automation: Vec<Lane>,
}

impl Return {
    const FIELDS: &'static [&'static str] = &["id", "name", "color", "gain_db", "pan", "mute", "group", "effects", "automation"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Return> {
        let f = Fields::of(ctx, x, "Return", Self::FIELDS)?;
        let before = ctx.count();
        let id = f.req(ctx, "id", id_field);
        let name = f.opt(ctx, "name", None, opt_name);
        let color = f.opt(ctx, "color", None, opt_color);
        let gain_db = f.opt(ctx, "gain_db", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let pan = f.opt(ctx, "pan", 0.0, |c, x| v::float(c, x, Bounds::ge_le("-1", "1")));
        let mute = f.opt(ctx, "mute", false, v::boolean);
        let group = f.opt(ctx, "group", None, opt_id);
        let effects = effects_field(ctx, &f);
        let automation = automation_field(ctx, &f);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Return {
            id: id?,
            name: name?,
            color: color?,
            gain_db: gain_db?,
            pan: pan?,
            mute: mute?,
            group: group?,
            effects: effects?,
            automation: automation?,
        })
    }

    pub fn sidechains(&self) -> Vec<&str> {
        self.effects.iter().filter_map(Effect::sidechain).collect()
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.opt("name", self.name.as_ref().map(|n| Value::str(n)));
        o.opt("color", self.color.as_ref().map(|c| Value::str(c)));
        o.float("gain_db", self.gain_db, 0.0);
        o.float("pan", self.pan, 0.0);
        o.bool("mute", self.mute, false);
        o.opt("group", self.group.as_ref().map(|g| Value::str(g)));
        o.coll("effects", list(&self.effects, saved, Effect::dump));
        o.coll("automation", list(&self.automation, saved, Lane::dump));
        o.done()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Master {
    pub effects: Vec<Effect>,
    pub automation: Vec<Lane>,
}

impl Master {
    const FIELDS: &'static [&'static str] = &["effects", "automation"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Master> {
        let f = Fields::of(ctx, x, "Master", Self::FIELDS)?;
        let before = ctx.count();
        let effects = effects_field(ctx, &f);
        let automation = automation_field(ctx, &f);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Master {
            effects: effects?,
            automation: automation?,
        })
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.coll("effects", list(&self.effects, saved, Effect::dump));
        o.coll("automation", list(&self.automation, saved, Lane::dump));
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Section {
    pub id: String,
    pub at: Beat,
    pub length_beats: Beat,
}

impl Section {
    const FIELDS: &'static [&'static str] = &["id", "at", "length_beats"];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Section> {
        let f = Fields::of(ctx, x, "Section", Self::FIELDS)?;
        let before = ctx.count();
        let id = f.req(ctx, "id", v::string);
        let at = f.req(ctx, "at", v::beat);
        let length_beats = f.req(ctx, "length_beats", v::beat);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        let s = Section {
            id: id?,
            at: at?,
            length_beats: length_beats?,
        };
        let check = || -> Result<(), String> {
            exact_beat(&s.at)?;
            if !exact_beat(&s.length_beats)?.is_positive() {
                return Err("Section length must be positive".into());
            }
            Ok(())
        };
        if let Err(msg) = check() {
            ctx.value_error(msg);
            return None;
        }
        Some(s)
    }

    pub fn at_exact(&self) -> BigRational {
        exact(&self.at)
    }

    pub fn length_exact(&self) -> BigRational {
        exact(&self.length_beats)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.req("at", self.at.to_value());
        o.req("length_beats", self.length_beats.to_value());
        o.done()
    }
}

/// A note the person left at a beat while listening: "too busy", "love
/// this". It plays nothing; the agent reads it with `daw marker list`.
#[derive(Clone, Debug)]
pub struct Marker {
    /// Unique among the song's markers. A marker written without one is
    /// given the next free `mN` when the song is validated.
    pub id: String,
    pub at: Beat,
    pub text: String,
}

impl Marker {
    const FIELDS: &'static [&'static str] = &["id", "at", "text"];
    /// The most characters a marker's text holds.
    pub const TEXT_LIMIT: usize = 200;

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Marker> {
        let f = Fields::of(ctx, x, "Marker", Self::FIELDS)?;
        let before = ctx.count();
        let id = f.opt(ctx, "id", String::new(), id_field);
        let at = f.req(ctx, "at", beat_field);
        let text = f.opt(ctx, "text", String::new(), |c, x| {
            let text = v::string(c, x)?;
            if text.chars().count() > Self::TEXT_LIMIT {
                c.error("string_too_long", format!("String should have at most {} characters", Self::TEXT_LIMIT));
                return None;
            }
            Some(text)
        });
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Marker {
            id: id?,
            at: at?,
            text: text?,
        })
    }

    pub fn at_exact(&self) -> BigRational {
        exact(&self.at)
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.req("id", Value::str(&self.id));
        o.req("at", self.at.to_value());
        o.str("text", &self.text, "");
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    pub title: String,
    pub tempo: f64,
    pub time_signature: String,
    pub sample_rate: i64,
    pub length_beats: Beat,
    pub master_gain_db: f64,
    pub end_fade_ms: f64,
    pub stretcher: Stretcher,
}

impl Session {
    const FIELDS: &'static [&'static str] = &[
        "title", "tempo", "time_signature", "sample_rate", "length_beats", "master_gain_db", "end_fade_ms",
        "stretcher",
    ];

    fn validate(ctx: &mut Ctx, x: &Value) -> Option<Session> {
        let f = Fields::of(ctx, x, "Session", Self::FIELDS)?;
        let before = ctx.count();
        let title = f.opt(ctx, "title", "Untitled".to_string(), v::string);
        let tempo = f.opt(ctx, "tempo", 144.0, |c, x| v::float(c, x, Bounds::ge_le("20", "400")));
        let time_signature = f.opt(ctx, "time_signature", "4/4".to_string(), |c, x| match x {
            Value::Str(s) => match crate::Meter::parse(s) {
                Ok(m) => Some(m.text()),
                Err(msg) => {
                    c.error("value_error", msg);
                    None
                }
            },
            _ => {
                c.error("string_type", "Input should be a valid string");
                None
            }
        });
        let sample_rate = f.opt(ctx, "sample_rate", 48000, |c, x| v::literal_int(c, x, &[44100, 48000]));
        let length_beats = f.opt(ctx, "length_beats", Beat::int(16), |c, x| {
            let b = v::beat(c, x)?;
            match exact_beat(&b) {
                Ok(l) if l.is_positive() => Some(b),
                Ok(_) => {
                    c.value_error("Session length must be positive");
                    None
                }
                Err(msg) => {
                    c.value_error(msg);
                    None
                }
            }
        });
        let master_gain_db = f.opt(ctx, "master_gain_db", -6.0, |c, x| v::float(c, x, Bounds::ge_le("-96", "24")));
        let end_fade_ms = f.opt(ctx, "end_fade_ms", 20.0, |c, x| v::float(c, x, Bounds::ge_le("0", "10000")));
        let stretcher = f.opt(ctx, "stretcher", Stretcher::Signalsmith, |c, x| {
            v::literal_str(c, x, &["signalsmith", "rubberband"]).map(|m| {
                if m == "rubberband" {
                    Stretcher::Rubberband
                } else {
                    Stretcher::Signalsmith
                }
            })
        });
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        Some(Session {
            title: title?,
            tempo: tempo?,
            time_signature: time_signature?,
            sample_rate: sample_rate?,
            length_beats: length_beats?,
            master_gain_db: master_gain_db?,
            end_fade_ms: end_fade_ms?,
            stretcher: stretcher?,
        })
    }

    pub fn length_exact(&self) -> BigRational {
        exact(&self.length_beats)
    }

    /// The song's one time signature, read from the field validation held
    /// to the form `Meter` reads.
    pub fn meter(&self) -> crate::Meter {
        crate::Meter::parse(&self.time_signature).unwrap_or_default()
    }

    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.str("title", &self.title, "Untitled");
        o.float("tempo", self.tempo, 144.0);
        o.str("time_signature", &self.time_signature, "4/4");
        o.int("sample_rate", self.sample_rate, 48000);
        o.beat("length_beats", &self.length_beats, &Beat::int(16));
        o.float("master_gain_db", self.master_gain_db, -6.0);
        o.float("end_fade_ms", self.end_fade_ms, 20.0);
        o.str("stretcher", self.stretcher.as_str(), "signalsmith");
        o.done()
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub session: Session,
    pub samples: IndexMap<String, Sample>,
    pub tracks: Vec<Track>,
    pub groups: Vec<Group>,
    pub returns: Vec<Return>,
    pub sections: Vec<Section>,
    pub markers: Vec<Marker>,
    pub master: Master,
}

/// A group, or a return in a group, by its place in the lists given to
/// `stage_order`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Group(usize),
    Return(usize),
}

/// The order groups and the returns in them are mixed in: a return after
/// the groups that send to it, a group after the groups and returns in it;
/// otherwise in the order given, which has every group after the groups in
/// it, as `Project::group_order` gives them. A return whose group is not
/// among them goes to the master and is not a stage.
pub fn stage_order(groups: &[&Group], returns: &[&Return]) -> Vec<Stage> {
    let grouped = |r: &Return| r.group.as_deref().is_some_and(|g| groups.iter().any(|x| x.id == g));
    let nodes: Vec<Stage> = (0..groups.len())
        .map(Stage::Group)
        .chain(returns.iter().enumerate().filter(|(_, r)| grouped(r)).map(|(i, _)| Stage::Return(i)))
        .collect();
    // What must be mixed before a stage.
    let before = |n: Stage| -> Vec<Stage> {
        match n {
            Stage::Group(i) => {
                let id = groups[i].id.as_str();
                let inner = groups.iter().enumerate().filter(|(_, c)| c.group.as_deref() == Some(id)).map(|(c, _)| Stage::Group(c));
                let into = returns.iter().enumerate().filter(|(_, r)| r.group.as_deref() == Some(id)).map(|(r, _)| Stage::Return(r));
                inner.chain(into).collect()
            }
            Stage::Return(i) => {
                let id = returns[i].id.as_str();
                groups.iter().enumerate().filter(|(_, g)| g.sends.iter().any(|s| s.to == id)).map(|(g, _)| Stage::Group(g)).collect()
            }
        }
    };
    let mut order: Vec<Stage> = Vec::new();
    while order.len() < nodes.len() {
        match nodes.iter().find(|n| !order.contains(n) && before(**n).iter().all(|b| order.contains(b))) {
            Some(n) => order.push(*n),
            // A loop, which the rules refuse: the rest as given.
            None => order.extend(nodes.iter().filter(|n| !order.contains(n)).copied().collect::<Vec<_>>()),
        }
    }
    order
}

impl Project {
    const FIELDS: &'static [&'static str] = &[
        "schema_version", "session", "samples", "patterns", "tracks", "groups", "returns", "sections", "markers",
        "master",
    ];

    /// `Project.model_validate`: the whole tree, then the reference rules.
    pub fn validate(x: &Value) -> Result<Project, crate::validate::ValidationError> {
        let mut ctx = Ctx::default();
        let project = Self::fields(&mut ctx, x);
        match project {
            Some(p) if ctx.errors.is_empty() => match rules::references(&p) {
                Ok(()) => Ok(p),
                Err(msg) => {
                    ctx.value_error(msg);
                    Err(crate::validate::ValidationError { errors: ctx.errors })
                }
            },
            _ => Err(crate::validate::ValidationError { errors: ctx.errors }),
        }
    }

    fn fields(ctx: &mut Ctx, x: &Value) -> Option<Project> {
        let f = Fields::of(ctx, x, "Project", Self::FIELDS)?;
        let before = ctx.count();
        // The version a song is written with follows from what it holds.
        let schema = f.opt(ctx, "schema_version", 1, |c, x| v::literal_int(c, x, &[1, 2, 3]));
        let session = f.req(ctx, "session", Session::validate);
        let samples = f.opt(ctx, "samples", IndexMap::new(), |c, x| v::str_dict(c, x, Sample::validate));
        f.opt(ctx, "patterns", (), |c, x| gone(c, x, "Patterns"));
        let tracks = f.opt(ctx, "tracks", Vec::new(), |c, x| v::list(c, x, 0, None, Track::validate));
        let groups = f.opt(ctx, "groups", Vec::new(), |c, x| v::list(c, x, 0, None, Group::validate));
        let returns = f.opt(ctx, "returns", Vec::new(), |c, x| v::list(c, x, 0, None, Return::validate));
        let sections = f.opt(ctx, "sections", Vec::new(), |c, x| v::list(c, x, 0, None, Section::validate));
        let markers = f.opt(ctx, "markers", Vec::new(), |c, x| v::list(c, x, 0, None, Marker::validate));
        let master = f.opt(ctx, "master", Master::default(), Master::validate);
        f.finish(ctx);
        if ctx.count() > before {
            return None;
        }
        schema?;
        let mut tracks = tracks?;
        let clips = || tracks.iter().filter_map(|t| t.midi.as_ref()).flat_map(|m| &m.clips);
        let mut seen = std::collections::HashSet::new();
        if let Some(c) = clips().find(|c| !c.id.is_empty() && !seen.insert(c.id.as_str())) {
            ctx.value_error(format!("Two note clips have the ID {}", c.id));
            return None;
        }
        assign_ids(tracks.iter_mut().filter_map(|t| t.midi.as_mut()).flat_map(|m| &mut m.clips).map(|c| &mut c.id), "clip");
        let mut markers = markers?;
        let mut seen = std::collections::HashSet::new();
        if let Some(m) = markers.iter().find(|m| !m.id.is_empty() && !seen.insert(m.id.as_str())) {
            ctx.value_error(format!("Two markers have the ID {}", m.id));
            return None;
        }
        assign_ids(markers.iter_mut().map(|m| &mut m.id), "m");
        Some(Project {
            session: session?,
            samples: samples?,
            tracks,
            groups: groups?,
            returns: returns?,
            sections: sections?,
            markers,
            master: master?,
        })
    }

    /// 3 for a song whose tempo changes or with a warped clip, which an
    /// engine that knows only versions 1 and 2 refuses rather than playing
    /// everything after the first change, or the warped clip, at the wrong time; 2 for a song with a MIDI track, which
    /// an engine that knows only version 1 refuses; otherwise 1, so that such
    /// a song saves as it did.
    pub fn schema_version(&self) -> i64 {
        if self.tempo_lane().is_some() || self.tracks.iter().any(|t| t.audio.iter().any(|c| c.warp.is_some())) {
            3
        } else if self.tracks.iter().any(|t| t.midi.is_some()) {
            2
        } else {
            1
        }
    }

    /// `model_dump(mode="json")`, or with `saved` the form `save` writes, minus
    /// the leading `schema_version` of a version 1 song.
    pub fn dump(&self, saved: bool) -> Value {
        let mut o = Out::new(saved);
        o.int("schema_version", self.schema_version(), 1);
        o.req("session", self.session.dump(saved));
        o.coll("samples", str_map(&self.samples, saved, Sample::dump));
        o.coll("tracks", list(&self.tracks, saved, Track::dump));
        o.coll("groups", list(&self.groups, saved, Group::dump));
        o.coll("returns", list(&self.returns, saved, Return::dump));
        o.coll("sections", list(&self.sections, saved, Section::dump));
        o.coll("markers", list(&self.markers, saved, Marker::dump));
        let master = self.master.dump(saved);
        let default_master = self.master.effects.is_empty() && self.master.automation.is_empty();
        if !(saved && default_master) {
            o.req("master", master);
        }
        o.done()
    }

    pub fn track(&self, id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// The color the track at `i` is drawn in: its own, or one of
    /// DEFAULT_COLORS by its place among the tracks, the first the first.
    pub fn track_color(&self, i: usize) -> &str {
        self.tracks.get(i).and_then(|t| t.color.as_deref()).unwrap_or(DEFAULT_COLORS[i % DEFAULT_COLORS.len()])
    }

    /// The color the group at `i` is drawn in: its own, or
    /// `default_group_color(i)`.
    pub fn group_color(&self, i: usize) -> &str {
        self.groups.get(i).and_then(|g| g.color.as_deref()).unwrap_or(default_group_color(i))
    }

    /// The track that `r` names, by its ID or by its exact name.
    pub fn find_track(&self, r: &str) -> Result<&Track, String> {
        let rows: Vec<(&str, Option<&str>)> = self.tracks.iter().map(|t| (t.id.as_str(), t.name.as_deref())).collect();
        let id = by_name("tracks", &rows, r)?.ok_or_else(|| {
            let ids: Vec<&str> = rows.iter().map(|(id, _)| *id).collect();
            if ids.is_empty() {
                format!("No track {r}; the song has no tracks")
            } else {
                format!("No track {r}; the tracks are {}", ids.join(", "))
            }
        })?;
        Ok(self.track(id).expect("found"))
    }

    /// The ID of the track, group or return that `r` names, by its ID or
    /// by its exact name; None where nothing does.
    pub fn find_row(&self, r: &str) -> Result<Option<&str>, String> {
        let rows: Vec<(&str, Option<&str>)> = (self.tracks.iter().map(|t| (t.id.as_str(), t.name.as_deref())))
            .chain(self.groups.iter().map(|g| (g.id.as_str(), g.name.as_deref())))
            .chain(self.returns.iter().map(|x| (x.id.as_str(), x.name.as_deref())))
            .collect();
        by_name("rows", &rows, r)
    }

    /// What a track's frozen file was rendered from, as a value: its audio
    /// clips or its instrument and note clips, its effects, the lanes on
    /// them and the samples they name. The fader, pan, mute, solo, sends and their lanes are not in
    /// it: they stay live while the track is frozen. What keys its
    /// sidechains from other tracks is not in it either.
    pub fn frozen_content(&self, track: &Track) -> Value {
        let mixer = |lane: &Lane| lane.param == "gain_db" || lane.param == "pan" || lane.param.starts_with("sends.");
        let mut d = Dict::new();
        match &track.midi {
            Some(m) => {
                d.insert(Key::str("instrument"), m.instrument.as_ref().map_or(Value::None, |i| i.dump(false)));
                d.insert(Key::str("midi_effects"), Value::List(m.midi_effects.iter().map(|e| e.dump(false)).collect()));
                d.insert(Key::str("clips"), Value::List(m.clips.iter().map(|c| c.dump(false)).collect()));
            }
            None => {
                // An audio track's pads and pattern clips, empty, as frozen
                // files were made before patterns were removed, so that
                // they stay current.
                d.insert(Key::str("pads"), Value::Dict(Dict::new()));
                d.insert(Key::str("clips"), Value::List(Vec::new()));
                d.insert(Key::str("audio"), Value::List(track.audio.iter().map(|c| c.dump(false)).collect()));
            }
        }
        d.insert(Key::str("effects"), Value::List(track.effects.iter().map(|e| e.dump(false)).collect()));
        d.insert(
            Key::str("automation"),
            Value::List(track.automation.iter().filter(|l| !mixer(l)).map(|l| l.dump(false)).collect()),
        );
        d.insert(Key::str("patterns"), Value::Dict(Dict::new()));
        let mut samples = Dict::new();
        for name in track.sound_pads().values().map(|p| &p.sample).chain(track.audio.iter().map(|c| &c.sample)) {
            if let Some(s) = self.samples.get(name) {
                samples.entry(Key::str(name)).or_insert_with(|| s.dump(false));
            }
        }
        d.insert(Key::str("samples"), Value::Dict(samples));
        Value::Dict(d)
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The tracks in a group, in document order: the ones that name it,
    /// not those of the groups in it.
    pub fn members(&self, group_id: &str) -> Vec<&Track> {
        self.tracks.iter().filter(|t| t.group.as_deref() == Some(group_id)).collect()
    }

    /// The groups in a group, in document order.
    pub fn child_groups(&self, group_id: &str) -> Vec<&Group> {
        self.groups.iter().filter(|g| g.group.as_deref() == Some(group_id)).collect()
    }

    /// The groups a group is in, nearest first, up to the one that goes to
    /// the master. Stops where a group comes round again, so a cycle ends.
    pub fn ancestors(&self, group_id: &str) -> Vec<&Group> {
        let mut out: Vec<&Group> = Vec::new();
        let mut at = self.group(group_id).and_then(|g| g.group.as_deref());
        while let Some(id) = at {
            if id == group_id || out.iter().any(|g| g.id == id) {
                break;
            }
            match self.group(id) {
                Some(g) => {
                    out.push(g);
                    at = g.group.as_deref();
                }
                None => break,
            }
        }
        out
    }

    /// The groups a track is in, nearest first.
    pub fn track_ancestors(&self, track: &Track) -> Vec<&Group> {
        match track.group.as_deref().and_then(|g| self.group(g)) {
            Some(g) => std::iter::once(g).chain(self.ancestors(&g.id)).collect(),
            None => Vec::new(),
        }
    }

    /// Every group under a group, the nearest first, in document order
    /// within a level.
    pub fn descendant_groups(&self, group_id: &str) -> Vec<&Group> {
        let mut out: Vec<&Group> = Vec::new();
        let mut front: Vec<&str> = vec![group_id];
        let mut i = 0;
        while i < front.len() {
            for g in self.child_groups(front[i]) {
                if g.id != group_id && !out.iter().any(|x| x.id == g.id) {
                    out.push(g);
                    front.push(&g.id);
                }
            }
            i += 1;
        }
        out
    }

    /// Every track under a group, its own and those of the groups in it,
    /// in document order.
    pub fn tracks_under(&self, group_id: &str) -> Vec<&Track> {
        self.tracks.iter().filter(|t| self.track_ancestors(t).iter().any(|g| g.id == group_id)).collect()
    }

    /// The groups with every group after the groups in it, so that a
    /// group's sum is made before it is summed into its own group;
    /// document order otherwise.
    pub fn group_order(&self) -> Vec<&Group> {
        let mut order: Vec<&Group> = Vec::new();
        while order.len() < self.groups.len() {
            let before = order.len();
            for g in &self.groups {
                let placed = |id: &str| order.iter().any(|x| x.id == id);
                if !placed(&g.id) && self.child_groups(&g.id).iter().all(|c| placed(&c.id)) {
                    order.push(g);
                }
            }
            if order.len() == before {
                // A cycle, which the rules refuse: the rest in document order.
                let rest: Vec<&Group> = self.groups.iter().filter(|g| !order.iter().any(|x| x.id == g.id)).collect();
                order.extend(rest);
            }
        }
        order
    }

    /// The returns whose output goes into a group, in document order.
    pub fn returns_in(&self, group_id: &str) -> Vec<&Return> {
        self.returns.iter().filter(|r| r.group.as_deref() == Some(group_id)).collect()
    }

    /// The returns in a group or in a group under it, in document order.
    pub fn returns_under(&self, group_id: &str) -> Vec<&Return> {
        self.returns
            .iter()
            .filter(|r| r.group.as_deref().is_some_and(|g| g == group_id || self.ancestors(g).iter().any(|a| a.id == group_id)))
            .collect()
    }

    /// A way a return's sound comes back to it, which the rules refuse: a
    /// return in a group that sends to it, directly or through the groups
    /// and returns between. Each step as words, "verb is in vocals",
    /// "vocals sends to verb"; None when there is none.
    pub fn return_cycle(&self) -> Option<(String, Vec<String>)> {
        // Where a channel's sound goes: a group into its group and the
        // returns it sends to, a return into its group.
        let next = |id: &str| -> Vec<(String, String)> {
            if let Some(g) = self.group(id) {
                let into = g.group.iter().map(|p| (p.clone(), format!("{id} is in {p}")));
                let sent = g.sends.iter().map(|s| (s.to.clone(), format!("{id} sends to {}", s.to)));
                into.chain(sent).collect()
            } else {
                self.returns
                    .iter()
                    .find(|r| r.id == id)
                    .and_then(|r| r.group.clone())
                    .map(|p| vec![(p.clone(), format!("{id} is in {p}"))])
                    .unwrap_or_default()
            }
        };
        for r in self.returns.iter().filter(|r| r.group.is_some()) {
            // Breadth first from the return, each place with the steps to it.
            let mut seen: Vec<(String, Vec<String>)> = vec![(r.id.clone(), Vec::new())];
            let mut i = 0;
            while i < seen.len() {
                let (at, steps) = seen[i].clone();
                for (to, step) in next(&at) {
                    let mut path = steps.clone();
                    path.push(step);
                    if to == r.id {
                        return Some((r.id.clone(), path));
                    }
                    if !seen.iter().any(|(s, _)| *s == to) {
                        seen.push((to, path));
                    }
                }
                i += 1;
            }
        }
        None
    }

    /// Groups with a send to `return_id`, in document order.
    pub fn sending_groups(&self, return_id: &str) -> Vec<&str> {
        self.groups
            .iter()
            .filter(|g| g.sends.iter().any(|s| s.to == return_id))
            .map(|g| g.id.as_str())
            .collect()
    }

    /// Tracks with sidechain sources first; otherwise document order.
    pub fn render_order(&self) -> Vec<&Track> {
        let mut done: Vec<&str> = Vec::new();
        let mut order: Vec<&Track> = Vec::new();
        while order.len() < self.tracks.len() {
            for t in &self.tracks {
                if !done.contains(&t.id.as_str()) && t.sidechains().iter().all(|s| done.contains(s)) {
                    done.push(&t.id);
                    order.push(t);
                    break;
                }
            }
        }
        order
    }

    /// Tracks with a send to `return_id`, in document order.
    pub fn senders(&self, return_id: &str) -> Vec<&str> {
        self.tracks
            .iter()
            .filter(|t| t.sends.iter().any(|s| s.to == return_id))
            .map(|t| t.id.as_str())
            .collect()
    }

    /// Every track whose audio feeds a track's, group's or return's
    /// detectors, directly or not.
    pub fn sidechain_sources(&self, channel_id: &str) -> Vec<String> {
        let direct: Vec<&str> = match self.track(channel_id) {
            Some(t) => t.sidechains(),
            None => match self.group(channel_id) {
                Some(g) => g.sidechains(),
                None => self
                    .returns
                    .iter()
                    .find(|r| r.id == channel_id)
                    .map(Return::sidechains)
                    .unwrap_or_default(),
            },
        };
        let mut found: Vec<String> = Vec::new();
        let mut stack: Vec<String> = direct.into_iter().map(str::to_string).collect();
        while let Some(s) = stack.pop() {
            if !found.contains(&s) {
                if let Some(t) = self.track(&s) {
                    stack.extend(t.sidechains().into_iter().map(str::to_string));
                }
                found.push(s);
            }
        }
        found
    }
}

impl Default for Project {
    /// `Project(session=Session())`.
    fn default() -> Self {
        Project {
            session: Session {
                title: "Untitled".into(),
                tempo: 144.0,
                time_signature: "4/4".into(),
                sample_rate: 48000,
                length_beats: Beat::int(16),
                master_gain_db: -6.0,
                end_fade_ms: 20.0,
                stretcher: Stretcher::Signalsmith,
            },
            samples: IndexMap::new(),
            tracks: Vec::new(),
            groups: Vec::new(),
            returns: Vec::new(),
            sections: Vec::new(),
            markers: Vec::new(),
            master: Master::default(),
        }
    }
}

/// Of rows as (ID, name), the ID of the one `r` names: by its ID first,
/// then by a name one row alone has. Two with that name are refused.
fn by_name<'a>(what: &str, rows: &[(&'a str, Option<&'a str>)], r: &str) -> Result<Option<&'a str>, String> {
    if let Some((id, _)) = rows.iter().find(|(id, _)| *id == r) {
        return Ok(Some(id));
    }
    let named: Vec<&str> = rows.iter().filter(|(_, n)| *n == Some(r)).map(|(id, _)| *id).collect();
    match named.as_slice() {
        [] => Ok(None),
        [id] => Ok(Some(id)),
        many => Err(format!("{} {what} are named {r:?}: {}; name one by its ID", many.len(), many.join(", "))),
    }
}
