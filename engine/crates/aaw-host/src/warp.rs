//! `audio.warp`: an audio clip's warp markers, seconds of its file pinned to
//! its beats, set, added, moved, removed or cleared. A clip without markers
//! is given the two its playing implies first, at its start and its end, so
//! a marker added to it changes nothing else; a `source_bpm` it had is then
//! in those markers. The clip's `source_start_seconds` is kept the second
//! the markers give its beat 0, as the model keeps it.

use crate::command::{beat_text, beat_value, offset_at, set, Edit, Outcome, Span, WarpPin};
use crate::tree::Node;
use aaw_model::value::Value;
use aaw_model::warp::Warp;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};
use serde_json::{json, Value as Json};

type Result<T> = std::result::Result<T, String>;

/// How many stretches a reply lists, the furthest from the file's speed first.
const LISTED: usize = 8;

/// A warp's markers as the song writes them.
pub(crate) fn warp_node(warp: &Warp) -> Node {
    let list: Vec<Json> = warp
        .points()
        .iter()
        .map(|(b, s)| json!({"beat": crate::command::to_json(&beat_value(b)), "seconds": s}))
        .collect();
    Node::new(&aaw_model::json_value(&Json::Array(list).to_string()).expect("markers are JSON"))
}

/// Moves a warped clip's markers `by` beats earlier, for a clip whose start
/// moved `by` beats later in its audio: a trim, or the right half of a cut.
pub(crate) fn shift_warp(node: &mut Node, by: &BigRational) {
    if by.is_zero() {
        return;
    }
    let Some(warp) = Span::warp_of(node) else { return };
    if let Some(m) = node.map_mut() {
        m.insert("warp".into(), warp_node(&warp.shifted(by)));
    }
}

