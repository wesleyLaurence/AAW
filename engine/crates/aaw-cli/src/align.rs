//! `daw align`: two tracks of one source lined up. Both are rendered as the
//! song plays them, their lag and polarity measured (`aaw_dsp::align`), and
//! the earlier one held back by a utility named `align` at the head of its
//! chain, the later one's flipped there when it is the other's polarity.

use crate::{route, text, Cli, Song};
use aaw_dsp::align::{measure, CLEAR};
use aaw_dsp::utility::delay_frames;
use aaw_host::command::{Command, Fields};
use aaw_model::{Effect, Invert, Project};
use serde_json::{json, Value as Json};
use std::path::Path;

type Result<T> = std::result::Result<T, String>;

/// The id of the utility `daw align` writes and reads.
pub const ID: &str = "align";

/// The longest delay a utility holds, in ms.
const MOST_MS: f64 = 100.0;

/// A track's `align` utility as it is heard: its delay and polarity, none
/// when it is bypassed, as a render skips it.
struct Held {
    exists: bool,
    bypassed: bool,
    delay_ms: f64,
    invert: Invert,
}

fn held(p: &Project, track: &str) -> Result<Held> {
    let t = p.tracks.iter().find(|t| t.id == track).expect("a track found by its id");
    match t.effects.iter().find(|e| e.id() == Some(ID)) {
        None => Ok(Held { exists: false, bypassed: false, delay_ms: 0.0, invert: Invert::None }),
        Some(Effect::Utility(u)) if u.bypass => Ok(Held { exists: true, bypassed: true, delay_ms: 0.0, invert: Invert::None }),
        Some(Effect::Utility(u)) if matches!(u.invert, Invert::None | Invert::Both) => {
            Ok(Held { exists: true, bypassed: false, delay_ms: u.delay_ms, invert: u.invert })
        }
        Some(Effect::Utility(u)) => Err(format!(
            "tracks.{track}.effects.{ID} inverts {} alone; align flips both channels: set its invert to none or both first",
            u.invert.as_str()
        )),
        Some(e) => Err(format!("tracks.{track}.effects.{ID} is a {}, not the utility align writes: give it another id", e.kind())),
    }
}

fn track_id(p: &Project, given: &str) -> Result<String> {
    match p.find_row(given)? {
        Some(id) if p.tracks.iter().any(|t| t.id == id) => Ok(id.to_string()),
        Some(id) => Err(format!("{id} is a group or a return: align lines up two tracks")),
        None => Err(format!("Unknown track: {given}")),
    }
}

fn mono(x: &[[f64; 2]]) -> Vec<f64> {
    x.iter().map(|f| 0.5 * (f[0] + f[1])).collect()
}

fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (x * k).round() / k
}

