//! Named versions of a song: the whole song kept under a name, such as the
//! bounce it was exported as, to go back to exactly. A version is two files
//! in the project's `versions/` folder: `NAME.yaml`, the song in canonical
//! form, and `NAME.json`, its record: when it was saved, the song's
//! fingerprint, the render and the export it was made with, and the hash of
//! each frozen track's file. Restoring one is an edit of the song, made by
//! the session.

use aaw_model::Project;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

/// The folder a project's versions are kept in.
pub fn folder(dir: &Path) -> PathBuf {
    dir.join("versions")
}

/// What a version's `.json` holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub name: String,
    /// When it was saved, as `2026-12-24T10:04:00Z`.
    pub saved: String,
    /// The song's fingerprint, as `inspect` and a render give it.
    pub project_sha256: String,
    /// The render it was taken from, when it was taken from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_id: Option<String>,
    /// The export it was saved with: the file's name and hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<Export>,
    /// Each frozen track's file hash, by track: a file frozen again since is
    /// not the one this version played.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub frozen: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Export {
    pub file: String,
    pub sha256: String,
}

/// A version's name, trimmed: what a person would call a bounce, "Notes 1a",
/// and a file name, so no slash, no leading dot and no control character.
pub fn name(given: &str) -> Result<String> {
    let name = given.trim();
    if name.is_empty() {
        return Err("A version needs a name, such as \"Mix 1\"".into());
    }
    if name.starts_with('.') || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) {
        return Err(format!("{given:?} is not a version name: no slash, colon or leading dot"));
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("A version name is at most {MAX_NAME} characters"));
    }
    Ok(name.to_string())
}

/// The longest a version's name is, in characters.
pub const MAX_NAME: usize = 120;

fn files(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let f = folder(dir);
    (f.join(format!("{name}.yaml")), f.join(format!("{name}.json")))
}

/// Whether a version of the name is saved.
pub fn exists(dir: &Path, name: &str) -> bool {
    files(dir, name).0.is_file()
}

/// Saves `project` as the version `name`. A version of that name is kept
/// unless `replace`.
pub fn save(
    dir: &Path,
    given: &str,
    project: &Project,
    replace: bool,
    render_id: Option<String>,
    export: Option<Export>,
    played: Option<BTreeMap<String, String>>,
) -> Result<Record> {
    let name = name(given)?;
    let (yaml, json_file) = files(dir, &name);
    if yaml.is_file() && !replace {
        return Err(format!("A version named {name:?} is saved; pass --replace to save over it"));
    }
    // The hash of each frozen file the song plays: the render's, when it is
    // a render's song, since a file frozen again since is another; else the
    // file's now. A track left out, its file missing, comes back unfrozen.
    let mut frozen = BTreeMap::new();
    for t in project.tracks.iter().filter(|t| t.frozen.is_some()) {
        let sha = match &played {
            Some(hashes) => hashes.get(&t.id).cloned(),
            None => t.frozen.as_ref().and_then(|f| aaw_model::digest(&dir.join(&f.path)).ok()),
        };
        if let Some(sha) = sha {
            frozen.insert(t.id.clone(), sha);
        }
    }
    let record = Record {
        name: name.clone(),
        saved: crate::patches::timestamp(),
        project_sha256: aaw_model::project_hash(project),
        render_id,
        export,
        frozen,
    };
    std::fs::create_dir_all(folder(dir)).map_err(|e| format!("{}: {e}", folder(dir).display()))?;
    aaw_model::atomic_write(&yaml, &aaw_model::to_yaml(project)).map_err(|e| format!("{}: {e}", yaml.display()))?;
    let text = serde_json::to_string_pretty(&record).expect("a record serializes") + "\n";
    aaw_model::atomic_write(&json_file, &text).map_err(|e| format!("{}: {e}", json_file.display()))?;
    Ok(record)
}

