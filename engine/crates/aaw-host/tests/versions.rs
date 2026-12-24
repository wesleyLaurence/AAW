//! Named versions through a session: the song saved under a name in
//! `versions/`, listed, and restored as one edit that undo takes back, with
//! the song as it was kept first and a frozen file checked.

mod common;

use aaw_host::command::Origin;
use aaw_host::session::Session;
use common::{edit, get, write_song};
use serde_json::{json, Value as Json};

fn open() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = write_song(dir.path());
    let s = Session::open(&path, true).unwrap();
    (dir, s)
}

fn names(s: &Session) -> Vec<(String, bool)> {
    s.versions()["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["name"].as_str().unwrap().to_string(), v["current"].as_bool().unwrap()))
        .collect()
}

fn n(name: &str, current: bool) -> (String, bool) {
    (name.to_string(), current)
}

#[test]
fn a_version_is_saved_and_restored_as_one_edit() {
    let (dir, mut s) = open();
    assert_eq!(names(&s), []);
    let saved = s.save_version(" Mix 1 ", false, None, None).unwrap();
    assert_eq!(saved["name"], "Mix 1");
    assert_eq!(saved["project_sha256"], json!(s.doc().sha));
    assert_eq!(saved["current"], true);
    assert!(dir.path().join("versions/Mix 1.yaml").is_file());
    assert!(dir.path().join("versions/Mix 1.json").is_file());
    // The file is the song as `save` writes it.
    let text = std::fs::read_to_string(dir.path().join("versions/Mix 1.yaml")).unwrap();
    assert_eq!(text, *s.doc().yaml);

    // A name is kept unless replaced, and is a file's name.
    let e = s.save_version("Mix 1", false, None, None).unwrap_err();
    assert!(e.contains("pass --replace"), "{e}");
    for bad in ["", "  ", "a/b", ".hidden", "x:y"] {
        assert!(s.save_version(bad, false, None, None).is_err(), "{bad:?}");
    }

    edit(&mut s, json!({"op": "set", "path": "tracks.bass.gain_db", "value": -9})).unwrap();
    assert_eq!(names(&s), [n("Mix 1", false)]);
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(r["label"], "Restore version Mix 1");
    assert_eq!(r["changed"], true);
    assert_eq!(r["version"], "Mix 1");
    // The song as it was is no version, so it is kept first.
    assert_eq!(r["saved_before"], "Before Mix 1");
    assert_eq!(get(&s, "tracks.bass.gain_db"), json!(0.0));
    assert_eq!(names(&s), [n("Mix 1", true), n("Before Mix 1", false)]);

    // Undo takes the restore back, and the kept version holds the same song.
    s.undo(Origin::Agent, false).unwrap();
    assert_eq!(get(&s, "tracks.bass.gain_db"), json!(-9.0));
    assert_eq!(names(&s), [n("Mix 1", false), n("Before Mix 1", true)]);
    // Restoring from a song that is a version keeps nothing more.
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(r.get("saved_before"), None);
    assert_eq!(names(&s).len(), 2);
    // Nor does restoring the version the song already is, which changes nothing.
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(r["changed"], false);
    assert_eq!(names(&s).len(), 2);

    // A second "Before" gets a number.
    edit(&mut s, json!({"op": "set", "path": "tracks.bass.gain_db", "value": -2})).unwrap();
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(r["saved_before"], "Before Mix 1 2");

    // A replaced version holds the song as it is now.
    edit(&mut s, json!({"op": "set", "path": "tracks.bass.gain_db", "value": -4})).unwrap();
    s.save_version("Mix 1", true, None, None).unwrap();
    edit(&mut s, json!({"op": "set", "path": "tracks.bass.gain_db", "value": 0})).unwrap();
    edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(get(&s, "tracks.bass.gain_db"), json!(-4.0));
}

#[test]
fn a_version_comes_back_exactly_as_it_was_saved() {
    // A song written by hand, its length not the one an edit would fit it to.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.yaml");
    std::fs::write(&path, "session: {length_beats: 16}\n").unwrap();
    let mut s = Session::open(&path, true).unwrap();
    s.save_version("Mix 1", false, None, None).unwrap();
    edit(&mut s, json!({"op": "track.add", "type": "audio", "id": "keys"})).unwrap();
    edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(get(&s, "session.length_beats"), json!(16));
    assert_eq!(names(&s), [n("Mix 1", true), n("Before Mix 1", false)]);
}

#[test]
fn an_unknown_version_is_refused_with_the_names() {
    let (_d, mut s) = open();
    let e = edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap_err();
    assert!(e.contains("No versions are saved"), "{e}");
    s.save_version("Mix 1", false, None, None).unwrap();
    s.save_version("Notes 1", false, None, None).unwrap();
    let e = edit(&mut s, json!({"op": "version.restore", "name": "mix 1"})).unwrap_err();
    assert!(e.contains("did you mean \"Mix 1\"?"), "{e}");
    assert!(e.contains("\"Mix 1\", \"Notes 1\""), "{e}");
    // A restore is the whole song, so no batch holds one.
    let e = edit(&mut s, json!({"op": "batch", "commands": [{"op": "version.restore", "name": "Mix 1"}]})).unwrap_err();
    assert!(e.contains("cannot be batched"), "{e}");
}

#[test]
fn a_version_from_a_render_keeps_its_id_and_the_export() {
    let (dir, mut s) = open();
    // A render's folder: the song it rendered and its report.
    let render = dir.path().join("renders/abc");
    std::fs::create_dir_all(&render).unwrap();
    std::fs::write(render.join("song.snapshot.yaml"), s.doc().yaml.as_str()).unwrap();
    std::fs::write(render.join("report.json"), json!({"render_id": "abc"}).to_string()).unwrap();
    let file = dir.path().join("exports/Notes 1.wav");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"RIFF").unwrap();
    let sha = s.doc().sha.clone();

    // The song has changed since the render; the version is the render's.
    edit(&mut s, json!({"op": "set", "path": "tracks.bass.gain_db", "value": -9})).unwrap();
    let saved = s.save_version("Notes 1", false, Some(&render), Some(&file)).unwrap();
    assert_eq!(saved["render_id"], "abc");
    assert_eq!(saved["project_sha256"], json!(sha));
    assert_eq!(saved["current"], false);
    assert_eq!(saved["export"], json!({"file": "Notes 1.wav", "sha256": aaw_model::digest(&file).unwrap()}));
    let listed: Json = s.versions()["versions"][0].clone();
    assert_eq!(listed["export"]["file"], "Notes 1.wav");
    edit(&mut s, json!({"op": "version.restore", "name": "Notes 1"})).unwrap();
    assert_eq!(get(&s, "tracks.bass.gain_db"), json!(0.0));
    assert_eq!(s.doc().sha, sha);

    let e = s.save_version("Other", false, Some(&dir.path().join("renders/none")), None).unwrap_err();
    assert!(e.starts_with("Not a render"), "{e}");
}

