//! Groups: tracks summed through a chain, gain and pan of their own between
//! the tracks and the master. A group at rest is the sum of its tracks, its
//! latency leaves the mix and the sends aligned, mute and solo reach its
//! tracks, and its preview is its stem.

mod common;

use aaw_engine::program::{compile_scoped, Cache, Program, Scope, StemKind};
use aaw_engine::render::{Frame, Renderer};
use common::{program, write_mix_song};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The mix and stems of the session for blocks of the given sizes, each on
/// the timeline.
fn render(program: &Arc<Program>, sizes: &mut dyn FnMut() -> usize) -> (Vec<Frame>, Vec<Vec<Frame>>) {
    let mut r = Renderer::new(program.clone(), 0, 4096);
    let total = program.total as i64;
    let mut mix = Vec::new();
    let mut stems = vec![Vec::new(); program.stems().len()];
    let mut block = vec![[0.0; 2]; 4096];
    while !r.finished() {
        let n = sizes().min(program.total + program.latency - r.position());
        let heard = r.heard();
        r.render(&mut block[..n], |t, post, at| {
            for (k, f) in post.iter().enumerate() {
                if (0..total).contains(&(at + k as i64)) {
                    stems[t].push(*f);
                }
            }
        });
        for (k, f) in block[..n].iter().enumerate() {
            if (0..total).contains(&(heard + k as i64)) {
                mix.push(*f);
            }
        }
    }
    (mix, stems)
}

fn random_sizes(seed: u64) -> impl FnMut() -> usize {
    let mut s = seed;
    move || {
        s = s.wrapping_mul(2862933555777941757).wrapping_add(3037000493);
        1 + (s >> 33) as usize % 700
    }
}

/// The mix song with the bass and the layer in a group `low`, written with
/// `fields` under the group's id.
fn write_grouped_song(dir: &Path, fields: &str) -> PathBuf {
    let path = write_mix_song(dir);
    let yaml = std::fs::read_to_string(&path).unwrap();
    let yaml = yaml
        .replace("- id: bass\n", "- id: bass\n  group: low\n")
        .replace("- id: layer\n", "- id: layer\n  group: low\n")
        .replace("returns:\n", &format!("groups:\n- id: low\n{fields}returns:\n"));
    std::fs::write(&path, yaml).unwrap();
    path
}

fn close(a: &[Frame], b: &[Frame], tolerance: f64, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: lengths");
    for (f, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x[0] - y[0]).abs() < tolerance && (x[1] - y[1]).abs() < tolerance, "{what}: frame {f}: {x:?} is not {y:?}");
    }
}

fn stem<'a>(program: &Program, stems: &'a [Vec<Frame>], name: &str) -> &'a [Frame] {
    let index = program.stems().iter().position(|(n, _)| *n == name).unwrap_or_else(|| panic!("no stem {name}"));
    &stems[index]
}

#[test]
fn a_group_at_rest_is_its_tracks_summed() {
    let dir = tempfile::tempdir().unwrap();
    let plain = program(&write_mix_song(dir.path()), |_| {});
    let grouped = program(&write_grouped_song(dir.path(), ""), |_| {});
    assert_eq!(
        grouped.stems().iter().map(|(n, k)| (*n, *k)).collect::<Vec<_>>(),
        [("hats", StemKind::Track), ("bass", StemKind::Track), ("layer", StemKind::Track), ("low", StemKind::Group), ("room", StemKind::Return), ("echo", StemKind::Return)]
    );
    assert_eq!(grouped.groups[0].members, ["bass", "layer"]);
    assert_eq!(grouped.groups[0].lead, 0);
    assert_eq!((grouped.track_offset, grouped.latency), (plain.track_offset, plain.latency));
    let (mix, stems) = render(&plain, &mut || 512);
    let (mix_g, stems_g) = render(&grouped, &mut || 512);
    // The sum is the same to rounding: the group adds its tracks first.
    close(&mix, &mix_g, 1e-12, "mix");
    for name in ["hats", "bass", "layer", "room", "echo"] {
        assert_eq!(stem(&plain, &stems, name), stem(&grouped, &stems_g, name), "{name}");
    }
    let (bass, layer) = (stem(&grouped, &stems_g, "bass"), stem(&grouped, &stems_g, "layer"));
    let summed: Vec<Frame> = bass.iter().zip(layer).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect();
    close(stem(&grouped, &stems_g, "low"), &summed, 1e-15, "the group's stem");
    assert!(summed.iter().any(|f| f[0] != 0.0));
}

