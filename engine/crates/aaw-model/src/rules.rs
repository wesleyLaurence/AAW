//! Rules that span models: note names, automation targets and the references
//! a project is checked for, with the messages the Python model gave.

use crate::beat::{float_fraction, parse_fraction};
use crate::pyfmt::{float_repr, format_g};
use crate::schema::{Effect, Group, Lane, Project, Return, Send, Track};
use num_rational::BigRational;
use num_traits::ToPrimitive;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::LazyLock;

static NOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A([A-Ga-g])([#b]?)(-?[0-9]+)\z").expect("note pattern"));

/// Middle C, C4: the note a pitched map entry plays a sample as it is on when
/// the sample has no root note.
pub const MIDDLE_C: i64 = 60;

/// A note name with octave, such as C2 or F#1, as a MIDI number.
pub fn midi(note: &str) -> Result<i64, String> {
    let caps = NOTE
        .captures(note)
        .ok_or_else(|| format!("Invalid note {}; use e.g. C2 or F#1", crate::pyfmt::str_repr(note)))?;
    let key = match caps[1].to_ascii_uppercase().as_str() {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        _ => 11,
    };
    let accidental = match &caps[2] {
        "#" => 1,
        "b" => -1,
        _ => 0,
    };
    let octave: i64 = caps[3]
        .parse()
        .map_err(|_| format!("Note outside MIDI range: {note}"))?;
    let n = (octave + 1) * 12 + key + accidental;
    if !(0..=127).contains(&n) {
        return Err(format!("Note outside MIDI range: {note}"));
    }
    Ok(n)
}

/// The name `midi` reads back as a MIDI number, with sharps: 30 is F#1.
pub fn note_name(midi: i64) -> Result<String, String> {
    if !(0..=127).contains(&midi) {
        return Err(format!("Note outside MIDI range: {midi}"));
    }
    const KEYS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    Ok(format!("{}{}", KEYS[(midi % 12) as usize], midi / 12 - 1))
}

/// How a parameter's values interpolate between points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Linear,
    Log,
}

/// A numeric field's limits; an open end excludes its bound.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub low: f64,
    pub high: f64,
    pub low_open: bool,
    pub high_open: bool,
}

impl Range {
    const fn closed(low: f64, high: f64) -> Range {
        Range {
            low,
            high,
            low_open: false,
            high_open: false,
        }
    }