#[test]
fn a_frozen_track_comes_back_frozen_only_to_its_own_file() {
    let (dir, mut s) = open();
    edit(&mut s, json!({"op": "track.freeze", "track": "bass"})).unwrap();
    s.save_version("Frozen", false, None, None).unwrap();
    let record: Json = serde_json::from_str(&std::fs::read_to_string(dir.path().join("versions/Frozen.json")).unwrap()).unwrap();
    assert_eq!(record["frozen"]["bass"], json!(aaw_model::digest(&dir.path().join("frozen/bass.wav")).unwrap()));

    // Unfrozen and the tempo changed: the file is still the version's, so
    // the track comes back frozen at the version's tempo.
    edit(&mut s, json!({"op": "track.unfreeze", "track": "bass"})).unwrap();
    edit(&mut s, json!({"op": "set", "path": "session.tempo", "value": 100})).unwrap();
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Frozen"})).unwrap();
    assert_eq!(r.get("also"), None);
    assert_eq!(get(&s, "tracks.bass.frozen"), json!({"path": "frozen/bass.wav"}));
    assert_eq!(get(&s, "session.tempo"), json!(120.0));

    // Frozen again after a change: the file is another, so the track comes
    // back unfrozen, playing what the version's file was made of.
    edit(&mut s, json!({"op": "track.unfreeze", "track": "bass"})).unwrap();
    edit(&mut s, json!({"op": "set", "path": "session.tempo", "value": 100})).unwrap();
    edit(&mut s, json!({"op": "track.freeze", "track": "bass"})).unwrap();
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Frozen"})).unwrap();
    let also = r["also"].as_array().unwrap();
    assert!(also[0].as_str().unwrap().starts_with("bass is restored unfrozen"), "{also:?}");
    assert_eq!(get(&s, "tracks.bass.frozen"), json!(null));
    assert_eq!(get(&s, "session.tempo"), json!(120.0));
}