impl Edit<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn audio_warp(
        &mut self,
        clip: &str,
        markers: Option<&[WarpPin]>,
        add: Option<&WarpPin>,
        moved: Option<&WarpPin>,
        remove: Option<&Json>,
        clear: bool,
        out: &mut Outcome,
    ) -> Result<()> {
        let given = [markers.is_some(), add.is_some(), moved.is_some(), remove.is_some(), clear];
        if given.iter().filter(|g| **g).count() != 1 {
            return Err("audio.warp takes one of markers, add, move, remove or clear".into());
        }
        let loc = self.audio_clip(clip).ok_or_else(|| format!("{clip} is not an audio clip: warp markers are an audio clip's, tracks.T.audio.N"))?;
        let name = self.text(&loc);
        let span = self.audio_span(self.node(&loc))?;
        if clear {
            if span.warp.is_none() {
                return Err(format!("{name} has no warp markers"));
            }
            if let Some(m) = self.node_mut(&loc).map_mut() {
                m.shift_remove("warp");
            }
            out.label = format!("Unwarp {name}");
            return Ok(());
        }
        let node = self.node(&loc).clone();
        let repitched = !matches!(node.get("stretch"), Some(Node::Leaf(Value::Str(s))) if s.as_str() != "repitch");
        if repitched && crate::command::number(node.get("transpose")).is_some_and(|t| t != 0.0) {
            return Err(format!(
                "{name} is transposed by repitching, which makes it shorter, while warp markers pin its beats: give it stretch preserve_pitch first"
            ));
        }
        let pin = |p: &WarpPin| -> Result<(BigRational, Option<f64>)> { Ok((offset_at(&p.beat)?, p.seconds)) };
        let mut points: Vec<(BigRational, f64)> = match &span.warp {
            Some(w) => w.points().to_vec(),
            None if markers.is_some() => Vec::new(),
            // What the clip plays now, at its start and its end, the end to
            // a thousandth of a beat: the second is the one playing there.
            None => {
                let end = span
                    .end_beat()
                    .map(|e| e - &span.at)
                    .filter(|e| e.is_positive())
                    .map(|e| aaw_model::beat::float_fraction((e.to_f64().unwrap_or(0.0) * 1000.0).round() / 1000.0))
                    .filter(|e| e.is_positive())
                    .unwrap_or_else(|| BigRational::from_integer(4.into()));
                vec![(BigRational::zero(), span.start), (end.clone(), span.source(&(&span.at + &end)))]
            }
        };
        let label;
        if let Some(list) = markers {
            points = list
                .iter()
                .map(|p| {
                    let (b, s) = pin(p)?;
                    Ok((b, s.ok_or("Each of markers needs its seconds")?))
                })
                .collect::<Result<_>>()?;
            points.sort_by(|a, b| a.0.cmp(&b.0));
            label = format!("Warp {name} with {} markers", points.len());
        } else if let Some(p) = add {
            let (beat, seconds) = pin(p)?;
            if points.iter().any(|(b, _)| *b == beat) {
                return Err(format!("{name} has a marker at beat {} already: move it", beat_text(&beat)));
            }
            let seconds = seconds.unwrap_or_else(|| span.source(&(&span.at + &beat)));
            points.push((beat.clone(), seconds));
            points.sort_by(|a, b| a.0.cmp(&b.0));
            label = format!("Add a warp marker to {name} at beat {}", beat_text(&beat));
        } else if let Some(p) = moved {
            let (beat, seconds) = pin(p)?;
            let seconds = seconds.ok_or("move needs the seconds the marker pins")?;
            let i = points.iter().position(|(b, _)| *b == beat).ok_or_else(|| self.no_marker(&name, &beat, &points))?;
            points[i].1 = seconds;
            label = format!("Move the warp marker of {name} at beat {}", beat_text(&beat));
        } else {
            let beat = offset_at(remove.expect("one was given"))?;
            let i = points.iter().position(|(b, _)| *b == beat).ok_or_else(|| self.no_marker(&name, &beat, &points))?;
            if points.len() <= 2 {
                return Err(format!("{name} keeps two warp markers at least; clear unwarps it"));
            }
            points.remove(i);
            label = format!("Remove the warp marker of {name} at beat {}", beat_text(&beat));
        }
        let warp = Warp::new(points).map_err(|e| format!("{name}: {e}"))?;
        let start = warp.seconds_at(&BigRational::zero());
        if start < -1e-9 {
            return Err(format!(
                "{name}: the markers put its start, beat 0, at {} s, before its file's start",
                aaw_model::pyfmt::float_repr(start)
            ));
        }
        let node = self.node_mut(&loc);
        set(node, "source_start_seconds", Value::Float(start.max(0.0)));
        if let Some(m) = node.map_mut() {
            m.shift_remove("source_bpm");
            m.insert("warp".into(), warp_node(&warp));
        }
        out.label = label;
        out.report.insert("markers".into(), json!(warp.points().len()));
        out.report.insert("stretches".into(), self.stretches(&span.at, &warp, span.stop()));
        Ok(())
    }

    fn no_marker(&self, name: &str, beat: &BigRational, points: &[(BigRational, f64)]) -> String {
        let at: Vec<String> = points.iter().map(|(b, _)| beat_text(b)).collect();
        format!("{name} has no warp marker at beat {}; its markers are at beats {}", beat_text(beat), at.join(", "))
    }

    /// Each stretch of a warped clip with its speed against its file at the
    /// song's tempo there, the furthest from 1 first.
    fn stretches(&self, at: &BigRational, warp: &Warp, stop: Option<f64>) -> Json {
        let map = self.tempo();
        let until = stop.and_then(|s| BigRational::from_float(warp.beat_at(s)));
        let mut rows: Vec<(f64, Json)> = warp
            .stretches(until.as_ref())
            .iter()
            .map(|(beat, seconds, per_beat)| {
                let tempo = map.tempo_at_exact(&(at + beat));
                let speed = per_beat * tempo / 60.0;
                let percent = (speed - 1.0) * 100.0;
                let row = json!({
                    "beat": crate::command::to_json(&beat_value(beat)),
                    "seconds": seconds,
                    "speed": (speed * 10000.0).round() / 10000.0,
                    "percent": (percent * 100.0).round() / 100.0,
                });
                (percent.abs(), row)
            })
            .collect();
        let count = rows.len();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        let listed: Vec<Json> = rows.into_iter().take(LISTED).map(|(_, r)| r).collect();
        json!({"count": count, "furthest": listed, "speed_is": "seconds of the file a second of the song plays: above 1 faster than the file, below 1 slower"})
    }
}