    pub fn contains(&self, value: f64) -> bool {
        let above = if self.low_open {
            value > self.low
        } else {
            value >= self.low
        };
        let below = if self.high_open {
            value < self.high
        } else {
            value <= self.high
        };
        above && below
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let low = format_g(self.low, 6) + if self.low_open { " (exclusive)" } else { "" };
        let high = format_g(self.high, 6) + if self.high_open { " (exclusive)" } else { "" };
        write!(f, "{low} to {high}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TargetKind {
    Channel,
    Send(String),
    /// A field of an effect of the owner's chain, at `index`; `inner` is
    /// its place within a rack at `index`, for an effect inside one; `band`
    /// an equalizer's band.
    Effect { index: usize, inner: Option<usize>, band: Option<usize> },
    /// A field of a MIDI track's synth, `field` being its path in the patch,
    /// such as `filter.cutoff_hz` or `macros.tone`.
    Instrument,
    /// The song's tempo, a lane on the master whose points are steps.
    Tempo,
}

/// A resolved lane target. `key` is canonical: effects are addressed by index.
#[derive(Clone, Debug)]
pub struct Target {
    pub kind: TargetKind,
    pub field: String,
    pub domain: Domain,
    pub range: Range,
}

impl Target {
    /// Parameter name within the chain's effect, e.g. cutoff_hz or
    /// bands.0.gain_db, and for an effect inside a rack its place in the
    /// rack first: effects.1.cutoff_hz.
    pub fn name(&self) -> String {
        match &self.kind {
            TargetKind::Effect { inner, band, .. } => {
                let mut name = String::new();
                if let Some(j) = inner {
                    name.push_str(&format!("effects.{j}."));
                }
                if let Some(b) = band {
                    name.push_str(&format!("bands.{b}."));
                }
                name.push_str(&self.field);
                name
            }
            _ => self.field.clone(),
        }
    }

    /// The effect's place in the chain, for an effect's field.
    pub fn place(&self) -> Option<crate::schema::Place> {
        match &self.kind {
            TargetKind::Effect { index, inner, .. } => Some(crate::schema::Place::new(*index, *inner)),
            _ => None,
        }
    }

    pub fn key(&self) -> String {
        match &self.kind {
            TargetKind::Send(to) => format!("sends.{to}.{}", self.field),
            TargetKind::Effect { index, .. } => format!("effects.{index}.{}", self.name()),
            TargetKind::Instrument => format!("instrument.{}", self.field),
            TargetKind::Channel | TargetKind::Tempo => self.field.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// The Synth's matrix and automatable fields

/// What an entry of the Synth's matrix moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModTarget {
    /// Every oscillator's pitch, in semitones.
    Pitch,
    /// One oscillator's pitch, level, pan or pulse width; the index is its
    /// place among the oscillators.
    OscPitch(usize),
    OscLevel(usize),
    OscPan(usize),
    OscPulseWidth(usize),
    /// One oscillator's unison detune, in cents.
    OscUnisonDetune(usize),
    /// How far the voices are placed across the field, in points.
    Width,
    /// The filter's cutoff in octaves, its resonance in points and its drive
    /// in dB.
    Cutoff,
    Resonance,
    Drive,
    /// An envelope's times in octaves (doublings) and its sustain in points,
    /// taken when the note starts.
    EnvAttack(usize),
    EnvDecay(usize),
    EnvSustain(usize),
    EnvRelease(usize),
}

impl ModTarget {
    /// The unit of an entry's amount.
    pub fn unit(self) -> &'static str {
        match self {
            ModTarget::Pitch | ModTarget::OscPitch(_) => "semitones",
            ModTarget::OscLevel(_) | ModTarget::Drive => "dB",
            ModTarget::OscPan(_) => "pan",
            ModTarget::OscUnisonDetune(_) => "cents",
            ModTarget::OscPulseWidth(_) | ModTarget::Width | ModTarget::Resonance | ModTarget::EnvSustain(_) => "points",
            ModTarget::Cutoff | ModTarget::EnvAttack(_) | ModTarget::EnvDecay(_) | ModTarget::EnvRelease(_) => "octaves",
        }
    }
}

/// Where an entry of the Synth's matrix takes its value from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModSource {
    /// An envelope, 0 to 1; the index is its place among the envelopes.
    Envelope(usize),
    /// An LFO, -1 to 1.
    Lfo(usize),
    /// The note's velocity, 0 to 1.
    Velocity,
    /// The note, 0 at middle C and 1 an octave up.
    Note,
    /// One value a note, 0 to 1, from the seed.
    Random,
    /// A macro, 0 to 1.
    Macro(usize),
}

/// The matrix's targets with their units, as `describe synth` lists them:
/// `ID` stands for an oscillator's or an envelope's ID.
pub const MOD_TARGETS: &[(&str, &str)] = &[
    ("pitch", "semitones"),
    ("oscillators.ID.pitch", "semitones"),
    ("oscillators.ID.level_db", "dB"),
    ("oscillators.ID.pan", "pan"),
    ("oscillators.ID.pulse_width", "points"),
    ("oscillators.ID.unison_detune_cents", "cents"),
    ("width_percent", "points"),
    ("filter.cutoff_hz", "octaves"),
    ("filter.resonance_percent", "points"),
    ("filter.drive_db", "dB"),
    ("envelopes.ID.attack_ms", "octaves"),
    ("envelopes.ID.decay_ms", "octaves"),
    ("envelopes.ID.sustain_percent", "points"),
    ("envelopes.ID.release_ms", "octaves"),
];

/// The matrix's sources, as `describe synth` lists them.
pub const MOD_SOURCES: &[(&str, &str)] = &[
    ("ENVELOPE", "an envelope by its ID, 0 to 1"),
    ("LFO", "an LFO by its ID, -1 to 1"),
    ("velocity", "the note's velocity, 0 to 1"),
    ("note", "the note, 0 at middle C and 1 an octave up"),
    ("random", "one value a note, 0 to 1, from seed"),
    ("macros.NAME", "a macro, 0 to 1"),
];

/// The names the matrix keeps for itself, which no envelope or LFO may have.
const RESERVED_SOURCES: [&str; 3] = ["velocity", "note", "random"];

/// What a source names in a synth.
pub fn mod_source(synth: &crate::schema::Synth, source: &str) -> Result<ModSource, String> {
    if let Some(name) = source.strip_prefix("macros.") {
        return synth
            .macros
            .get_index_of(name)
            .map(ModSource::Macro)
            .ok_or_else(|| format!("source {source}: no macro {name}"));
    }
    match source {
        "velocity" => return Ok(ModSource::Velocity),
        "note" => return Ok(ModSource::Note),
        "random" => return Ok(ModSource::Random),
        _ => {}
    }
    if let Some(i) = synth.envelopes.get_index_of(source) {
        return Ok(ModSource::Envelope(i));
    }
    if let Some(i) = synth.lfos.get_index_of(source) {
        return Ok(ModSource::Lfo(i));
    }
    Err(format!("source {source}: no envelope, LFO or macro of that name; sources are an envelope or LFO by ID, velocity, note, random or macros.NAME"))
}

/// What a target names in a synth.
pub fn mod_target(synth: &crate::schema::Synth, target: &str) -> Result<ModTarget, String> {
    let parts: Vec<&str> = target.split('.').collect();
    let unknown = || {
        let names: Vec<&str> = MOD_TARGETS.iter().map(|(n, _)| *n).collect();
        format!("target {target}: not a target; targets are {}", names.join(", "))
    };
    match parts.as_slice() {
        ["pitch"] => Ok(ModTarget::Pitch),
        ["width_percent"] => Ok(ModTarget::Width),
        ["oscillators", id, field] => {
            let i = synth.oscillators.get_index_of(*id).ok_or_else(|| format!("target {target}: no oscillator {id}"))?;
            match *field {
                "pitch" => Ok(ModTarget::OscPitch(i)),
                "level_db" => Ok(ModTarget::OscLevel(i)),
                "pan" => Ok(ModTarget::OscPan(i)),
                "pulse_width" => Ok(ModTarget::OscPulseWidth(i)),
                "unison_detune_cents" => Ok(ModTarget::OscUnisonDetune(i)),
                _ => Err(unknown()),
            }
        }
        ["filter", field] => match *field {
            "cutoff_hz" => Ok(ModTarget::Cutoff),
            "resonance_percent" => Ok(ModTarget::Resonance),
            "drive_db" => Ok(ModTarget::Drive),
            _ => Err(unknown()),
        },
        ["envelopes", id, field] => {
            let i = synth.envelopes.get_index_of(*id).ok_or_else(|| format!("target {target}: no envelope {id}"))?;
            match *field {
                "attack_ms" => Ok(ModTarget::EnvAttack(i)),
                "decay_ms" => Ok(ModTarget::EnvDecay(i)),
                "sustain_percent" => Ok(ModTarget::EnvSustain(i)),
                "release_ms" => Ok(ModTarget::EnvRelease(i)),
                _ => Err(unknown()),
            }
        }
        _ => Err(unknown()),
    }
}

/// A synth's parts name each other: envelope and LFO IDs are sources and
/// may not be the matrix's own names or each other's, and every entry's
/// source and target exist.
pub fn synth_references(synth: &crate::schema::Synth) -> Result<(), String> {
    for id in synth.envelopes.keys().chain(synth.lfos.keys()) {
        if RESERVED_SOURCES.contains(&id.as_str()) {
            return Err(format!("{id} is a modulation source of its own; name the envelope or LFO something else"));
        }
    }
    if let Some(id) = synth.lfos.keys().find(|id| synth.envelopes.contains_key(*id)) {
        return Err(format!("An envelope and an LFO are both named {id}; the matrix names them by ID"));
    }
    for (i, m) in synth.modulation.iter().enumerate() {
        mod_source(synth, &m.source).map_err(|e| format!("modulation {i}: {e}"))?;
        mod_target(synth, &m.target).map_err(|e| format!("modulation {i}: {e}"))?;
    }
    Ok(())
}

/// An effect of a patch by `effects.REF.FIELD` (or `effects.REF.bands.N.FIELD`
/// for an equalizer), REF being its ID or its index: the effect's index,
/// the field's name within the effect (`bands.N.FIELD` for a band), its
/// domain and its range.
pub fn synth_effect_param(synth: &crate::schema::Synth, path: &str) -> Result<(usize, String, Domain, Range), String> {
    let parts: Vec<&str> = path.split('.').collect();
    let (r, rest) = match parts.as_slice() {
        ["effects", r, rest @ ..] if !rest.is_empty() => (*r, rest),
        _ => return Err(format!("{path}: expected effects.REF.FIELD")),
    };
    let effects = &synth.effects;
    let index = match is_ascii_digits(r).then(|| r.parse::<usize>().ok()).flatten().filter(|i| *i < effects.len()) {
        Some(i) => i,
        None => effects
            .iter()
            .position(|e| e.id() == Some(r))
            .ok_or_else(|| format!("{path}: the patch has no effect with id or index {r}"))?,
    };
    let spec = &effects[index];
    let mut allowed = effect_params(spec.kind());
    let (name, field) = if let (Effect::Eq(eq), false) = (spec, rest.len() == 1) {
        allowed = band_params();
        let [bands, b, field] = rest else {
            return Err(format!("{path}: address eq bands as effects.REF.bands.N.FIELD"));
        };
        if *bands != "bands" || !is_ascii_digits(b) {
            return Err(format!("{path}: address eq bands as effects.REF.bands.N.FIELD"));
        }
        let b: usize = b.parse().unwrap_or(usize::MAX);
        if b >= eq.bands.len() {
            return Err(format!("{path}: eq has {} bands", eq.bands.len()));
        }
        (format!("bands.{b}.{field}"), *field)
    } else {
        let [field] = rest else {
            return Err(format!("{path}: expected effects.REF.FIELD"));
        };
        (field.to_string(), *field)
    };
    let Some((_, domain)) = allowed.iter().find(|(n, _)| *n == field) else {
        return Err(format!("{path}: {} {field} cannot be automated; automatable: {}", spec.kind(), automatable_list(spec.kind())));
    };
    Ok((index, name, *domain, effect_range(spec.kind(), field)))
}

/// An automatable field of a synth by its path in the patch, such as
/// `filter.cutoff_hz`, `oscillators.a.level_db`, `macros.tone` or
/// `effects.verb.mix_percent`: its interpolation domain and range.
pub fn synth_param(synth: &crate::schema::Synth, path: &str) -> Result<(Domain, Range), String> {
    use crate::describe::{self, Kind};
    if path.starts_with("effects.") {
        return synth_effect_param(synth, path).map(|(_, _, domain, range)| (domain, range));
    }
    let parts: Vec<&str> = path.split('.').collect();
    let field = |table: &'static [describe::Field], name: &str, what: &str| -> Result<(Domain, Range), String> {
        let f = table
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| format!("{path}: {what} has no field {name}"))?;
        if f.kind != Kind::Number || f.structural {
            let names: Vec<&str> = table.iter().filter(|f| f.kind == Kind::Number && !f.structural).map(|f| f.name).collect();
            return Err(format!("{path}: {name} cannot be automated; automatable: {}", names.join(", ")));
        }
        Ok((if f.log { Domain::Log } else { Domain::Linear }, Range::closed(f.min, f.max)))
    };
    match parts.as_slice() {
        [name] if synth.macros.contains_key(*name) => Err(format!("{path}: a macro is automated as macros.{name}")),
        [name] => field(describe::SYNTH, name, "the synth"),
        ["oscillators", id, name] => {
            if !synth.oscillators.contains_key(*id) {
                return Err(format!("{path}: no oscillator {id}"));
            }
            field(describe::OSCILLATOR, name, "an oscillator")
        }
        ["filter", name] => field(describe::SYNTH_FILTER, name, "the filter"),
        ["envelopes", id, name] => {
            if !synth.envelopes.contains_key(*id) {
                return Err(format!("{path}: no envelope {id}"));
            }
            field(describe::ENVELOPE, name, "an envelope")
        }
        ["lfos", id, name] => {
            if !synth.lfos.contains_key(*id) {
                return Err(format!("{path}: no LFO {id}"));
            }
            field(describe::LFO, name, "an LFO")
        }
        ["macros", name] => {
            if !synth.macros.contains_key(*name) {
                return Err(format!("{path}: no macro {name}"));
            }
            Ok((Domain::Linear, Range::closed(0.0, 100.0)))
        }
        _ => Err(format!("{path}: unknown synth field; see daw describe synth")),
    }
}

