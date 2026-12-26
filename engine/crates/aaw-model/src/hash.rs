//! Project fingerprints: `project_sha256` of the saved form, and the full-dump
//! forms earlier engines wrote, so their render reports still verify.

use crate::pyfmt::json_dumps;
use crate::schema::Project;
use crate::value::{py_eq, Dict, Key, Value};
use sha2::{Digest, Sha256};

fn sha(v: &Value) -> String {
    let digest = Sha256::digest(json_dumps(v).as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of `json.dumps(saved form, sort_keys=True)`.
pub fn project_hash(project: &Project) -> String {
    sha(&project.dump(true))
}

/// A field a schema change added, at its default; dropped from the full
/// dump to give the form an earlier engine wrote. One whose key another
/// model shares names a sibling key, `beside`, and is dropped only from a
/// mapping that holds it.
struct Added {
    key: &'static str,
    default: Value,
    /// Dropped only from a mapping that has this key too.
    beside: Option<&'static str>,
    /// Dropped only from a mapping without this key.
    unless: Option<&'static str>,
}

fn added(key: &'static str, default: Value) -> Added {
    Added { key, default, beside: None, unless: None }
}

/// Newest first: the fields each schema change added, at
/// their defaults. A field added to any model needs a new first entry here.
fn legacy_fields() -> Vec<Vec<Added>> {
    vec![
        // A utility's delay; a chorus, a flanger and a device's fields have
        // the key too, so only a mapping with mono_below_hz, a utility's,
        // loses it.
        vec![Added { key: "delay_ms", default: Value::Float(0.0), beside: Some("mono_below_hz"), unless: None }],
        // A reverb's space.
        vec![added("space", Value::str("diffuse"))],
        // A compressor's character.
        vec![added("character", Value::str("clean"))],
        // An equalizer band's dynamics, and the equalizer's times and key
        // for them. A compressor and others have the keys too, so only a
        // band's, beside its shape, and an equalizer's, beside its bands,
        // are dropped.
        vec![
            Added { key: "dynamic_db", default: Value::None, beside: Some("shape"), unless: None },
            Added { key: "threshold_db", default: Value::Float(-30.0), beside: Some("shape"), unless: None },
            Added { key: "attack_ms", default: Value::Float(5.0), beside: Some("bands"), unless: None },
            Added { key: "release_ms", default: Value::Float(100.0), beside: Some("bands"), unless: None },
            Added { key: "sidechain", default: Value::None, beside: Some("bands"), unless: None },
        ],
        // A return's group. A track and a group have the key too, and a
        // solo, so only a row without a solo, a return's, is dropped.
        vec![Added { key: "group", default: Value::None, beside: Some("automation"), unless: Some("solo") }],
        // A compressor's detector highpass and mix; a delay, a reverb and
        // others have mix_percent too, so only a compressor's is dropped.
        vec![
            added("detector_highpass_hz", Value::None),
            Added { key: "mix_percent", default: Value::Float(100.0), beside: Some("threshold_db"), unless: None },
        ],
        // An audio clip's warp markers.
        vec![added("warp", Value::None)],
        // An equalizer's output gain; a saturation and an overdrive have the
        // key too, so only a mapping with bands loses it.
        vec![Added { key: "output_db", default: Value::Float(0.0), beside: Some("bands"), unless: None }],
        // A track's, a group's, a return's and a clip's color.
        vec![added("color", Value::None)],
        // A track's, a group's and a return's name; a note, a rack and a
        // device have the key too, so only a row's, beside its lanes, is
        // dropped.
        vec![Added { key: "name", default: Value::None, beside: Some("automation"), unless: None }],
        // A pad's own mute and solo, and a sampler drawn as a Drum Rack.
        vec![
            Added { key: "mute", default: Value::Bool(false), beside: Some("sample"), unless: None },
            Added { key: "solo", default: Value::Bool(false), beside: Some("sample"), unless: None },
            Added { key: "drum_rack", default: Value::Bool(false), beside: Some("map"), unless: None },
        ],
        // An audio clip's transpose; a pad and an event have the key too.
        vec![Added { key: "transpose", default: Value::Float(0.0), beside: Some("source_start_seconds"), unless: None }],
        // A clip deactivated.
        vec![added("active", Value::Bool(true))],
        // A MIDI track's MIDI effects.
        vec![added("midi_effects", Value::List(vec![]))],
        // A track frozen to audio.
        vec![added("frozen", Value::None)],
        // Where an audio track records from.
        vec![added("input", Value::None)],
        // A group's own group. A track has the key too, and clips, so only
        // a group's is dropped: a song without nesting keeps its hash.
        vec![Added { key: "group", default: Value::None, beside: None, unless: Some("clips") }],
        // A limiter's switch to hold the level between the samples.
        vec![added("true_peak", Value::Bool(false))],
        // Markers: the person's notes at beats.
        vec![added("markers", Value::List(vec![]))],
        // Groups: the list, and a track's group.
        vec![added("groups", Value::List(vec![])), added("group", Value::None)],
        // An equalizer band's slope; the filter has the key too, so only a
        // mapping with a band's shape loses it.
        vec![Added { key: "slope_db_per_octave", default: Value::int(12), beside: Some("shape"), unless: None }],
        // An equalizer band's shape is a word, so only a point's is dropped.
        vec![added("shape", Value::Float(0.0))],
        vec![added("audio", Value::List(vec![]))],
        vec![added("stretch", Value::str("repitch")), added("stretcher", Value::str("signalsmith"))],
        vec![added("source_sha256", Value::None)],
        vec![added("automation", Value::List(vec![])), added("id", Value::None)],
        vec![added("sends", Value::List(vec![])), added("returns", Value::List(vec![]))],
        vec![added("effects", Value::List(vec![])), added("master", Value::Dict(Dict::new()))],
    ]
}

/// Drops, anywhere in the dump, keys equal to those defaults.
fn without(data: &Value, fields: &[Added]) -> Value {
    match data {
        Value::List(items) => Value::List(items.iter().map(|x| without(x, fields)).collect()),
        Value::Dict(d) => Value::Dict(
            d.iter()
                .map(|(k, v)| (k.clone(), without(v, fields)))
                .filter(|(k, v)| {
                    !fields.iter().any(|f| {
                        k.as_str() == Some(f.key)
                            && py_eq(v, &f.default)
                            && f.beside.is_none_or(|sibling| d.get(&crate::value::Key::str(sibling)).is_some())
                            && f.unless.is_none_or(|sibling| d.get(&crate::value::Key::str(sibling)).is_none())
                    })
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The keys patterns' removal took out (D191), put back at what they held
/// in every song that still validates: an audio track's `pads: {}`, which
/// the saved form wrote too, and in the full dump its `clips: []` and the
/// song's `patterns: {}`.
fn with_removed(dump: &Value, full: bool) -> Value {
    let mut out = dump.clone();
    let Value::Dict(d) = &mut out else { return out };
    if full {
        d.insert(Key::str("patterns"), Value::Dict(Dict::new()));
    }
    if let Some(Value::List(tracks)) = d.get_mut(&Key::str("tracks")) {
        for t in tracks {
            let Value::Dict(t) = t else { continue };
            if t.get(&Key::str("type")).is_some() {
                continue;
            }
            t.insert(Key::str("pads"), Value::Dict(Dict::new()));
            if full {
                t.insert(Key::str("clips"), Value::List(Vec::new()));
            }
        }
    }
    out
}

/// The fingerprint forms, newest first: the saved form, the saved form as
/// it was before patterns were removed, then the full dump as it was then
/// with each schema's added fields removed in turn.
pub fn fingerprints(project: &Project) -> Vec<String> {
    let saved = project.dump(true);
    let mut forms = vec![sha(&saved), sha(&with_removed(&saved, false))];
    let full = with_removed(&project.dump(false), true);
    let mut fields: Vec<Added> = Vec::new();
    forms.push(sha(&without(&full, &fields)));
    for added in legacy_fields() {
        fields.extend(added);
        forms.push(sha(&without(&full, &fields)));
    }
    forms
}

/// Whether `sha` fingerprints the project, also in the forms earlier engines wrote.
pub fn hash_matches(project: &Project, sha: &str) -> bool {
    fingerprints(project).iter().any(|f| f == sha)
}
