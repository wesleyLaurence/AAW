//! `daw align`: two tracks of one source lined up. Both are rendered as the
//! song plays them, their lag and polarity measured (`aaw_dsp::align`), and
//! the earlier one held back by a utility named `align` at the head of its
//! chain, the later one's flipped there when it is the other's polarity.

use crate::{route_expecting, text, Cli, Song};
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
const MOST_MS: f64 = aaw_dsp::utility::MOST_MS;

/// The frames of offset left that are already as near as whole frames
/// come: half a frame, and a quarter for how finely a lag is read. Within
/// it the delays are kept, so a second run changes nothing.
const SETTLED: f64 = 0.75;

/// The size of correlation a polarity is read from: under it the two sum
/// about as well either way, and B's polarity is left as it is.
const POLARITY: f64 = 0.2;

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
    let index = t.effects.iter().position(|e| e.id() == Some(ID));
    // A lane names an effect by its id or by its place in the chain.
    let laned = |i: usize| t.automation.iter().any(|l| l.param.starts_with(&format!("effects.{ID}.")) || l.param.starts_with(&format!("effects.{i}.")));
    match index.map(|i| (i, &t.effects[i])) {
        None => Ok(Held { exists: false, bypassed: false, delay_ms: 0.0, invert: Invert::None }),
        // Switched on, a bypassed one's other fields, and its lanes, would
        // sound too.
        Some((i, Effect::Utility(u)))
            if u.bypass
                && (u.gain_db != 0.0
                    || u.pan != 0.0
                    || u.width_percent != 100.0
                    || u.mono
                    || u.mono_below_hz.is_some()
                    || laned(i)) =>
        {
            Err(format!(
                "tracks.{track}.effects.{ID} is bypassed with gain, pan, width, mono or lanes of its own, which switching it on would sound: switch it on, or give it another id"
            ))
        }
        Some((_, Effect::Utility(u))) if u.bypass => Ok(Held { exists: true, bypassed: true, delay_ms: 0.0, invert: Invert::None }),
        Some((_, Effect::Utility(u))) if matches!(u.invert, Invert::None | Invert::Both) => {
            Ok(Held { exists: true, bypassed: false, delay_ms: u.delay_ms, invert: u.invert })
        }
        Some((_, Effect::Utility(u))) => Err(format!(
            "tracks.{track}.effects.{ID} inverts {} alone; align flips both channels: set its invert to none or both first",
            u.invert.as_str()
        )),
        Some((_, e)) => Err(format!("tracks.{track}.effects.{ID} is a {}, not the utility align writes: give it another id", e.kind())),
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
    // The devices' caches made from the song as stems renders it, mute and
    // solo left out, so a device's input is as it would sound too.
    let settled = aaw_host::devices::settle(&aaw_engine::offline::unmuted(&p), directory, true)?;
    let (rate, stems) = aaw_engine::offline::stems(&path, &[&a, &b], section, settled.caches)?;
    let rate = rate as f64;
    if let Some(i) = stems.iter().position(|s| s.iter().any(|f| !(f[0].is_finite() && f[1].is_finite()))) {
        return Err(format!("{} has samples that are not numbers in the render: nothing to line up", [&a, &b][i]));
    }
    let found = measure(&mono(&stems[0]), &mono(&stems[1]), (max_ms / 1000.0 * rate).round().max(1.0) as usize).ok_or_else(|| {
        let silent = if stems[0].iter().all(|f| f[0] == 0.0 && f[1] == 0.0) { &a } else { &b };
        format!("{silent} is silent in the render{}: nothing to line up", section.map_or(String::new(), |s| format!(" of section {s}")))
    })?;
    let polarity_clear = found.correlation.abs() >= POLARITY;
    let inverted = polarity_clear && found.correlation < 0.0;
    let lag_ms = found.lag / rate * 1000.0;
    let moving_ms = if found.lag.abs() < SETTLED { 0.0 } else { lag_ms };
    // B is changed and A kept, so A stays lined up with what it was lined
    // up to before: B's delay less how far it trails now. When B would have
    // to be early, it holds nothing and A waits for it instead.
    let whole = |ms: f64| round(delay_frames(ms, rate) as f64 / rate * 1000.0, 3);
    // What each held back as the render played it: whole frames.
    let held_a = Held { delay_ms: whole(held_a.delay_ms), ..held_a };
    let held_b = Held { delay_ms: whole(held_b.delay_ms), ..held_b };
    let wanted_b = held_b.delay_ms - moving_ms;
    let (delay_a, delay_b) = if wanted_b >= 0.0 { (held_a.delay_ms, whole(wanted_b)) } else { (whole(held_a.delay_ms - wanted_b), 0.0) };
    let flip = |i: Invert| match i {
        Invert::None => Invert::Both,
        _ => Invert::None,
    };
    let invert_b = if inverted { flip(held_b.invert) } else { held_b.invert };
    let measured = json!({
        "offset_ms": round(lag_ms, 3),
        "offset_frames": round(found.lag, 2),
        "polarity": if !polarity_clear { "unclear" } else if inverted { "inverted" } else { "same" },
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
    // A reading that is not a number is not clear either.
    if found.edge || !(found.clarity >= CLEAR) || !found.lag.is_finite() || !found.correlation.is_finite() {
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
    if delay_a.max(delay_b) > MOST_MS {
        return Err(format!("{a} or {b} would be held back {} ms, over the {MOST_MS} ms a utility holds", delay_a.max(delay_b)));
    }
    reply["clear"] = json!(true);
    // The tracks whose delay or polarity changes, and the other tracks lined
    // up with an `align` of their own, perhaps to one of them: which, align
    // cannot know.
    let moved: Vec<&str> = [(&a, &held_a, delay_a, held_a.invert), (&b, &held_b, delay_b, invert_b)]
        .iter()
        .filter(|(_, was, delay, invert)| (was.delay_ms - delay).abs() > 1e-9 || was.invert != *invert)
        .map(|(t, ..)| t.as_str())
        .collect();
    let others: Vec<String> = p
        .tracks
        .iter()
        .filter(|t| t.id != a && t.id != b)
        .filter(|t| {
            t.effects.iter().any(|e| matches!(e, Effect::Utility(u) if e.id() == Some(ID) && !u.bypass && (u.delay_ms > 0.0 || u.invert != Invert::None)))
        })
        .map(|t| t.id.clone())
        .collect();
    let mut notes = Vec::new();
    if !polarity_clear {
        notes.push(format!(
            "the two correlate {:.2} at that offset, too little to say their polarity: {b}'s is left as it is; the low bands of the two together, flipped and not, decide it",
            found.correlation
        ));
    }
    if !moved.is_empty() && !others.is_empty() {
        notes.push(format!(
            "{} now held back or flipped otherwise than before, and {} lined up with an align of their own: any of those lined up to {} is to be lined up to it again",
            moved.join(" and "),
            others.join(", "),
            moved.join(" or ")
        ));
    }
    if !notes.is_empty() {
        reply["note"] = json!(notes.join("; "));
    }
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
    // Refused if the song changed while it was measured: the host's song,
    // and any --expect, must be the one read from disk.
    let measured = aaw_model::project_hash(&p);
    if cli.expect.as_ref().is_some_and(|x| *x != measured) {
        return Err(format!(
            "The song measured, {measured}, is not the one --expect names: the host's last edits may not be saved yet; nothing was changed, so try again"
        ));
    }
    let expect = Some(measured);
    let done = route_expecting(cli, project, Command::Batch { commands, label: Some(label) }, None, expect)?;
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