/// Every automatable path of a synth, in the patch's order.
pub fn synth_params(synth: &crate::schema::Synth) -> Vec<String> {
    use crate::describe::{self, Kind};
    let names = |table: &'static [describe::Field]| table.iter().filter(|f| f.kind == Kind::Number && !f.structural).map(|f| f.name);
    let mut out: Vec<String> = names(describe::SYNTH).map(str::to_string).collect();
    for id in synth.oscillators.keys() {
        out.extend(names(describe::OSCILLATOR).map(|n| format!("oscillators.{id}.{n}")));
    }
    out.extend(names(describe::SYNTH_FILTER).map(|n| format!("filter.{n}")));
    for id in synth.envelopes.keys() {
        out.extend(names(describe::ENVELOPE).map(|n| format!("envelopes.{id}.{n}")));
    }
    for id in synth.lfos.keys() {
        out.extend(names(describe::LFO).map(|n| format!("lfos.{id}.{n}")));
    }
    out.extend(synth.macros.keys().map(|n| format!("macros.{n}")));
    for (i, e) in synth.effects.iter().enumerate() {
        let reference = e.id().filter(|id| !id.is_empty()).map_or_else(|| i.to_string(), str::to_string);
        match e {
            Effect::Eq(eq) => {
                out.extend(effect_params("eq").iter().map(|(n, _)| format!("effects.{reference}.{n}")));
                for j in 0..eq.bands.len() {
                    out.extend(band_params().iter().map(|(n, _)| format!("effects.{reference}.bands.{j}.{n}")));
                }
            }
            _ => out.extend(effect_params(e.kind()).iter().map(|(n, _)| format!("effects.{reference}.{n}"))),
        }
    }
    out
}