#[test]
fn a_long_name_is_restored_with_its_before_cut_short() {
    let (_d, mut s) = open();
    let long = "x".repeat(aaw_host::versions::MAX_NAME);
    s.save_version(&long, false, None, None).unwrap();
    for gain in [-3, -5] {
        // Each time a song no version holds, so each is kept.
        edit(&mut s, json!({"op": "set", "path": "tracks.bass.gain_db", "value": gain})).unwrap();
        let r = edit(&mut s, json!({"op": "version.restore", "name": long})).unwrap();
        let before = r["saved_before"].as_str().unwrap();
        assert!(before.starts_with("Before xxx") && before.chars().count() <= aaw_host::versions::MAX_NAME, "{before}");
    }
    let names: Vec<String> = names(&s).into_iter().map(|(n, _)| n).collect();
    assert!(names.iter().any(|n| n.ends_with(" 2")), "{names:?}");
}

#[test]
fn a_frozen_file_that_is_missing_saves_and_restores_unfrozen() {
    let (dir, mut s) = open();
    edit(&mut s, json!({"op": "track.freeze", "track": "bass"})).unwrap();
    std::fs::remove_dir_all(dir.path().join("frozen")).unwrap();
    s.save_version("Mix 1", false, None, None).unwrap();
    edit(&mut s, json!({"op": "set", "path": "tracks.drums.gain_db", "value": -3})).unwrap();
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Mix 1"})).unwrap();
    assert_eq!(r["saved_before"], "Before Mix 1");
    assert!(r["also"][0].as_str().unwrap().starts_with("bass is restored unfrozen"), "{r}");
    assert_eq!(get(&s, "tracks.bass.frozen"), json!(null));
}

#[test]
fn a_version_from_a_render_holds_the_frozen_file_the_render_played() {
    let (dir, mut s) = open();
    edit(&mut s, json!({"op": "track.freeze", "track": "bass"})).unwrap();
    s.save().unwrap();
    let render = dir.path().join("renders/first");
    let opts = aaw_engine::offline::RenderOptions {
        output: Some(render.clone()),
        ..Default::default()
    };
    aaw_engine::offline::render(s.path(), &opts).unwrap();
    let report: Json = serde_json::from_str(&std::fs::read_to_string(render.join("report.json")).unwrap()).unwrap();
    let played = aaw_model::digest(&dir.path().join("frozen/bass.wav")).unwrap();
    assert_eq!(report["frozen_sha256"], json!({"bass": played}));

    // Frozen again after a change: the file is another than the render played.
    edit(&mut s, json!({"op": "track.unfreeze", "track": "bass"})).unwrap();
    edit(&mut s, json!({"op": "effect.add", "owner": "tracks.bass", "type": "utility", "gain_db": -6})).unwrap();
    edit(&mut s, json!({"op": "track.freeze", "track": "bass"})).unwrap();
    s.save_version("First", false, Some(&render), None).unwrap();
    let r = edit(&mut s, json!({"op": "version.restore", "name": "First"})).unwrap();
    assert!(r["also"][0].as_str().unwrap().starts_with("bass is restored unfrozen"), "{r}");

    // A render whose report does not say, from before it did: unfrozen too.
    let mut old = report.clone();
    old.as_object_mut().unwrap().remove("frozen_sha256");
    std::fs::write(render.join("report.json"), old.to_string()).unwrap();
    edit(&mut s, json!({"op": "track.freeze", "track": "bass"})).unwrap();
    s.save_version("Old", false, Some(&render), None).unwrap();
    let r = edit(&mut s, json!({"op": "version.restore", "name": "Old"})).unwrap();
    assert_eq!(get(&s, "tracks.bass.frozen"), json!(null), "{r}");
}
