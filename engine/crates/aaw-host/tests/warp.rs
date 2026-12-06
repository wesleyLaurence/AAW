//! `audio.warp` through the host, and a warped clip kept through the edits
//! that cut it: a split, a trim, a cut and a range delete render every beat
//! where the whole clip did, and a join makes the halves one again.

mod common;

use aaw_engine::program::compile;
use aaw_engine::render::Renderer;
use aaw_host::session::Session;
use common::{edit, get};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const RATE: i64 = 48000;
const BEATS: usize = 48;

/// Beat `k` of a song played live: half a second of intro, then 120 to
/// beat 24, then 150, each off by up to 8 ms.
fn live_beat(k: usize) -> f64 {
    let grid = if k < 24 { 0.5 + k as f64 * 0.5 } else { 0.5 + 12.0 + (k - 24) as f64 * 0.4 };
    grid + 0.008 * (k as f64 * 1.7).sin()
}

fn write(dir: &Path) -> PathBuf {
    let seconds = live_beat(BEATS - 1) + 1.0;
    let mut x = vec![[0.0f32; 2]; (seconds * RATE as f64) as usize];
    for k in 0..BEATS {
        x[(live_beat(k) * RATE as f64).round() as usize] = [0.8, 0.8];
    }
    std::fs::write(dir.join("live.wav"), aaw_engine::wav::float_wav_bytes(&x, RATE as u32)).unwrap();
    let markers: Vec<String> = (0..BEATS).step_by(4).map(|k| format!("{{beat: {k}, seconds: {}}}", live_beat(k))).collect();
    let path = dir.join("song.yaml");
    std::fs::write(
        &path,
        format!(
            "session: {{tempo: 128, sample_rate: {RATE}, length_beats: 56, end_fade_ms: 0}}
samples:
  live: {{path: live.wav}}
tracks:
- id: song
  audio:
  - {{sample: live, at: 4, fade_in_ms: 0, fade_out_ms: 0, warp: [{}]}}
",
            markers.join(", ")
        ),
    )
    .unwrap();
    path
}

/// Where each click of the song is heard, in frames.
fn clicks(s: &Session, dir: &Path) -> Vec<i64> {
    let program = Arc::new(compile(s.project(), dir).unwrap());
    let mut r = Renderer::new(program.clone(), 0, 1024);
    let mut x = Vec::new();
    let mut block = vec![[0.0; 2]; 1024];
    while !r.finished() {
        let n = 1024.min(program.total + program.latency - r.position());
        r.render(&mut block[..n], |_, _, _| {});
        x.extend_from_slice(&block[..n]);
    }
    let mut out = Vec::new();
    let mut quiet = usize::MAX;
    for (i, f) in x.iter().enumerate() {
        if f[0].abs() > 0.05 {
            if quiet > 2000 {
                let peak = (i..(i + 64).min(x.len())).max_by(|a, b| x[*a][0].abs().total_cmp(&x[*b][0].abs())).unwrap();
                out.push(peak as i64);
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    out
}

fn same_clicks(a: &[i64], b: &[i64]) {
    assert_eq!(a.len(), b.len(), "{a:?}\n{b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() <= 2, "{x} against {y}\n{a:?}\n{b:?}");
    }
}

fn clip(s: &Session, i: usize) -> serde_json::Value {
    get(s, &format!("tracks.song.audio.{i}"))
}

#[test]
fn a_split_a_trim_a_cut_and_a_range_delete_keep_every_beat() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path());
    let mut s = Session::open(&path, false).unwrap();
    let whole = clicks(&s, dir.path());
    assert_eq!(whole.len(), BEATS);

    // A split: the right half's markers counted from where it starts.
    edit(&mut s, json!({"op": "audio.split", "clip": "tracks.song.audio.0", "at": 4 + 13})).unwrap();
    let right = clip(&s, 1);
    assert_eq!(right["at"], 17);
    assert_eq!(right["warp"][0]["beat"], -13);
    assert_eq!(right["warp"][4]["beat"], 3);
    same_clicks(&clicks(&s, dir.path()), &whole);

    // Joined again, it is the clip it was.
    edit(&mut s, json!({"op": "clip.join", "clips": ["tracks.song.audio.0", "tracks.song.audio.1"]})).unwrap();
    assert_eq!(get(&s, "tracks.song.audio").as_array().unwrap().len(), 1);
    assert_eq!(clip(&s, 0)["warp"][1]["beat"], 4);
    same_clicks(&clicks(&s, dir.path()), &whole);

    // A trim of its start: what it still plays plays where it did.
    edit(&mut s, json!({"op": "audio.trim", "clip": "tracks.song.audio.0", "start": 4 + 8})).unwrap();
    assert_eq!(clip(&s, 0)["warp"][0]["beat"], -8);
    same_clicks(&clicks(&s, dir.path()), &whole[8..]);
    // Back to its start: the markers before it bring the audio back.
    edit(&mut s, json!({"op": "audio.trim", "clip": "tracks.song.audio.0", "start": 4})).unwrap();
    same_clicks(&clicks(&s, dir.path()), &whole);

    // A cut of beats 8 to 16 of the clip closes the gap: the beats after it
    // are eight beats earlier.
    edit(&mut s, json!({"op": "audio.cut", "track": "song", "from": 12, "to": 20})).unwrap();
    let cut = clicks(&s, dir.path());
    let map = s.project().tempo_map();
    let beat = |b: i64| map.frame(&num_rational::BigRational::from_integer(b.into()), RATE);
    assert_eq!(cut.len(), BEATS - 8);
    for (k, got) in cut.iter().enumerate() {
        // Every fourth beat is a marker's; the others keep their drift.
        let b = if k < 8 { 4 + k } else { 4 + k };
        if k % 4 != 0 {
            continue;
        }
        assert!((got - beat(b as i64)).abs() <= 2, "{k}: {got} against {}", beat(b as i64));
    }
    // A range delete of the same beats is the same song.
    let mut fresh = Session::open(&write(dir.path()), false).unwrap();
    edit(&mut fresh, json!({"op": "range.delete", "start": 12, "length": 8})).unwrap();
    assert_eq!(get(&fresh, "tracks.song.audio.1")["warp"][0]["beat"], -16);
    same_clicks(&clicks(&fresh, dir.path()), &cut);
}

#[test]
fn markers_are_added_moved_removed_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path());
    let mut s = Session::open(&path, false).unwrap();
    let c = "tracks.song.audio.0";
    let e = edit(&mut s, json!({"op": "audio.warp", "clip": c, "add": {"beat": 8, "seconds": 4.0}})).unwrap_err();
    assert!(e.contains("already: move it"), "{e}");
    // An added marker without seconds pins the second playing there now.
    let reply = edit(&mut s, json!({"op": "audio.warp", "clip": c, "add": {"beat": 6}})).unwrap();
    assert_eq!(reply["markers"], 13);
    let added = clip(&s, 0)["warp"][2].clone();
    assert_eq!(added["beat"], 6);
    let between = live_beat(4) + (live_beat(8) - live_beat(4)) / 2.0;
    assert!((added["seconds"].as_f64().unwrap() - between).abs() < 1e-9, "{added}");
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "move": {"beat": 6, "seconds": between + 0.05}})).unwrap();
    assert!((clip(&s, 0)["warp"][2]["seconds"].as_f64().unwrap() - between - 0.05).abs() < 1e-9);
    // The reply lists the stretches furthest from the file's speed first.
    let furthest = &reply["stretches"]["furthest"];
    assert!(furthest[0]["percent"].as_f64().unwrap().abs() >= furthest[1]["percent"].as_f64().unwrap().abs());
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "remove": 6})).unwrap();
    assert_eq!(clip(&s, 0)["warp"].as_array().unwrap().len(), 12);
    let e = edit(&mut s, json!({"op": "audio.warp", "clip": c, "remove": 5})).unwrap_err();
    assert!(e.contains("no warp marker at beat 5"), "{e}");
    let e = edit(&mut s, json!({"op": "audio.warp", "clip": c, "move": {"beat": 8, "seconds": 99.0}})).unwrap_err();
    assert!(e.contains("must rise"), "{e}");
    // Moving the marker the clip starts on moves where it starts in its file.
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "move": {"beat": 0, "seconds": 0.25}})).unwrap();
    assert_eq!(clip(&s, 0)["source_start_seconds"], 0.25);
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "clear": true})).unwrap();
    assert!(clip(&s, 0).get("warp").is_none_or(|w| w.is_null()));
    assert_eq!(s.project().schema_version(), 1);
    let e = edit(&mut s, json!({"op": "audio.warp", "clip": c, "clear": true})).unwrap_err();
    assert!(e.contains("no warp markers"), "{e}");
}