/// A synth field's value by its path, for what shows or automates it.
pub fn synth_value(synth: &crate::schema::Synth, path: &str) -> Option<f64> {
    let number = |v: Option<&crate::value::Value>| match v {
        Some(crate::value::Value::Float(x)) => Some(*x),
        Some(crate::value::Value::Int(n)) => n.to_f64(),
        _ => None,
    };
    if path.starts_with("effects.") {
        let (index, name, _, _) = synth_effect_param(synth, path).ok()?;
        let dump = synth.effects[index].dump(false);
        return match name.split('.').collect::<Vec<_>>().as_slice() {
            ["bands", b, field] => match dump.get("bands") {
                Some(crate::value::Value::List(bands)) => number(bands.get(b.parse::<usize>().ok()?)?.get(field)),
                _ => None,
            },
            [field] => number(dump.get(field)),
            _ => None,
        };
    }
    let parts: Vec<&str> = path.split('.').collect();
    match parts.as_slice() {
        [name] => number(synth.dump(false).get(name)),
        ["macros", name] => synth.macros.get(*name).copied(),
        [group, id, name] => number(synth.dump(false).get(group)?.get(id)?.get(name)),
        ["filter", name] => number(synth.filter.dump(false).get(name)),
        _ => None,
    }
}

/// A channel that owns effects and automation lanes.
#[derive(Clone, Copy)]
pub enum Owner<'a> {
    Track(&'a Track),
    Group(&'a Group),
    Return(&'a Return),
    Master(&'a crate::schema::Master),
}

impl<'a> Owner<'a> {
    pub fn name(&self) -> &'a str {
        match self {
            Owner::Track(t) => &t.id,
            Owner::Group(g) => &g.id,
            Owner::Return(r) => &r.id,
            Owner::Master(_) => "master",
        }
    }

    pub fn effects(&self) -> &'a [Effect] {
        match self {
            Owner::Track(t) => &t.effects,
            Owner::Group(g) => &g.effects,
            Owner::Return(r) => &r.effects,
            Owner::Master(m) => &m.effects,
        }
    }

    pub fn automation(&self) -> &'a [Lane] {
        match self {
            Owner::Track(t) => &t.automation,
            Owner::Group(g) => &g.automation,
            Owner::Return(r) => &r.automation,
            Owner::Master(m) => &m.automation,
        }
    }

    /// The owner's sends, for a track or a group; a return and the master
    /// send nothing.
    pub fn sends(&self) -> &'a [Send] {
        match self {
            Owner::Track(t) => &t.sends,
            Owner::Group(g) => &g.sends,
            Owner::Return(_) | Owner::Master(_) => &[],
        }
    }

    /// The list the owner is in, as paths name it: `tracks`, `groups`,
    /// `returns` or `master`.
    pub fn list(&self) -> &'static str {
        match self {
            Owner::Track(_) => "tracks",
            Owner::Group(_) => "groups",
            Owner::Return(_) => "returns",
            Owner::Master(_) => "master",
        }
    }
}

/// Automatable effect fields with their interpolation domain, in declared
/// order. An equalizer's are its own, after its bands; its bands' are
/// `band_params`.
pub fn effect_params(kind: &str) -> &'static [(&'static str, Domain)] {
    match kind {
        "filter" => &[("cutoff_hz", Domain::Log)],
        "eq" => &[("output_db", Domain::Linear)],
        "compressor" => &[("threshold_db", Domain::Linear), ("makeup_db", Domain::Linear), ("mix_percent", Domain::Linear)],
        "clipper" => &[("ceiling_db", Domain::Linear), ("drive_db", Domain::Linear), ("knee_db", Domain::Linear)],
        "de_esser" => &[("threshold_db", Domain::Linear), ("range_db", Domain::Linear)],
        "gate" => &[("threshold_db", Domain::Linear), ("range_db", Domain::Linear)],
        "delay" => &[("feedback_percent", Domain::Linear), ("mix_percent", Domain::Linear)],
        "reverb" => &[("mix_percent", Domain::Linear)],
        "chorus" => &[("rate_hz", Domain::Log), ("depth_ms", Domain::Linear), ("delay_ms", Domain::Linear), ("mix_percent", Domain::Linear)],
        "tremolo" => &[("rate_hz", Domain::Log), ("depth_percent", Domain::Linear)],
        "phaser" => &[("rate_hz", Domain::Log), ("low_hz", Domain::Log), ("high_hz", Domain::Log), ("feedback_percent", Domain::Linear), ("mix_percent", Domain::Linear)],
        "flanger" => &[("rate_hz", Domain::Log), ("delay_ms", Domain::Linear), ("depth_ms", Domain::Linear), ("feedback_percent", Domain::Linear), ("mix_percent", Domain::Linear)],
        "saturation" => &[("drive_db", Domain::Linear), ("output_db", Domain::Linear), ("mix_percent", Domain::Linear)],
        "overdrive" => &[("drive_db", Domain::Linear), ("tone_hz", Domain::Log), ("output_db", Domain::Linear), ("mix_percent", Domain::Linear)],
        "amp" => &[
            ("gain_db", Domain::Linear),
            ("bass_db", Domain::Linear),
            ("mid_db", Domain::Linear),
            ("treble_db", Domain::Linear),
            ("output_db", Domain::Linear),
            ("mix_percent", Domain::Linear),
        ],
        "exciter" => &[("drive_db", Domain::Linear), ("mix_percent", Domain::Linear)],
        "pitch_correction" => &[("speed_ms", Domain::Linear), ("vibrato_percent", Domain::Linear), ("drift_percent", Domain::Linear)],
        "utility" => &[("gain_db", Domain::Linear), ("pan", Domain::Linear), ("width_percent", Domain::Linear)],
        _ => &[],
    }
}

