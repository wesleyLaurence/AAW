//! `daw families`, which `daw export --stems` runs: the song rendered without
//! its master chain, and once for each family with every track outside it
//! muted, so each family's stem has its share of the returns and the groups
//! it plays through, and the stems sum to that mix where nothing they share
//! is a compressor or another effect whose output is not the sum of what it
//! is given.

use crate::{files, Song};
use aaw_engine::program::track_silent;
use aaw_model::{Project, Track};
use serde_json::{json, Value as Json};
use std::path::Path;

/// A family: a group, with every track under it, or a track alone.
struct Family {
    id: String,
    kind: &'static str,
    tracks: Vec<String>,
}

/// The song as the stems are of: the person's, mute and solo as they are,
/// without the master's chain or the lanes that move it.
fn unmastered(p: &Project) -> Project {
    let mut p = p.clone();
    p.master.effects.clear();
    p.master.automation.retain(|l| !l.param.starts_with("effects."));
    p
}

/// The families named, by ID or name, or each group at the top of the song
/// and each track in no group.
fn families(p: &Project, named: &[String]) -> Result<Vec<Family>, String> {
    let of_group = |id: &str| Family {
        id: id.to_string(),
        kind: "group",
        tracks: p.tracks_under(id).iter().map(|t| t.id.clone()).collect(),
    };
    let of_track = |t: &Track| Family { id: t.id.clone(), kind: "track", tracks: vec![t.id.clone()] };
    if named.is_empty() {
        let groups = p.groups.iter().filter(|g| g.group.is_none()).map(|g| of_group(&g.id));
        return Ok(groups.chain(p.tracks.iter().filter(|t| t.group.is_none()).map(of_track)).collect());
    }
    let mut out: Vec<Family> = Vec::new();
    for name in named {
        let name = name.trim();
        let id = p.find_row(name)?.ok_or_else(|| format!("Unknown track or group: {name}"))?;
        let family = if p.group(id).is_some() {
            of_group(id)
        } else if let Some(t) = p.tracks.iter().find(|t| t.id == id) {
            of_track(t)
        } else {
            return Err(format!(
                "{id} is a return: its share of each family is in that family's stem, so it is not a stem of its own"
            ));
        };
        if out.iter().any(|f| f.id == family.id) {
            return Err(format!("{id} is named twice"));
        }
        for other in &out {
            if let Some(t) = family.tracks.iter().find(|t| other.tracks.contains(t)) {
                return Err(format!("{t} is in both {} and {}: a track is in one stem", other.id, family.id));
            }
        }
        out.push(family);
    }
    Ok(out)
}

/// The groups and returns more than one family plays through, with the
/// effects in their chains: where the stems' sum can part from the mix.
fn shared(p: &Project, families: &[Family], heard: &[&str]) -> Vec<Json> {
    let family_of = |t: &str| families.iter().position(|f| f.tracks.iter().any(|x| x == t));
    let of_tracks = |tracks: &mut dyn Iterator<Item = &str>| {
        let mut f: Vec<usize> = tracks.filter(|t| heard.contains(t)).filter_map(family_of).collect();
        f.sort_unstable();
        f.dedup();
        f
    };
    let effects = |chain: &[aaw_model::Effect]| -> Vec<&str> { chain.iter().filter(|e| !e.bypass()).map(|e| e.kind()).collect() };
    let mut out = Vec::new();
    let mut push = |row: String, fed: Vec<usize>, chain: Vec<&str>| {
        if fed.len() > 1 && !chain.is_empty() {
            out.push(json!({"row": row, "families": fed.iter().map(|&i| &families[i].id).collect::<Vec<_>>(), "effects": chain}));
        }
    };
    for g in &p.groups {
        // A group is fed by the tracks under it, and by what sends to the
        // returns in it.
        let mut fed: Vec<&str> = p.tracks_under(&g.id).iter().map(|t| t.id.as_str()).collect();
        for r in p.returns_under(&g.id) {
            fed.extend(senders(p, &r.id));
        }
        push(format!("groups.{}", g.id), of_tracks(&mut fed.into_iter()), effects(&g.effects));
    }
    for r in &p.returns {
        push(format!("returns.{}", r.id), of_tracks(&mut senders(p, &r.id).into_iter()), effects(&r.effects));
    }
    out
}

/// The tracks whose sound reaches a return: those that send to it, and
/// those under a group that does.
fn senders<'a>(p: &'a Project, to: &str) -> Vec<&'a str> {
    let mut out: Vec<&str> = p.tracks.iter().filter(|t| t.sends.iter().any(|s| s.to == to)).map(|t| t.id.as_str()).collect();
    for g in p.groups.iter().filter(|g| g.sends.iter().any(|s| s.to == to)) {
        out.extend(p.tracks_under(&g.id).iter().map(|t| t.id.as_str()));
    }
    out
}

pub fn run(project: &Song, named: &[String], output: &Path) -> Result<Json, String> {
    let path = files(project);
    let directory = path.parent().unwrap_or(Path::new("."));
    let p: Project = aaw_model::load(&path, true).map_err(|e| e.to_string())?;
    let found = families(&p, named)?;
    if found.is_empty() {
        return Err("The song has no tracks to make stems of".into());
    }
    let heard: Vec<&str> = p.tracks.iter().filter(|t| !track_silent(&p, t)).map(|t| t.id.as_str()).collect();
    let left_out: Vec<&str> = heard.iter().copied().filter(|t| !found.iter().any(|f| f.tracks.iter().any(|x| x == t))).collect();
    let base = unmastered(&p);
    std::fs::create_dir_all(output).map_err(|e| format!("{}: {e}", output.display()))?;
    let rate = p.session.sample_rate;
    let write = |name: &str, song: &Project| -> Result<String, String> {
        // Each song's own devices' caches: a device on a group the family
        // plays through is given the family alone.
        let settled = aaw_host::devices::settle(song, directory, true)?;
        let mix = aaw_engine::offline::mix_of(song, directory, settled.caches)?;
        if !mix.iter().all(|f| f[0].is_finite() && f[1].is_finite()) {
            return Err(format!("The {name} has samples that are not numbers"));
        }
        let frames: Vec<[f32; 2]> = mix.iter().map(|f| [f[0] as f32, f[1] as f32]).collect();
        let file = output.join(format!("{name}.wav"));
        aaw_engine::wav::write_atomic(&file, &aaw_engine::wav::float_wav_bytes(&frames, rate as u32))?;
        Ok(file.display().to_string())
    };
    let mix = write("mix", &base)?;
    let mut stems = Vec::new();
    for (i, family) in found.iter().enumerate() {
        let mut song = base.clone();
        for t in song.tracks.iter_mut().filter(|t| !family.tracks.contains(&t.id)) {
            t.mute = true;
        }
        let file = write(&format!("stem-{i}"), &song)?;
        let heard_in: Vec<&str> = family.tracks.iter().map(String::as_str).filter(|t| heard.contains(t)).collect();
        stems.push(json!({"id": family.id, "kind": family.kind, "tracks": family.tracks, "heard": heard_in, "file": file}));
    }
    Ok(json!({
        "sample_rate": rate,
        "mix": mix,
        "stems": stems,
        "left_out": left_out,
        "shared": shared(&p, &found, &heard),
        "master_effects": p.master.effects.iter().filter(|e| !e.bypass()).map(|e| e.kind()).collect::<Vec<_>>(),
        "project_sha256": aaw_model::project_hash(&p),
    }))
}
