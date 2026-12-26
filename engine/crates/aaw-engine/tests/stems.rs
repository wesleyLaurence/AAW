//! The stems `daw align` reads: rendered in memory with every mute and solo
//! left out, a track's, a group's and a Sampler pad's.

mod common;

use aaw_engine::offline::stems;
use common::write_sample;

#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[test]
fn a_stem_is_rendered_with_every_mute_and_solo_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let hit: Vec<[f32; 2]> = (0..4800).map(|i| [(0.5 * (1.0 - i as f64 / 4800.0)) as f32; 2]).collect();
    write_sample(dir.path(), "hit.wav", hit, 48000);
    // The kick pad soloed and the snare muted on a muted drum track, and
    // another track soloed: each would silence some of it as it plays.
    let yaml = r#"
session: {tempo: 120, length_beats: 4, sample_rate: 48000, master_gain_db: 0, end_fade_ms: 0}
samples:
  hit: {path: hit.wav}
tracks:
- id: drums
  type: midi
  mute: true
  instrument: {sampler: {drum_rack: true, pads: {kick: {sample: hit, solo: true}, snare: {sample: hit, mute: true}}, map: [{notes: 36, pad: kick}, {notes: 38, pad: snare}]}}
  clips: [{id: beat, length_beats: 4, notes: [{pitch: 36, duration: 1}, {pitch: 38, at: 2, duration: 1}]}]
- id: other
  type: midi
  solo: true
"#;
    let path = dir.path().join("song.yaml");
    std::fs::write(&path, yaml).unwrap();
    let (rate, out) = stems(&path, &["drums"], None, Default::default()).unwrap();
    assert_eq!(rate, 48000);
    let energy = |from: usize, to: usize| out[0][from..to].iter().map(|f| f[0] * f[0]).sum::<f64>();
    // The kick on beat 0 and the snare on beat 2, half a second apart.
    assert!(energy(0, 4800) > 100.0, "{}", energy(0, 4800));
    assert!(energy(48000, 52800) > 100.0, "{}", energy(48000, 52800));
}