/// An effect kind's automatable fields as an error lists them, an
/// equalizer's bands' as `bands.N.FIELD`.
fn automatable_list(kind: &str) -> String {
    let mut names: Vec<String> = effect_params(kind).iter().map(|(n, _)| n.to_string()).collect();
    if kind == "eq" {
        names.extend(band_params().iter().map(|(n, _)| format!("bands.N.{n}")));
    }
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    }
}

/// An equalizer band's automatable fields, addressed as `bands.N.FIELD`.
pub fn band_params() -> &'static [(&'static str, Domain)] {
    &[("freq_hz", Domain::Log), ("gain_db", Domain::Linear), ("q", Domain::Log), ("threshold_db", Domain::Linear)]
}

/// The range of an automatable effect field; an equalizer band's are under
/// `eq` too.
pub fn effect_range(kind: &str, field: &str) -> Range {
    match (kind, field) {
        ("filter", "cutoff_hz") => Range::closed(10.0, 20000.0),
        ("eq", "freq_hz") => Range::closed(20.0, 20000.0),
        ("eq", "gain_db") => Range::closed(-24.0, 24.0),
        ("eq", "q") => Range::closed(0.1, 18.0),
        ("eq", "output_db") => Range::closed(-24.0, 24.0),
        ("eq", "threshold_db") => Range::closed(-60.0, 0.0),
        ("compressor", "threshold_db") => Range::closed(-60.0, 0.0),
        ("compressor", "makeup_db") => Range::closed(-24.0, 24.0),
        ("clipper", "ceiling_db") => Range::closed(-60.0, 24.0),
        ("clipper", "drive_db") => Range::closed(0.0, 36.0),
        ("clipper", "knee_db") => Range::closed(0.0, 24.0),
        ("de_esser", "threshold_db") => Range::closed(-60.0, 0.0),
        ("de_esser", "range_db") => Range::closed(0.0, 24.0),
        ("gate", "threshold_db") => Range::closed(-60.0, 0.0),
        ("gate", "range_db") => Range::closed(0.0, 80.0),
        ("delay", "feedback_percent") => Range::closed(0.0, 95.0),
        ("chorus", "rate_hz") => Range::closed(0.05, 10.0),
        ("chorus", "depth_ms") => Range::closed(0.0, 20.0),
        ("chorus", "delay_ms") => Range::closed(1.0, 40.0),
        ("tremolo" | "phaser" | "flanger", "rate_hz") => Range::closed(0.01, 40.0),
        ("tremolo", "depth_percent") => Range::closed(0.0, 100.0),
        ("phaser", "low_hz" | "high_hz") => Range::closed(20.0, 20000.0),
        ("phaser" | "flanger", "feedback_percent") => Range::closed(-95.0, 95.0),
        ("flanger", "delay_ms") => Range::closed(0.1, 10.0),
        ("flanger", "depth_ms") => Range::closed(0.0, 10.0),
        ("saturation", "drive_db") => Range::closed(0.0, 36.0),
        ("saturation", "output_db") => Range::closed(-24.0, 24.0),
        ("overdrive", "drive_db") => Range::closed(0.0, 60.0),
        ("overdrive", "tone_hz") => Range::closed(200.0, 20000.0),
        ("overdrive", "output_db") => Range::closed(-24.0, 24.0),
        ("amp", "gain_db") => Range::closed(0.0, 60.0),
        ("amp", "bass_db" | "mid_db" | "treble_db") => Range::closed(-12.0, 12.0),
        ("amp", "output_db") => Range::closed(-24.0, 24.0),
        ("exciter", "drive_db") => Range::closed(0.0, 24.0),
        ("pitch_correction", "speed_ms") => Range::closed(0.0, 1000.0),
        ("pitch_correction", "vibrato_percent" | "drift_percent") => Range::closed(0.0, 100.0),
        ("utility", "gain_db") => Range::closed(-96.0, 24.0),
        ("utility", "pan") => Range::closed(-1.0, 1.0),
        ("utility", "width_percent") => Range::closed(0.0, 400.0),
        (_, "mix_percent") => Range::closed(0.0, 100.0),
        _ => unreachable!("not automatable: {kind}.{field}"),
    }
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// The place of an effect in a chain by its reference, its ID or its index.
pub fn chain_ref(effects: &[Effect], r: &str) -> Option<usize> {
    let by_index = is_ascii_digits(r).then(|| r.parse::<usize>().ok()).flatten().filter(|i| *i < effects.len());
    by_index.or_else(|| effects.iter().position(|e| e.id() == Some(r)))
}

/// How an effect is addressed within its chain: its ID, else its place.
pub fn effect_ref(e: &Effect, index: usize) -> String {
    e.id().filter(|id| !id.is_empty()).map_or_else(|| index.to_string(), str::to_string)
}

/// A lane's target: resolves gain_db, pan, sends.RETURN.gain_db,
/// effects.REF.FIELD or effects.REF.bands.N.FIELD for an owner.
pub fn target(owner: Owner, param: &str) -> Result<Target, String> {
    let parts: Vec<&str> = param.split('.').collect();
    let channel = |field: &str, range: Range| Target {
        kind: TargetKind::Channel,
        field: field.to_string(),
        domain: Domain::Linear,
        range,
    };
    match owner {
        Owner::Master(_) => {
            if parts == ["gain_db"] {
                return Ok(channel("gain_db", Range::closed(-96.0, 24.0)));
            }
            if parts == [crate::tempo::TEMPO_PARAM] {
                return Ok(Target {
                    kind: TargetKind::Tempo,
                    field: crate::tempo::TEMPO_PARAM.into(),
                    domain: Domain::Linear,
                    range: Range::closed(20.0, 400.0),
                });
            }
        }
        _ => {
            if parts.len() == 1 && parts[0] == "gain_db" {
                return Ok(channel("gain_db", Range::closed(-96.0, 24.0)));
            }
            if parts.len() == 1 && parts[0] == "pan" {
                return Ok(channel("pan", Range::closed(-1.0, 1.0)));
            }
        }
    }
    if let Owner::Track(track) = owner {
        if parts[0] == "instrument" {
            // An instrument of the person's own: its fields are its
            // manifest's, which a host checks; the song knows the shape,
            // instrument.fields.F.
            if track.midi.as_ref().and_then(|m| m.device()).is_some() {
                if parts.len() != 3 || parts[1] != "fields" {
                    return Err(format!("{param}: address an instrument's field of your own as instrument.fields.FIELD"));
                }
                return Ok(Target {
                    kind: TargetKind::Instrument,
                    field: format!("fields.{}", parts[2]),
                    domain: Domain::Linear,
                    range: Range::closed(f64::NEG_INFINITY, f64::INFINITY),
                });
            }
            let synth = track
                .midi
                .as_ref()
                .and_then(|m| m.synth())
                .ok_or_else(|| format!("{param}: {} has no synth to automate", track.id))?;
            let path = param.strip_prefix("instrument.").filter(|p| !p.is_empty()).ok_or_else(|| format!("{param}: expected instrument.FIELD"))?;
            // A patch's effect is addressed by its index in the key, as an
            // owner's effects are.
            if path.starts_with("effects.") {
                let (index, name, domain, range) = synth_effect_param(synth, path)?;
                return Ok(Target {
                    kind: TargetKind::Instrument,
                    field: format!("effects.{index}.{name}"),
                    domain,
                    range,
                });
            }
            let (domain, range) = synth_param(synth, path)?;
            return Ok(Target {
                kind: TargetKind::Instrument,
                field: path.to_string(),
                domain,
                range,
            });
        }
    }
    if matches!(owner, Owner::Track(_) | Owner::Group(_)) && parts[0] == "sends" && parts.len() == 3 {
        if parts[2] != "gain_db" {
            return Err(format!("{param}: only a send's gain_db can be automated"));
        }
        if !owner.sends().iter().any(|s| s.to == parts[1]) {
            return Err(format!("{param}: no send to {}", parts[1]));
        }
        return Ok(Target {
            kind: TargetKind::Send(parts[1].to_string()),
            field: "gain_db".into(),
            domain: Domain::Linear,
            range: Range::closed(-96.0, 12.0),
        });
    }
    if parts[0] == "effects" && parts.len() >= 3 {
        let effects = owner.effects();
        let index = chain_ref(effects, parts[1]).ok_or_else(|| format!("{param}: no effect with id or index {}", parts[1]))?;
        let mut spec = &effects[index];
        let mut inner = None;
        let mut rest = &parts[2..];
        if let Effect::Rack(r) = spec {
            // An effect inside a rack: effects.RACK.effects.REF.FIELD.
            if rest.len() < 3 || rest[0] != "effects" {
                return Err(format!("{param}: a rack has no field of its own to automate; address an effect inside it as effects.{}.effects.REF.FIELD", parts[1]));
            }
            let j = chain_ref(&r.effects, rest[1]).ok_or_else(|| format!("{param}: the rack has no effect with id or index {}", rest[1]))?;
            inner = Some(j);
            spec = &r.effects[j];
            rest = &rest[2..];
        }
        // A device of the person's own: its fields are its manifest's,
        // which a host checks; the song knows the shape, effects.REF.fields.F.
        if let Effect::Device(_) = spec {
            if rest.len() != 2 || rest[0] != "fields" {
                return Err(format!("{param}: address a device's field as effects.REF.fields.FIELD"));
            }
            return Ok(Target {
                kind: TargetKind::Effect { index, inner, band: None },
                field: format!("fields.{}", rest[1]),
                domain: Domain::Linear,
                range: Range::closed(f64::NEG_INFINITY, f64::INFINITY),
            });
        }
        let mut allowed = effect_params(spec.kind());
        let mut band = None;
        if let (Effect::Eq(eq), false) = (spec, rest.len() == 1) {
            allowed = band_params();
            if rest.len() != 3 || rest[0] != "bands" || !is_ascii_digits(rest[1]) {
                return Err(format!(
                    "{param}: address eq bands as effects.REF.bands.N.FIELD"
                ));
            }
            let b: usize = rest[1].parse().unwrap_or(usize::MAX);
            if b >= eq.bands.len() {
                return Err(format!("{param}: eq has {} bands", eq.bands.len()));
            }
            band = Some(b);
        } else if rest.len() != 1 {
            return Err(format!("{param}: expected effects.REF.FIELD"));
        }
        let field = rest[rest.len() - 1];
        let Some((_, domain)) = allowed.iter().find(|(name, _)| *name == field) else {
            return Err(format!("{param}: {} {field} cannot be automated; automatable: {}", spec.kind(), automatable_list(spec.kind())));
        };
        return Ok(Target {
            kind: TargetKind::Effect { index, inner, band },
            field: field.to_string(),
            domain: *domain,
            range: effect_range(spec.kind(), field),
        });
    }
    Err(format!(
        "{param}: unknown automation target; use gain_db{}{} or effects.REF.FIELD",
        if matches!(owner, Owner::Master(_)) { ", tempo" } else { ", pan" },
        match owner {
            Owner::Track(t) if t.midi.as_ref().is_some_and(|m| m.synth().is_some()) => ", sends.RETURN.gain_db, instrument.FIELD",
            Owner::Track(_) | Owner::Group(_) => ", sends.RETURN.gain_db",
            _ => "",
        }
    ))
}

/// Every owner in document order: tracks, groups, returns, then the master.
pub fn owners(p: &Project) -> Vec<Owner<'_>> {
    p.tracks
        .iter()
        .map(Owner::Track)
        .chain(p.groups.iter().map(Owner::Group))
        .chain(p.returns.iter().map(Owner::Return))
        .chain(std::iter::once(Owner::Master(&p.master)))
        .collect()
}