#[test]
fn a_group_s_gain_and_pan_shape_its_sum() {
    let dir = tempfile::tempdir().unwrap();
    let at_rest = program(&write_grouped_song(dir.path(), ""), |_| {});
    let shaped = program(&write_grouped_song(dir.path(), "  gain_db: -6\n  pan: 1\n"), |_| {});
    let (_, stems) = render(&at_rest, &mut || 512);
    let (_, stems_s) = render(&shaped, &mut || 512);
    let gain = 10f64.powf(-6.0 / 20.0);
    let expected: Vec<Frame> = stem(&at_rest, &stems, "low").iter().map(|f| [0.0, f[1] * gain]).collect();
    close(stem(&shaped, &stems_s, "low"), &expected, 1e-12, "the group's stem");
    // Its tracks' stems are before the group, so they do not change.
    assert_eq!(stem(&at_rest, &stems, "bass"), stem(&shaped, &stems_s, "bass"));
}

#[test]
fn a_group_s_latency_leaves_the_mix_and_the_sends_aligned() {
    let dir = tempfile::tempdir().unwrap();
    let at_rest = program(&write_grouped_song(dir.path(), ""), |_| {});
    // A limiter the signal never reaches is a delay of its look-ahead.
    let limited = program(&write_grouped_song(dir.path(), "  effects: [{type: limiter, ceiling_db: -0.1}]\n"), |_| {});
    assert_eq!(limited.groups[0].lead, 144);
    // The bass limiter's 72, then the group's 144; the hats wait for both.
    assert_eq!((limited.track_offset, limited.latency), (216, 360));
    let aligns: Vec<(usize, usize)> = limited.tracks.iter().map(|t| (t.delay, t.align)).collect();
    assert_eq!(aligns, [(0, 216), (0, 0), (72, 0)]);
    let (mix, stems) = render(&at_rest, &mut || 512);
    let (mix_l, stems_l) = render(&limited, &mut || 512);
    close(&mix, &mix_l, 1e-9, "mix");
    for name in ["hats", "bass", "layer", "low", "room", "echo"] {
        close(stem(&at_rest, &stems, name), stem(&limited, &stems_l, name), 1e-9, name);
    }
    // And the blocks the stream is cut into change nothing.
    let random = render(&limited, &mut random_sizes(5));
    assert_eq!(mix_l, random.0);
    assert_eq!(stems_l, random.1);
}

#[test]
fn mute_and_solo_reach_a_group_s_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_grouped_song(dir.path(), "");
    let silent = |x: &[Frame]| x.iter().all(|f| f[0] == 0.0 && f[1] == 0.0);
    // A muted group silences its tracks and their sends.
    let muted = program(&path, |p| p.groups[0].mute = true);
    let (_, stems) = render(&muted, &mut || 512);
    assert!(silent(stem(&muted, &stems, "low")) && silent(stem(&muted, &stems, "bass")));
    assert!(!silent(stem(&muted, &stems, "hats")));
    let hats_only = program(&path, |p| p.tracks[1].sends.clear());
    let (_, hats_stems) = render(&hats_only, &mut || 512);
    assert_eq!(stem(&muted, &stems, "room"), stem(&hats_only, &hats_stems, "room"), "the bass sends nothing");
    // A soloed group is heard with its tracks; the rest is not.
    let soloed = program(&path, |p| p.groups[0].solo = true);
    let (_, stems) = render(&soloed, &mut || 512);
    assert!(silent(stem(&soloed, &stems, "hats")));
    assert!(!silent(stem(&soloed, &stems, "bass")) && !silent(stem(&soloed, &stems, "low")));
    // A soloed track in a group is heard through its group, alone.
    let bass_solo = program(&path, |p| p.tracks[1].solo = true);
    let (_, stems) = render(&bass_solo, &mut || 512);
    assert!(silent(stem(&bass_solo, &stems, "hats")) && silent(stem(&bass_solo, &stems, "layer")));
    assert_eq!(stem(&bass_solo, &stems, "low"), stem(&bass_solo, &stems, "bass"));
}

