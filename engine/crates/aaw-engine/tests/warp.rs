//! Warp markers: a song played live, with an intro, a step from 120 to 150
//! and each beat off by up to 8 ms, warped onto a session at a steady 128,
//! plays every pinned beat on the grid; a loop repeats the warped content,
//! and a tempo lane under the clip moves its beats with the grid.

mod common;

use aaw_engine::program::{compile, Program};
use aaw_engine::render::{Frame, Renderer};
use common::write_sample;
use num_rational::BigRational;
use std::path::Path;
use std::sync::Arc;

const RATE: i64 = 48000;
const BEATS: usize = 96;

/// Where beat `k` of the live song is in its file: a second of intro, 32
/// beats at 120, then 150, each beat off by up to 8 ms.
fn live_beat(k: usize) -> f64 {
    let grid = if k < 32 { 1.0 + k as f64 * 0.5 } else { 1.0 + 16.0 + (k - 32) as f64 * 0.4 };
    grid + 0.008 * (k as f64 * 1.7).sin()
}

fn write_live(dir: &Path) {
    let seconds = live_beat(BEATS - 1) + 1.0;
    let mut x = vec![[0.0f32; 2]; (seconds * RATE as f64) as usize];
    for k in 0..BEATS {
        x[(live_beat(k) * RATE as f64).round() as usize] = [0.8, 0.8];
    }
    write_sample(dir, "live.wav", x, RATE as u32);
}

/// Markers pinning every `every`th beat of the live song to its beat.
fn markers(every: usize) -> String {
    let list: Vec<String> = (0..BEATS).step_by(every).map(|k| format!("{{beat: {k}, seconds: {}}}", live_beat(k))).collect();
    format!("[{}]", list.join(", "))
}

fn song(clip: &str, extra: &str) -> String {
    format!(
        "session: {{tempo: 128, sample_rate: {RATE}, length_beats: 104, end_fade_ms: 0}}
samples:
  live: {{path: live.wav}}
tracks:
- id: song
  audio: [{clip}]
{extra}"
    )
}

fn compiled(dir: &Path, text: &str) -> (aaw_model::Project, Arc<Program>) {
    let path = dir.join("song.yaml");
    std::fs::write(&path, text).unwrap();
    let p = aaw_model::load(&path, true).unwrap();
    let program = Arc::new(compile(&p, dir).unwrap());
    (p, program)
}

fn mix(program: &Arc<Program>) -> Vec<Frame> {
    let mut r = Renderer::new(program.clone(), 0, 1024);
    let mut out = Vec::new();
    let mut block = vec![[0.0; 2]; 1024];
    while !r.finished() {
        let n = 1024.min(program.total + program.latency - r.position());
        let heard = r.heard();
        r.render(&mut block[..n], |_, _, _| {});
        for (k, f) in block[..n].iter().enumerate() {
            if (0..program.total as i64).contains(&(heard + k as i64)) {
                out.push(*f);
            }
        }
    }
    out
}

