//! `daw audio warp`: an audio clip's warp markers. `--to-beats` pins the
//! downbeats (or beats) of the clip's file, from its beat map (`daw samples
//! beats`), to the clip's bars: the file's bar N on the clip's beat 0 and
//! each bar after it a bar later, so the song keeps every bar on the grid
//! whatever its own tempo does. The rest are `audio.warp` as it is.

use crate::{files, route, text, Cli, Song};
use aaw_host::command::{beat_value, Command, WarpPin};
use aaw_host::python;
use aaw_host::session::value_json;
use clap::ValueEnum;
use num_rational::BigRational;
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, String>;

/// Which beats of the map are pinned.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum By {
    /// A marker a downbeat: each bar stretched to a bar of the grid.
    Bar,
    /// A marker a beat: a song that drifts within the bar held on every beat.
    Beat,
}

/// How far before a downbeat a clip may start and still start on it: a cut
/// placed a little ahead of the beat.
const AHEAD_SECONDS: f64 = 0.05;

pub fn to_beats(cli: &Cli, project: &Song, clip: &str, by: By, from_bar: Option<i64>) -> Result<Json> {
    let song = files(project);
    let dir = song.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let found = route(cli, project, Command::Get { path: clip.to_string() }, None)?;
    let Some(sample) = found.get("sample").and_then(Json::as_str) else {
        return Err(format!("{clip} is not an audio clip: warp markers are an audio clip's, tracks.T.audio.N"));
    };
    let start = found.get("source_start_seconds").and_then(Json::as_f64).unwrap_or(0.0);
    let asset = route(cli, project, Command::Get { path: format!("samples.{sample}") }, None)?;
    let file = dir.join(asset.get("path").and_then(Json::as_str).ok_or_else(|| format!("Sample {sample} has no path"))?);
    let file = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
    let session = aaw_model::load(&song, false).map_err(text)?.session;
    let bar_beats = session.meter().bar();
    let map = python::run("samples", &["beats", &file.to_string_lossy(), "--meter", &session.time_signature, "--all"])?;

    let beats: Vec<(f64, i64, i64)> = map["beats"]
        .as_array()
        .ok_or("The beat map has no beats")?
        .iter()
        .filter_map(|b| Some((b["seconds"].as_f64()?, b["bar"].as_i64()?, b["beat"].as_i64()?)))
        .filter(|b| b.1 >= 1)
        .collect();
    let mut per_bar: BTreeMap<i64, i64> = BTreeMap::new();
    for b in &beats {
        *per_bar.entry(b.1).or_default() += 1;
    }
    let downbeats: Vec<(f64, i64)> = beats.iter().filter(|b| b.2 == 1).map(|b| (b.0, b.1)).collect();
    // The file's bar on the clip's start: the one asked for, or the first
    // downbeat the clip plays.
    let first = match from_bar {
        Some(n) => downbeats.iter().find(|d| d.1 == n).copied().ok_or_else(|| {
            format!("The beat map of {sample} has no bar {n}: its bars are {} to {}", downbeats.first().map_or(0, |d| d.1), downbeats.last().map_or(0, |d| d.1))
        })?,
        None => downbeats
            .iter()
            .find(|d| d.0 >= start - AHEAD_SECONDS)
            .copied()
            .ok_or_else(|| format!("{clip} starts after the last downbeat of {sample}'s beat map"))?,
    };
    let n = first.1;
    let int = |x: i64| BigRational::from_integer(x.into());
    let pins: Vec<WarpPin> = beats
        .iter()
        .filter(|b| by == By::Beat || b.2 == 1)
        .map(|&(seconds, bar, beat)| {
            let into = BigRational::new((beat - 1).into(), per_bar[&bar].max(1).into());
            let at = (int(bar - n) + into) * &bar_beats;
            WarpPin { beat: value_json(&beat_value(&at)), seconds: Some(seconds) }
        })
        .collect();
    if pins.len() < 2 {
        return Err(format!("The beat map of {sample} has {} downbeats: warp needs two or more", pins.len()));
    }
    let mut reply = route(
        cli,
        project,
        Command::AudioWarp { clip: clip.to_string(), markers: Some(pins), add: None, moved: None, remove: None, clear: false },
        None,
    )?;
    let odd: Vec<Json> = map["odd_bars"]
        .as_array()
        .map(|a| a.iter().filter_map(|o| o.get("bar").and_then(Json::as_i64).or_else(|| o.as_i64())).map(|b| json!(b - n + 1)).collect())
        .unwrap_or_default();
    let out = reply.as_object_mut().ok_or("The host replied with no object")?;
    out.insert("by".into(), json!(match by {
        By::Bar => "bar",
        By::Beat => "beat",
    }));
    out.insert("from_bar".into(), json!(n));
    out.insert("starts_at_seconds".into(), json!(first.0));
    if (first.0 - start).abs() > 0.001 {
        out.insert(
            "start_moved".into(),
            json!(format!(
                "The clip starts on the file's bar {n} now, {:+.3} s from where it started; daw audio trim --start an earlier beat brings back what is before it",
                first.0 - start
            )),
        );
    }
    if !odd.is_empty() {
        out.insert("odd_bars".into(), Json::Array(odd));
    }
    out.insert(
        "beat_map".into(),
        json!({"file": file, "analyzer": map["analyzer"], "beats_from": map["model"].get("beats_from").cloned().unwrap_or(Json::Null)}),
    );
    Ok(reply)
}