#[test]
fn a_group_s_preview_is_its_stem_and_a_track_s_is_before_the_group() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_grouped_song(dir.path(), "  sends: [{to: echo, gain_db: -6}]\n  effects: [{type: limiter, ceiling_db: -0.1}]\n");
    let p = aaw_model::load(&path, true).unwrap();
    let full = program(&path, |_| {});
    let (_, stems) = render(&full, &mut || 512);
    for name in ["low", "bass", "echo"] {
        let scoped = Arc::new(compile_scoped(&p, dir.path(), &mut Cache::default(), Scope::Channel(name)).unwrap());
        assert_eq!(scoped.stems().len(), 1, "{name}");
        let (_, preview) = render(&scoped, &mut || 512);
        close(&preview[0], stem(&full, &stems, name), 1e-12, name);
    }
    assert!(stem(&full, &stems, "echo").iter().any(|f| f[0] != 0.0));
}

#[test]
fn stems_of_the_ungrouped_tracks_the_groups_and_the_returns_sum_to_the_mix() {
    let dir = tempfile::tempdir().unwrap();
    let p = program(&write_grouped_song(dir.path(), "  effects: [{type: limiter, ceiling_db: -0.1}]\n"), |p| p.master.effects.clear());
    let (mix, stems) = render(&p, &mut || 1000);
    let summed: Vec<&str> = p.stems().iter().filter(|(n, k)| *k != StemKind::Track || !["bass", "layer"].contains(n)).map(|(n, _)| *n).collect();
    assert_eq!(summed, ["hats", "low", "room", "echo"]);
    for (f, m) in mix.iter().enumerate() {
        let env = p.envelope(f);
        let sum: f64 = summed.iter().map(|n| stem(&p, &stems, n)[f][0]).sum();
        assert!((sum * env - m[0]).abs() < 1e-9, "frame {f}: {} is not {}", sum * env, m[0]);
    }
}

/// The mix song with the hats in a group `top`, the bass and the layer in a
/// group `low`, and both groups in a group `all`, written with `low_fields`
/// and `all_fields` under those groups' ids.
fn write_nested_song(dir: &Path, low_fields: &str, all_fields: &str) -> PathBuf {
    let path = write_mix_song(dir);
    let yaml = std::fs::read_to_string(&path).unwrap();
    let yaml = yaml
        .replace("- id: hats\n", "- id: hats\n  group: top\n")
        .replace("- id: bass\n", "- id: bass\n  group: low\n")
        .replace("- id: layer\n", "- id: layer\n  group: low\n")
        .replace(
            "returns:\n",
            &format!("groups:\n- id: all\n{all_fields}- id: top\n  group: all\n- id: low\n  group: all\n{low_fields}returns:\n"),
        );
    std::fs::write(&path, yaml).unwrap();
    path
}

#[test]
fn a_group_of_groups_at_rest_is_their_sum_and_comes_after_them() {
    let dir = tempfile::tempdir().unwrap();
    let plain = program(&write_mix_song(dir.path()), |_| {});
    let nested = program(&write_nested_song(dir.path(), "", ""), |_| {});
    // The groups in a group come before it, whatever the document's order.
    assert_eq!(
        nested.stems().iter().map(|(n, k)| (*n, *k)).collect::<Vec<_>>(),
        [("hats", StemKind::Track), ("bass", StemKind::Track), ("layer", StemKind::Track), ("top", StemKind::Group), ("low", StemKind::Group), ("all", StemKind::Group), ("room", StemKind::Return), ("echo", StemKind::Return)]
    );
    let all = &nested.groups[2];
    assert_eq!((all.members.len(), all.groups.as_slice(), all.group), (0, &["top".to_string(), "low".to_string()][..], None));
    assert_eq!((nested.groups[0].group, nested.groups[1].group), (Some(2), Some(2)));
    assert!(nested.groups.iter().all(|g| g.lead == 0));
    assert_eq!((nested.track_offset, nested.latency), (plain.track_offset, plain.latency));
    let (mix, stems) = render(&plain, &mut || 512);
    let (mix_n, stems_n) = render(&nested, &mut || 512);
    close(&mix, &mix_n, 1e-12, "mix");
    for name in ["hats", "bass", "layer", "room", "echo"] {
        assert_eq!(stem(&plain, &stems, name), stem(&nested, &stems_n, name), "{name}");
    }
    let (top, low) = (stem(&nested, &stems_n, "top"), stem(&nested, &stems_n, "low"));
    let summed: Vec<Frame> = top.iter().zip(low).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect();
    close(stem(&nested, &stems_n, "all"), &summed, 1e-15, "the outer group's stem");
    assert!(top.iter().any(|f| f[0] != 0.0) && low.iter().any(|f| f[0] != 0.0));
}