pub fn run(cli: &Cli, project: &Song, a: &str, b: &str, section: Option<&str>, max_ms: f64, dry_run: bool) -> Result<Json> {
    if !(max_ms > 0.0 && max_ms <= MOST_MS) {
        return Err(format!("--max-ms must be over 0 and at most {MOST_MS}"));
    }
    let path = crate::files(project);
    let p = aaw_model::load(&path, false).map_err(text)?;
    let (a, b) = (track_id(&p, a)?, track_id(&p, b)?);
    if a == b {
        return Err(format!("{a} is both tracks: align lines up two"));
    }
    let (held_a, held_b) = (held(&p, &a)?, held(&p, &b)?);
    let directory = path.parent().unwrap_or(Path::new("."));
    let settled = aaw_host::devices::settle(&p, directory, true)?;
    let (rate, stems) = aaw_engine::offline::stems(&path, &[&a, &b], section, settled.caches)?;
    let rate = rate as f64;
    let found = measure(&mono(&stems[0]), &mono(&stems[1]), (max_ms / 1000.0 * rate).round().max(1.0) as usize).ok_or_else(|| {
        let silent = if stems[0].iter().all(|f| f[0] == 0.0 && f[1] == 0.0) { &a } else { &b };
        format!("{silent} is silent in the render{}: nothing to line up", section.map_or(String::new(), |s| format!(" of section {s}")))
    })?;
    let inverted = found.correlation < 0.0;
    let lag_ms = found.lag / rate * 1000.0;
    // How far the later one trails the earlier with what the two hold back
    // now taken out; the earlier one is held back that long and the later
    // not at all.
    let apart = held_a.delay_ms - held_b.delay_ms + lag_ms;
    let frames = delay_frames(apart.abs(), rate);
    let delay = round(frames as f64 / rate * 1000.0, 3);
    let (delay_a, delay_b) = if apart >= 0.0 { (delay, 0.0) } else { (0.0, delay) };
    let flip = |i: Invert| match i {
        Invert::None => Invert::Both,
        _ => Invert::None,
    };
    let invert_b = if inverted { flip(held_b.invert) } else { held_b.invert };
    let measured = json!({
        "offset_ms": round(lag_ms, 3),
        "offset_frames": round(found.lag, 2),
        "polarity": if inverted { "inverted" } else { "same" },
        "correlation": round(found.correlation, 3),
        "correlation_now": round(found.correlation_now, 3),
        "clarity": round(found.clarity, 2),
    });
    let mut reply = json!({
        "a": a,
        "b": b,
        "section": section,
        "measured": measured,
        "align": {
            a.clone(): {"delay_ms": delay_a, "invert": held_a.invert.as_str()},
            b.clone(): {"delay_ms": delay_b, "invert": invert_b.as_str()},
        },
    });
    if found.edge || found.clarity < CLEAR {
        let why = if found.edge {
            format!("{a} and {b} line up best at the edge of the {max_ms} ms looked through: they may be further apart; a larger --max-ms looks further")
        } else {
            format!(
            "{a} and {b} have no clear lag within {max_ms} ms (clarity {:.2}, under {CLEAR}): two takes of one source make one peak several times any other; unrelated parts, a steady tone, whose every period is a peak, or two further apart than that, which a larger --max-ms looks for, do not",
            found.clarity
            )
        };
        if dry_run {
            reply["clear"] = json!(false);
            reply["note"] = json!(why);
            return Ok(reply);
        }
        return Err(format!("{why}. Nothing was changed; --dry-run reads it, --section reads a part where they play together"));
    }
    if delay > MOST_MS {
        return Err(format!("{a} and {b} would be {delay} ms apart, over the {MOST_MS} ms a utility holds back"));
    }
    reply["clear"] = json!(true);
    // What changes, track by track: a new utility at the head of the chain,
    // or the fields of the one there.
    let mut commands = Vec::new();
    for (track, was, delay_ms, invert) in [(&a, &held_a, delay_a, held_a.invert), (&b, &held_b, delay_b, invert_b)] {
        if was.exists {
            let field = |name: &str| format!("tracks.{track}.effects.{ID}.{name}");
            let changes = (was.delay_ms - delay_ms).abs() > 1e-9 || was.invert != invert;
            // A bypassed one is heard as nothing: it is written whole and
            // switched on, or left as it is when nothing is wanted of it.
            if was.bypassed && changes {
                commands.push(Command::Set { path: field("delay_ms"), value: json!(delay_ms) });
                commands.push(Command::Set { path: field("invert"), value: json!(invert.as_str()) });
                commands.push(Command::Set { path: field("bypass"), value: json!(false) });
            } else if !was.bypassed {
                if (was.delay_ms - delay_ms).abs() > 1e-9 {
                    commands.push(Command::Set { path: field("delay_ms"), value: json!(delay_ms) });
                }
                if was.invert != invert {
                    commands.push(Command::Set { path: field("invert"), value: json!(invert.as_str()) });
                }
            }
        } else if delay_ms > 0.0 || invert != Invert::None {
            let mut fields = Fields::new();
            fields.insert("type".into(), json!("utility"));
            fields.insert("id".into(), json!(ID));
            if delay_ms > 0.0 {
                fields.insert("delay_ms".into(), json!(delay_ms));
            }
            if invert != Invert::None {
                fields.insert("invert".into(), json!(invert.as_str()));
            }
            commands.push(Command::EffectAdd { owner: format!("tracks.{track}"), index: Some(0), fields });
        }
    }
    if dry_run {
        reply["dry_run"] = json!(true);
        reply["changed"] = json!(!commands.is_empty());
        return Ok(reply);
    }
    if commands.is_empty() {
        reply["changed"] = json!(false);
        return Ok(reply);
    }
    let label = format!("Align {b} to {a}");
    let done = route(cli, project, Command::Batch { commands, label: Some(label) }, None)?;
    reply["changed"] = json!(true);
    if let (Some(out), Some(done)) = (reply.as_object_mut(), done.as_object()) {
        for key in ["project_sha256", "change"] {
            if let Some(v) = done.get(key) {
                out.insert(key.into(), v.clone());
            }
        }
    }
    Ok(reply)
}