/// `Project.references`: cross-references and graphs.
pub fn references(p: &Project) -> Result<(), String> {
    let track_ids: Vec<&str> = p.tracks.iter().map(|t| t.id.as_str()).collect();
    let group_ids: Vec<&str> = p.groups.iter().map(|g| g.id.as_str()).collect();
    let return_ids: Vec<&str> = p.returns.iter().map(|r| r.id.as_str()).collect();
    if track_ids.iter().collect::<HashSet<_>>().len() != track_ids.len() {
        return Err("Track IDs must be unique".into());
    }
    let with_groups: HashSet<&str> = track_ids.iter().chain(&group_ids).copied().collect();
    if with_groups.len() != track_ids.len() + group_ids.len() {
        return Err("Group IDs must be unique and distinct from track IDs".into());
    }
    let all: HashSet<&str> = with_groups.iter().chain(&return_ids).copied().collect();
    if all.len() != with_groups.len() + return_ids.len() {
        return Err("Return IDs must be unique and distinct from track and group IDs".into());
    }
    // A group's group exists, is another group, and is not under it: the
    // groups are a tree whose root is the master.
    for g in &p.groups {
        if let Some(parent) = g.group.as_deref() {
            if parent == g.id {
                return Err(format!("{}: a group cannot be in itself", g.id));
            }
            if !group_ids.contains(&parent) {
                return Err(format!("{}: unknown group {parent}", g.id));
            }
            if p.ancestors(parent).iter().any(|a| a.id == g.id) {
                return Err(format!("{}: cannot be in group {parent}, which is in {}", g.id, g.id));
            }
        }
    }
    // A return's group exists, and no sound comes back to where it was:
    // a return cannot be in a group that sends to it, nor under one that does,
    // directly or through other returns.
    for r in &p.returns {
        if let Some(g) = r.group.as_deref() {
            if !group_ids.contains(&g) {
                return Err(format!("{}: unknown group {g}", r.id));
            }
        }
    }
    if let Some((r, steps)) = p.return_cycle() {
        return Err(format!("{r}: its sound would come back to it: {}", steps.join(", ")));
    }
    // A track's group exists, and the tracks under a group, its own and
    // those of the groups in it, are next to each other, so that the
    // group's row can sit above them in the window.
    let mut seen: Vec<&str> = Vec::new();
    let mut previous: Vec<&str> = Vec::new();
    for t in &p.tracks {
        if let Some(g) = t.group.as_deref() {
            if !group_ids.contains(&g) {
                return Err(format!("{}: unknown group {g}", t.id));
            }
        }
        let path: Vec<&str> = p.track_ancestors(t).iter().map(|g| g.id.as_str()).collect();
        for g in &path {
            if !previous.contains(g) {
                if seen.contains(g) {
                    return Err(format!(
                        "{}: the tracks of group {g} must be next to each other; move it beside them with daw track move, into a group with --group",
                        t.id
                    ));
                }
                seen.push(g);
            }
        }
        previous = path;
    }
    // A track's input names a track or a group of the song, and not itself.
    for t in &p.tracks {
        match &t.input {
            Some(crate::schema::Input::Track(source)) => {
                if source == &t.id {
                    return Err(format!("{}: a track cannot record itself", t.id));
                }
                if !track_ids.contains(&source.as_str()) {
                    return Err(format!("{}: input names unknown track {source}", t.id));
                }
            }
            Some(crate::schema::Input::Group(source)) => {
                if !group_ids.contains(&source.as_str()) {
                    return Err(format!("{}: input names unknown group {source}", t.id));
                }
            }
            _ => {}
        }
    }
    let channels = p
        .tracks
        .iter()
        .map(|t| (t.id.as_str(), t.sidechains()))
        .chain(p.groups.iter().map(|g| (g.id.as_str(), g.sidechains())))
        .chain(p.returns.iter().map(|r| (r.id.as_str(), r.sidechains())));
    for (id, sources) in channels {
        for source in sources {
            if return_ids.contains(&source) {
                return Err(format!("{id}: sidechain must name a track, not return {source}"));
            }
            if group_ids.contains(&source) {
                return Err(format!("{id}: sidechain must name a track, not group {source}"));
            }
            if !track_ids.contains(&source) {
                return Err(format!("{id}: unknown sidechain track {source}"));
            }
            if source == id {
                return Err(format!("{id}: a track cannot sidechain itself"));
            }
        }
    }
    let senders = p.tracks.iter().map(|t| (t.id.as_str(), &t.sends[..])).chain(p.groups.iter().map(|g| (g.id.as_str(), &g.sends[..])));
    for (id, sends) in senders {
        for s in sends {
            if !return_ids.contains(&s.to.as_str()) {
                return Err(format!("{id}: send to unknown return {}", s.to));
            }
        }
        let targets: HashSet<&str> = sends.iter().map(|s| s.to.as_str()).collect();
        if targets.len() != sends.len() {
            return Err(format!("{id}: at most one send per return"));
        }
    }
    let graph: HashMap<&str, Vec<&str>> = p.tracks.iter().map(|t| (t.id.as_str(), t.sidechains())).collect();
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    fn visit<'a>(
        node: &'a str,
        graph: &HashMap<&'a str, Vec<&'a str>>,
        visiting: &mut HashSet<&'a str>,
        visited: &mut HashSet<&'a str>,
    ) -> Result<(), String> {
        if visiting.contains(node) {
            return Err(format!("Sidechain cycle through track {node}"));
        }
        if !visited.contains(node) {
            visiting.insert(node);
            for source in &graph[node] {
                visit(source, graph, visiting, visited)?;
            }
            visiting.remove(node);
            visited.insert(node);
        }
        Ok(())
    }
    for t in &p.tracks {
        visit(&t.id, &graph, &mut visiting, &mut visited)?;
    }
    if let Some(e) = p.master.effects.iter().find(|e| e.sidechain().is_some()) {
        return Err(format!("Master {} cannot use a sidechain", e.kind()));
    }
    // A delay's time is checked at the song's slowest and fastest tempos.
    let map = p.tempo_map();
    let (slow, fast) = map.bounds();
    let tempos: Vec<BigRational> = if map.constant_tempo().is_some() { vec![float_fraction(slow)] } else { vec![float_fraction(slow), float_fraction(fast)] };
    let at = if map.constant_tempo().is_some() { "the session tempo" } else { "each of the song's tempos" };
    let ms = parse_fraction("1/1000").ok().expect("fraction");
    let ten = BigRational::from_integer(10.into());
    let synth_effects = p.tracks.iter().filter_map(|t| t.midi.as_ref().and_then(|m| m.synth()).map(|s| (t.id.as_str(), &s.effects[..])));
    for (name, effects) in owners(p).iter().map(|o| (o.name(), o.effects())).chain(synth_effects) {
        for (_, e, _) in Effect::flat(effects) {
            if let Effect::Gate(g) = e {
                if let (Some(high), Some(low)) = (g.detector_highpass_hz, g.detector_lowpass_hz) {
                    if high >= low {
                        return Err(format!(
                            "{name}: a gate's detector_highpass_hz ({}) must be under its detector_lowpass_hz ({}), or its detector hears next to nothing",
                            format_g(high, 6),
                            format_g(low, 6)
                        ));
                    }
                }
            }
            if let Effect::Delay(d) = e {
                for tempo in &tempos {
                    let seconds = d.time_exact() * BigRational::from_integer(60.into()) / tempo;
                    if !(ms <= seconds && seconds <= ten) {
                        return Err(format!(
                            "{name}: delay time must be 1 ms to 10 s at {at}, not {} s",
                            format_g(seconds.to_f64().unwrap_or(f64::NAN), 4)
                        ));
                    }
                }
            }
        }
    }
    for owner in owners(p) {
        let name = owner.name();
        let ids: Vec<&str> = owner.effects().iter().filter_map(Effect::id).filter(|i| !i.is_empty()).collect();
        if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
            return Err(format!("{name}: effect IDs must be unique"));
        }
        // A rack holds no rack, so a chain is at most two deep.
        if let Some(rack) = owner.effects().iter().filter_map(Effect::rack).find(|r| r.effects.len() > crate::schema::MAX_CHAIN) {
            return Err(format!("{name}: a rack holds at most {} effects, not {}", crate::schema::MAX_CHAIN, rack.effects.len()));
        }
        let mut keys = HashSet::new();
        for lane in owner.automation() {
            let t = target(owner, &lane.param).map_err(|e| format!("{name}: {e}"))?;
            if !keys.insert(t.key()) {
                return Err(format!("{name}: more than one lane for {}", lane.param));
            }
            if t.kind == TargetKind::Tempo {
                if let Some(p) = lane.points.iter().find(|p| p.curve != crate::schema::Curve::Hold || p.shape != 0.0) {
                    return Err(format!(
                        "{name}: tempo point at beat {} is a step: give it curve: hold and no shape (a tempo that ramps is not supported yet)",
                        p.at.text()
                    ));
                }
            }
            for point in &lane.points {
                if !t.range.contains(point.value) {
                    return Err(format!(
                        "{name}: {} value {} outside {}",
                        lane.param,
                        float_repr(point.value),
                        t.range
                    ));
                }
            }
        }
    }
    let section_ids: HashSet<&str> = p.sections.iter().map(|s| s.id.as_str()).collect();
    if section_ids.len() != p.sections.len() {
        return Err("Section IDs must be unique".into());
    }
    for t in &p.tracks {
        for clip in &t.audio {
            if !p.samples.contains_key(&clip.sample) {
                return Err(format!("{}: unknown sample {}", t.id, clip.sample));
            }
        }
        if let Some(midi) = &t.midi {
            if let Some(sampler) = midi.sampler() {
                sampler_references(p, &t.id, sampler)?;
            }
            if let Some(synth) = midi.synth() {
                for (id, o) in &synth.oscillators {
                    if let Some(sample) = o.sample_table() {
                        if !p.samples.contains_key(sample) {
                            return Err(format!(
                                "{}: oscillator {id} names wavetable {sample}, which is neither a built-in table ({}) nor a sample of the project",
                                t.id,
                                crate::schema::WAVETABLES.join(", ")
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// A sampler's pads name samples, its map names its pads, and a note plays one
/// pad at most.
fn sampler_references(p: &Project, track: &str, sampler: &crate::schema::Sampler) -> Result<(), String> {
    for pad in sampler.pads.values() {
        if !p.samples.contains_key(&pad.sample) {
            return Err(format!("{track}: unknown sample {}", pad.sample));
        }
    }
    for (i, m) in sampler.map.iter().enumerate() {
        if !sampler.pads.contains_key(&m.pad) {
            return Err(format!("{track}: the map names unknown pad {}", m.pad));
        }
        if let Some(other) = sampler.map[..i].iter().find(|o| o.low <= m.high && m.low <= o.high) {
            let note = m.low.max(other.low);
            return Err(format!(
                "{track}: note {note} ({}) is mapped to both {} and {}",
                note_name(note).unwrap_or_default(),
                other.pad,
                m.pad
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_matches_python() {
        assert_eq!(midi("C2"), Ok(36));
        assert_eq!(midi("F#1"), Ok(30));
        assert_eq!(midi("Bb-1"), Ok(10));
        assert_eq!(midi("c-1"), Ok(0));
        assert_eq!(midi("H2"), Err("Invalid note 'H2'; use e.g. C2 or F#1".into()));
        assert_eq!(midi("G9"), Ok(127));
        assert_eq!(midi("G#9"), Err("Note outside MIDI range: G#9".into()));
    }

    #[test]
    fn a_note_name_reads_back_as_its_number() {
        for n in 0..=127 {
            assert_eq!(midi(&note_name(n).unwrap()), Ok(n));
        }
        assert_eq!((note_name(30).unwrap(), note_name(0).unwrap(), note_name(60).unwrap()), ("F#1".into(), "C-1".into(), "C4".into()));
        assert!(note_name(128).is_err() && note_name(-1).is_err());
    }

    #[test]
    fn range_prints_with_g_format() {
        assert_eq!(Range::closed(-96.0, 24.0).to_string(), "-96 to 24");
        assert_eq!(Range::closed(0.1, 18.0).to_string(), "0.1 to 18");
    }
}