#[test]
fn latency_down_two_levels_leaves_the_mix_and_the_sends_aligned() {
    let dir = tempfile::tempdir().unwrap();
    let at_rest = program(&write_nested_song(dir.path(), "", ""), |_| {});
    let limiter = "  effects: [{type: limiter, ceiling_db: -0.1}]\n";
    let limited = program(&write_nested_song(dir.path(), limiter, limiter), |_| {});
    // The inner group's lead is its own look-ahead over its group's.
    let leads: Vec<(&str, usize)> = limited.groups.iter().map(|g| (g.id.as_str(), g.lead)).collect();
    assert_eq!(leads, [("top", 144), ("low", 288), ("all", 144)]);
    // The bass limiter's 72, then low's 144, then all's 144.
    assert_eq!((limited.track_offset, limited.latency), (360, 504));
    let (mix, stems) = render(&at_rest, &mut || 512);
    let (mix_l, stems_l) = render(&limited, &mut || 512);
    close(&mix, &mix_l, 1e-9, "mix");
    for name in ["hats", "bass", "layer", "top", "low", "all", "room", "echo"] {
        close(stem(&at_rest, &stems, name), stem(&limited, &stems_l, name), 1e-9, name);
    }
    let random = render(&limited, &mut random_sizes(9));
    assert_eq!(mix_l, random.0);
    assert_eq!(stems_l, random.1);
}

#[test]
fn mute_and_solo_reach_down_the_tree() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_nested_song(dir.path(), "", "");
    let silent = |x: &[Frame]| x.iter().all(|f| f[0] == 0.0 && f[1] == 0.0);
    let heard = |p: &Program, stems: &[Vec<Frame>]| -> Vec<String> { p.stems().iter().map(|(n, _)| *n).filter(|n| !silent(stem(p, stems, n))).map(str::to_string).collect() };
    // A muted outer group silences everything under it and their sends.
    let muted = program(&path, |p| p.groups[0].mute = true);
    let (_, stems) = render(&muted, &mut || 512);
    assert!(heard(&muted, &stems).is_empty());
    // A soloed outer group is heard with everything under it.
    let outer = program(&path, |p| p.groups[0].solo = true);
    let (_, stems) = render(&outer, &mut || 512);
    assert_eq!(heard(&outer, &stems), ["hats", "bass", "layer", "top", "low", "all", "room", "echo"]);
    // A soloed inner group is heard with its tracks, through its group.
    let inner = program(&path, |p| p.groups[2].solo = true);
    let (_, stems) = render(&inner, &mut || 512);
    assert_eq!(heard(&inner, &stems), ["bass", "layer", "low", "all", "room"]);
    // A soloed track is heard through both groups, alone.
    let bass = program(&path, |p| p.tracks[1].solo = true);
    let (_, stems) = render(&bass, &mut || 512);
    assert_eq!(heard(&bass, &stems), ["bass", "low", "all", "room"]);
    assert_eq!(stem(&bass, &stems, "all"), stem(&bass, &stems, "bass"));
    // A mute over a solo wins.
    let both = program(&path, |p| {
        p.groups[0].mute = true;
        p.tracks[1].solo = true;
    });
    let (_, stems) = render(&both, &mut || 512);
    assert!(heard(&both, &stems).is_empty());
}

#[test]
fn a_nested_group_s_preview_is_its_stem_and_the_outermost_stems_sum_to_the_mix() {
    let dir = tempfile::tempdir().unwrap();
    let limiter = "  effects: [{type: limiter, ceiling_db: -0.1}]\n";
    let path = write_nested_song(dir.path(), &format!("  sends: [{{to: echo, gain_db: -6}}]\n{limiter}"), limiter);
    let p = aaw_model::load(&path, true).unwrap();
    let full = program(&path, |_| {});
    let (_, stems) = render(&full, &mut || 512);
    for name in ["all", "low", "top", "bass", "echo"] {
        let scoped = Arc::new(compile_scoped(&p, dir.path(), &mut Cache::default(), Scope::Channel(name)).unwrap());
        assert_eq!(scoped.stems().len(), 1, "{name}");
        let (_, preview) = render(&scoped, &mut || 512);
        close(&preview[0], stem(&full, &stems, name), 1e-12, name);
    }
    // The outermost group, the returns and nothing else sum to the mix
    // without master effects.
    let p = program(&path, |p| p.master.effects.clear());
    let (mix, stems) = render(&p, &mut || 1000);
    for (f, m) in mix.iter().enumerate() {
        let env = p.envelope(f);
        let sum: f64 = ["all", "room", "echo"].iter().map(|n| stem(&p, &stems, n)[f][0]).sum();
        assert!((sum * env - m[0]).abs() < 1e-9, "frame {f}: {} is not {}", sum * env, m[0]);
    }
}