/// The saved versions, oldest first.
pub fn records(dir: &Path) -> Vec<Record> {
    let Ok(entries) = std::fs::read_dir(folder(dir)) else { return Vec::new() };
    let mut out: Vec<(Record, Option<std::time::SystemTime>)> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "yaml"))
        .filter_map(|e| {
            let name = e.path().file_stem()?.to_string_lossy().into_owned();
            let (_, json_file) = files(dir, &name);
            let record = std::fs::read_to_string(&json_file).ok().and_then(|t| serde_json::from_str::<Record>(&t).ok());
            // A song put in the folder by hand is a version too, without a record.
            let record = record.map(|r| Record { name: name.clone(), ..r }).unwrap_or(Record { name, ..Record::default() });
            // Two saved in the same second are in the order their files were written.
            Some((record, e.metadata().and_then(|m| m.modified()).ok()))
        })
        .collect();
    out.sort_by(|(a, at), (b, bt)| (&a.saved, at, &a.name).cmp(&(&b.saved, bt, &b.name)));
    out.into_iter().map(|(r, _)| r).collect()
}

/// The versions as `daw version list` gives them: each one's record, and
/// whether the song is that version now.
pub fn list(dir: &Path, current: &Project) -> Json {
    let now = aaw_model::fingerprints(current);
    let versions: Vec<Json> = records(dir)
        .into_iter()
        .map(|r| {
            let mut v = serde_json::to_value(&r).expect("a record serializes");
            v["current"] = json!(!r.project_sha256.is_empty() && now.contains(&r.project_sha256));
            v
        })
        .collect();
    json!({"folder": folder(dir), "versions": versions})
}

/// The version of the name whose song the project is, if any.
pub fn matching(dir: &Path, project: &Project) -> Option<String> {
    let now = aaw_model::fingerprints(project);
    records(dir).into_iter().rev().find(|r| now.contains(&r.project_sha256)).map(|r| r.name)
}

/// A name for a version not yet saved: `base`, or `base 2`, `base 3`…,
/// the base cut short where the number would pass the longest name.
pub fn free_name(dir: &Path, base: &str) -> String {
    (1u64..)
        .map(|n| {
            let suffix = if n == 1 { String::new() } else { format!(" {n}") };
            let room = MAX_NAME - suffix.chars().count();
            let cut: String = base.chars().take(room).collect();
            format!("{}{suffix}", cut.trim_end())
        })
        .find(|n| !exists(dir, n))
        .expect("a name is free")
}

/// A saved version's song and record. A frozen track whose file is missing
/// or has been frozen again since comes back unfrozen, playing its devices,
/// which is what the file was made of; `unfrozen` names them.
pub struct Loaded {
    pub project: Project,
    pub record: Record,
    pub unfrozen: Vec<String>,
}

pub fn load(dir: &Path, given: &str) -> Result<Loaded> {
    let name = name(given)?;
    let (yaml, _) = files(dir, &name);
    let all = records(dir);
    let Some(record) = all.iter().find(|r| r.name == name).cloned() else {
        let names: Vec<&str> = all.iter().map(|r| r.name.as_str()).collect();
        return Err(if names.is_empty() {
            format!("No versions are saved in {}; daw version save PROJECT NAME saves one", folder(dir).display())
        } else {
            let near = aaw_model::hint::nearest(&name, &names).map_or_else(String::new, |n| format!("did you mean {n:?}? "));
            format!("No version named {name:?}; {near}The versions are {}", names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(", "))
        });
    };
    let text = std::fs::read_to_string(&yaml).map_err(|e| format!("{}: {e}", yaml.display()))?;
    let (mut project, _) = aaw_model::convert::read(&text).map_err(|e| format!("{}: {e}", yaml.display()))?;
    let mut unfrozen = Vec::new();
    for t in project.tracks.iter_mut() {
        let Some(f) = &t.frozen else { continue };
        let same = aaw_model::digest(&dir.join(&f.path)).ok().is_some_and(|sha| record.frozen.get(&t.id) == Some(&sha));
        if !same {
            t.frozen = None;
            unfrozen.push(t.id.clone());
        }
    }
    Ok(Loaded { project, record, unfrozen })
}