#[test]
fn a_clip_without_markers_is_given_its_own_playing_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path());
    let mut s = Session::open(&path, false).unwrap();
    let c = "tracks.song.audio.0";
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "clear": true})).unwrap();
    edit(&mut s, json!({"op": "set", "path": "tracks.song.audio.0.source_bpm", "value": 120})).unwrap();
    edit(&mut s, json!({"op": "set", "path": "tracks.song.audio.0.source_end_seconds", "value": 10.5})).unwrap();
    let before = clicks(&s, dir.path());
    // The marker added where it plays already changes nothing it plays; the
    // clip's source_bpm is in the markers at its start and its end.
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "add": {"beat": 8}})).unwrap();
    let warped = clip(&s, 0);
    assert!(warped.get("source_bpm").is_none_or(|b| b.is_null()), "{warped}");
    let beats: Vec<i64> = warped["warp"].as_array().unwrap().iter().map(|m| m["beat"].as_i64().unwrap()).collect();
    assert_eq!(beats, vec![0, 8, 20]);
    same_clicks(&clicks(&s, dir.path()), &before);
    // At a tempo its seconds do not divide into, the end is pinned on a
    // thousandth of a beat, at the second playing there, and still plays the same.
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "clear": true})).unwrap();
    edit(&mut s, json!({"op": "set", "path": "tracks.song.audio.0.source_bpm", "value": 117})).unwrap();
    let before = clicks(&s, dir.path());
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "add": {"beat": 8}})).unwrap();
    let end = clip(&s, 0)["warp"][2]["beat"].clone();
    assert!(end.as_f64().is_some_and(|b| (b * 1000.0 - (b * 1000.0).round()).abs() < 1e-6), "{end}");
    same_clicks(&clicks(&s, dir.path()), &before);
    // A repitched transpose would move its beats.
    edit(&mut s, json!({"op": "audio.warp", "clip": c, "clear": true})).unwrap();
    edit(&mut s, json!({"op": "set", "path": "tracks.song.audio.0.transpose", "value": 2})).unwrap();
    let e = edit(&mut s, json!({"op": "audio.warp", "clip": c, "add": {"beat": 8}})).unwrap_err();
    assert!(e.contains("preserve_pitch"), "{e}");
}

#[test]
fn the_tempo_does_not_follow_a_warped_clip() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path());
    let mut s = Session::open(&path, false).unwrap();
    let e = edit(
        &mut s,
        json!({"op": "tempo.follow", "clip": "tracks.song.audio.0", "pins": [{"seconds": 0.5, "bar": 1}, {"seconds": 2.5, "bar": 2}], "bpm": 120}),
    )
    .unwrap_err();
    assert!(e.contains("daw audio warp --clear"), "{e}");
}