/// `yaml` with the return `id` put in `group`.
fn return_in(yaml_path: &Path, id: &str, group: &str) {
    let yaml = std::fs::read_to_string(yaml_path).unwrap();
    let yaml = yaml.replace(&format!("- id: {id}\n"), &format!("- id: {id}\n  group: {group}\n"));
    std::fs::write(yaml_path, yaml).unwrap();
}

#[test]
fn a_return_in_a_group_at_rest_is_summed_into_it() {
    let dir = tempfile::tempdir().unwrap();
    let plain = program(&write_grouped_song(dir.path(), ""), |_| {});
    let path = write_grouped_song(dir.path(), "");
    return_in(&path, "room", "low");
    let inside = program(&path, |_| {});
    // The room runs before the group it is in; the stems keep their places.
    assert_eq!(inside.stems(), plain.stems());
    assert_eq!(inside.returns[0].group, Some(0));
    assert_eq!(inside.stages, [aaw_engine::program::Stage::Return(0), aaw_engine::program::Stage::Group(0)]);
    assert_eq!((inside.track_offset, inside.latency), (plain.track_offset, plain.latency));
    let (mix, stems) = render(&plain, &mut || 512);
    let (mix_i, stems_i) = render(&inside, &mut || 512);
    close(&mix, &mix_i, 1e-12, "mix");
    for name in ["hats", "bass", "layer", "room", "echo"] {
        close(stem(&plain, &stems, name), stem(&inside, &stems_i, name), 1e-12, name);
    }
    // The group's stem now holds the room.
    let with_room: Vec<Frame> = stem(&plain, &stems, "low").iter().zip(stem(&plain, &stems, "room")).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect();
    close(stem(&inside, &stems_i, "low"), &with_room, 1e-12, "the group's stem");
    // So the group's fader turns the room down with its tracks.
    let path_quiet = write_grouped_song(dir.path(), "  gain_db: -6\n");
    return_in(&path_quiet, "room", "low");
    let quiet = program(&path_quiet, |_| {});
    let (_, stems_q) = render(&quiet, &mut || 512);
    let gain = 10f64.powf(-6.0 / 20.0);
    let expected: Vec<Frame> = with_room.iter().map(|f| [f[0] * gain, f[1] * gain]).collect();
    close(stem(&quiet, &stems_q, "low"), &expected, 1e-12, "the group turned down");
}

#[test]
fn latency_around_a_return_in_a_group_leaves_the_mix_and_the_sends_aligned() {
    let dir = tempfile::tempdir().unwrap();
    let limiter = "  effects: [{type: limiter, ceiling_db: -0.1}]\n";
    // The room in low, which has a look-ahead; the top group sends to it,
    // so the top and the hats in it run early for it.
    let write = |low: &str| {
        let path = write_nested_song(dir.path(), low, "");
        let yaml = std::fs::read_to_string(&path).unwrap();
        let yaml = yaml.replace("- id: top\n  group: all\n", "- id: top\n  group: all\n  sends: [{to: room, gain_db: -12}]\n");
        std::fs::write(&path, yaml).unwrap();
        return_in(&path, "room", "low");
        path
    };
    let at_rest = program(&write(""), |_| {});
    let limited = program(&write(limiter), |_| {});
    let leads: Vec<(&str, usize, usize)> = limited.groups.iter().map(|g| (g.id.as_str(), g.lead, g.reach)).collect();
    assert_eq!(leads, [("top", 144, 144), ("low", 144, 0), ("all", 0, 0)]);
    assert_eq!((limited.returns[0].id.as_str(), limited.returns[0].lead), ("room", 144));
    // The hats reach the room through the top; the bass and the layer
    // reach it and the low group together.
    let reaches: Vec<(&str, usize)> = limited.tracks.iter().map(|t| (t.id.as_str(), t.reach)).collect();
    assert_eq!(reaches, [("hats", 144), ("bass", 144), ("layer", 144)]);
    let (mix, stems) = render(&at_rest, &mut || 512);
    let (mix_l, stems_l) = render(&limited, &mut || 512);
    close(&mix, &mix_l, 1e-9, "mix");
    for name in ["hats", "bass", "layer", "top", "low", "all", "room", "echo"] {
        close(stem(&at_rest, &stems, name), stem(&limited, &stems_l, name), 1e-9, name);
    }
    let random = render(&limited, &mut random_sizes(11));
    assert_eq!(mix_l, random.0);
    assert_eq!(stems_l, random.1);
}