/// The frame of each click's peak.
fn peaks(x: &[Frame]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut quiet = usize::MAX;
    for (i, f) in x.iter().enumerate() {
        if f[0].abs() > 0.05 {
            if quiet > 2000 {
                starts.push(i);
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    starts
        .iter()
        .map(|&s| (s..(s + 64).min(x.len())).max_by(|a, b| x[*a][0].abs().total_cmp(&x[*b][0].abs())).unwrap())
        .collect()
}

fn beat(n: usize) -> BigRational {
    BigRational::from_integer(n.into())
}

/// Each click's frame against the frame of the session beat it is pinned to.
fn assert_on_grid(p: &aaw_model::Project, found: &[usize], beats: &[usize], at: usize, frames: i64) {
    let map = p.tempo_map();
    assert_eq!(found.len(), beats.len(), "{found:?}");
    for (got, b) in found.iter().zip(beats) {
        let want = map.frame(&beat(at + b), RATE);
        assert!((*got as i64 - want).abs() <= frames, "beat {b}: the click is at {got}, the grid at {want}");
    }
}

#[test]
fn a_live_song_warped_by_beat_plays_every_beat_on_the_grid() {
    let dir = tempfile::tempdir().unwrap();
    write_live(dir.path());
    let clip = format!("{{sample: live, at: 4, fade_in_ms: 0, warp: {}}}", markers(1));
    let (p, program) = compiled(dir.path(), &song(&clip, ""));
    assert_eq!(p.schema_version(), 3);
    // The markers give the clip's start: beat 0 is the first beat, after the intro.
    assert_eq!(p.tracks[0].audio[0].source_start_seconds, live_beat(0));
    let all: Vec<usize> = (0..BEATS).collect();
    assert_on_grid(&p, &peaks(&mix(&program)), &all, 4, 2);
}

#[test]
fn stretched_at_its_pitch_each_beat_is_within_5_ms() {
    let dir = tempfile::tempdir().unwrap();
    write_live(dir.path());
    let clip = format!("{{sample: live, at: 4, stretch: preserve_pitch, fade_in_ms: 0, warp: {}}}", markers(1));
    let (p, program) = compiled(dir.path(), &song(&clip, ""));
    let all: Vec<usize> = (0..BEATS).collect();
    assert_on_grid(&p, &peaks(&mix(&program)), &all, 4, RATE / 200);
}

#[test]
fn warped_by_bar_each_downbeat_is_on_the_grid() {
    let dir = tempfile::tempdir().unwrap();
    write_live(dir.path());
    let clip = format!("{{sample: live, at: 4, fade_in_ms: 0, warp: {}}}", markers(4));
    let (p, program) = compiled(dir.path(), &song(&clip, ""));
    let found = peaks(&mix(&program));
    assert_eq!(found.len(), BEATS);
    let downbeats: Vec<usize> = (0..BEATS).step_by(4).collect();
    let on_bars: Vec<usize> = downbeats.iter().map(|&b| found[b]).collect();
    assert_on_grid(&p, &on_bars, &downbeats, 4, 2);
    // Between them each beat keeps the drift it was played with, the 8 ms.
    let map = p.tempo_map();
    let worst = (0..BEATS).map(|b| (found[b] as i64 - map.frame(&beat(4 + b), RATE)).abs()).max().unwrap();
    assert!(worst > RATE / 1000 && worst < RATE / 50, "{worst}");
}

#[test]
fn a_warped_loop_repeats_its_warped_content() {
    let dir = tempfile::tempdir().unwrap();
    write_live(dir.path());
    let clip = format!("{{sample: live, at: 4, fade_in_ms: 0, loop_beats: 8, length_beats: 32, warp: {}}}", markers(1));
    let (p, program) = compiled(dir.path(), &song(&clip, ""));
    let found = peaks(&mix(&program));
    // The last repetition's fade out plays the click it ends on.
    let all: Vec<usize> = (0..=32).collect();
    assert_on_grid(&p, &found, &all, 4, 2);
}

#[test]
fn under_a_tempo_lane_the_warped_beats_follow_the_steps() {
    let dir = tempfile::tempdir().unwrap();
    write_live(dir.path());
    let lane = "master:
  automation:
  - param: tempo
    points:
    - {at: 0, value: 128.0, curve: hold}
    - {at: 36, value: 100.0, curve: hold}
    - {at: 61, value: 140.0, curve: hold}
";
    let clip = format!("{{sample: live, at: 4, fade_in_ms: 0, warp: {}}}", markers(4));
    let (p, program) = compiled(dir.path(), &song(&clip, lane));
    let found = peaks(&mix(&program));
    let downbeats: Vec<usize> = (0..BEATS).step_by(4).collect();
    let on_bars: Vec<usize> = downbeats.iter().map(|&b| found[b]).collect();
    // A step inside a stretch is a part a step, which crosses over 5 ms early.
    assert_on_grid(&p, &on_bars, &downbeats, 4, 2);
}

#[test]
fn a_warped_clip_refuses_source_bpm_and_a_repitched_transpose() {
    let dir = tempfile::tempdir().unwrap();
    write_live(dir.path());
    let path = dir.path().join("song.yaml");
    for (clip, why) in [
        ("{sample: live, source_bpm: 120, warp: [{beat: 0, seconds: 1}, {beat: 4, seconds: 3}]}", "source_bpm must be null"),
        ("{sample: live, transpose: 2, warp: [{beat: 0, seconds: 1}, {beat: 4, seconds: 3}]}", "preserve_pitch"),
        ("{sample: live, warp: [{beat: 0, seconds: 1}]}", "at least two"),
        ("{sample: live, warp: [{beat: 0, seconds: 3}, {beat: 4, seconds: 1}]}", "seconds must rise"),
        ("{sample: live, warp: [{beat: 4, seconds: 1}, {beat: 4, seconds: 3}]}", "beats must rise"),
        ("{sample: live, source_start_seconds: 0.5, warp: [{beat: 0, seconds: 1}, {beat: 4, seconds: 3}]}", "daw audio trim"),
        ("{sample: live, warp: [{beat: 4, seconds: 1}, {beat: 8, seconds: 3}]}", "before its file's start"),
    ] {
        std::fs::write(&path, song(clip, "")).unwrap();
        let e = aaw_model::load(&path, true).unwrap_err().to_string();
        assert!(e.contains(why), "{clip}: {e}");
    }
    // Markers before the clip's start are kept: it starts on the second they give beat 0.
    std::fs::write(&path, song("{sample: live, warp: [{beat: -4, seconds: 1}, {beat: 4, seconds: 5}]}", "")).unwrap();
    let p = aaw_model::load(&path, true).unwrap();
    assert_eq!(p.tracks[0].audio[0].source_start_seconds, 3.0);
    let saved = aaw_model::yaml_emit::dump(&p.dump(true));
    assert!(saved.contains("warp:") && saved.contains("beat: -4"), "{saved}");
}