#[test]
fn a_return_in_a_group_is_muted_with_it_and_heard_through_a_solo() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_grouped_song(dir.path(), "");
    return_in(&path, "room", "low");
    let silent = |x: &[Frame]| x.iter().all(|f| f[0] == 0.0 && f[1] == 0.0);
    let muted = program(&path, |p| p.groups[0].mute = true);
    let (_, stems) = render(&muted, &mut || 512);
    assert!(silent(stem(&muted, &stems, "low")) && silent(stem(&muted, &stems, "room")));
    assert!(!silent(stem(&muted, &stems, "echo")));
    // A soloed track outside the group keeps its reverb: the group holding
    // the room is not solo-muted, though its tracks are.
    let hats_solo = program(&path, |p| p.tracks[0].solo = true);
    let (_, stems) = render(&hats_solo, &mut || 512);
    assert!(silent(stem(&hats_solo, &stems, "bass")) && silent(stem(&hats_solo, &stems, "layer")));
    assert!(!silent(stem(&hats_solo, &stems, "room")));
    close(stem(&hats_solo, &stems, "low"), stem(&hats_solo, &stems, "room"), 1e-15, "the group is its room");
}

#[test]
fn a_group_s_preview_takes_the_returns_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_grouped_song(dir.path(), "  effects: [{type: limiter, ceiling_db: -0.1}]\n");
    return_in(&path, "room", "low");
    let p = aaw_model::load(&path, true).unwrap();
    let full = program(&path, |_| {});
    let (_, stems) = render(&full, &mut || 512);
    for name in ["low", "room"] {
        let scoped = Arc::new(compile_scoped(&p, dir.path(), &mut Cache::default(), Scope::Channel(name)).unwrap());
        let (_, preview) = render(&scoped, &mut || 512);
        let index = scoped.stems().iter().position(|(n, _)| *n == name).unwrap();
        close(&preview[index], stem(&full, &stems, name), 1e-12, name);
    }
    // Without master effects, the hats, the group and the echo sum to the
    // mix: the room is in the group's stem.
    let p = program(&path, |p| p.master.effects.clear());
    let (mix, stems) = render(&p, &mut || 1000);
    for (f, m) in mix.iter().enumerate() {
        let sum: f64 = ["hats", "low", "echo"].iter().map(|n| stem(&p, &stems, n)[f][0]).sum();
        assert!((sum * p.envelope(f) - m[0]).abs() < 1e-9, "frame {f}");
    }
}

#[test]
fn a_return_cannot_take_back_its_own_sound() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_nested_song(dir.path(), "  sends: [{to: room, gain_db: -6}]\n", "");
    // In the group that sends to it.
    return_in(&path, "room", "low");
    let e = aaw_model::load(&path, true).unwrap_err().to_string();
    assert!(e.contains("room: its sound would come back to it: room is in low, low sends to room"), "{e}");
    // In a group around the one that sends to it.
    let yaml = std::fs::read_to_string(&path).unwrap().replace("- id: room\n  group: low\n", "- id: room\n  group: all\n");
    std::fs::write(&path, yaml).unwrap();
    assert!(aaw_model::load(&path, true).is_ok(), "low is in all, and all does not send to room");
    let yaml = std::fs::read_to_string(&path).unwrap().replace("- id: all\n", "- id: all\n  sends: [{to: room, gain_db: -6}]\n");
    std::fs::write(&path, yaml).unwrap();
    let e = aaw_model::load(&path, true).unwrap_err().to_string();
    assert!(e.contains("room: its sound would come back to it: room is in all, all sends to room"), "{e}");
    // And a group that is not there.
    let yaml = std::fs::read_to_string(&path).unwrap().replace("- id: room\n  group: all\n", "- id: room\n  group: nowhere\n");
    std::fs::write(&path, yaml).unwrap();
    assert!(aaw_model::load(&path, true).unwrap_err().to_string().contains("room: unknown group nowhere"));
}
