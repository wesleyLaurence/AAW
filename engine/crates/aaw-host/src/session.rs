//! A session: the song held in memory as the authority, with its undo history,
//! the change log, saving and reloading of external edits.
//!
//! A host keeps one session for as long as it runs. Headless commands open one,
//! apply a single command, save and exit; they have no history or handles.

use crate::command::{json_value, node_json, set_label, Command, Edit, Kind, Origin, Outcome};
use crate::tree::{self, Node};
use aaw_model::{project_hash, Project};
use serde::Serialize;
use serde_json::{json, Map, Value as Json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Undo steps kept; older ones are dropped.
pub const UNDO_LIMIT: usize = 1000;
/// Change log entries kept for `changes --since`.
pub const LOG_LIMIT: usize = 10000;

type Result<T> = std::result::Result<T, String>;

/// One revision of the song.
#[derive(Clone)]
pub struct Doc {
    pub project: Arc<Project>,
    /// Handles of list items in depth-first order of the full dump.
    pub handles: Arc<Vec<u64>>,
    pub sha: String,
    /// The canonical file. Unlike the SHA, it depends on the order of keys, such
    /// as pads, so it decides whether an edit changed anything.
    pub yaml: Arc<String>,
}

impl Doc {
    fn new(project: Project, handles: Vec<u64>) -> Doc {
        Doc {
            sha: project_hash(&project),
            yaml: Arc::new(aaw_model::to_yaml(&project)),
            project: Arc::new(project),
            handles: Arc::new(handles),
        }
    }

    /// The full dump with handles.
    pub fn tree(&self) -> Node {
        tree::attach(&self.project.dump(false), &self.handles)
    }
}

struct Step {
    before: Doc,
    after: Doc,
    label: String,
    origin: Origin,
    gesture: Option<Gesture>,
}

/// The drag a step was made by, which later edits of the drag extend.
struct Gesture {
    id: String,
    /// A `set`'s path and the value before the gesture's first edit.
    set: Option<(String, Option<Json>)>,
}

/// What `undo` and `redo` would do next: each step's label and origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub undo: Option<(String, Origin)>,
    pub redo: Option<(String, Origin)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Change {
    pub revision: u64,
    pub origin: Origin,
    pub op: String,
    pub label: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    pub command: Json,
    pub project_sha256: String,
    /// Unix time in seconds.
    pub time: f64,
    /// The drag the change belongs to. A gesture's changes replace one another
    /// in the log, so the log holds its latest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gesture: Option<String>,
}

/// A file's identity on disk, to notice changes without reading it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp {
            len: m.len(),
            modified: m.modified().ok(),
            inode: m.ino(),
        })
    }
}

pub struct Session {
    path: PathBuf,
    dir: PathBuf,
    hosted: bool,
    id: String,
    doc: Doc,
    revision: u64,
    saved_revision: u64,
    undo: Vec<Step>,
    redo: Vec<Step>,
    log: VecDeque<Change>,
    next: u64,
    /// The file as last written or read, and its stamp then.
    disk_bytes: Vec<u8>,
    disk_stamp: Option<Stamp>,
    dirty: bool,
    /// Why the file on disk is not loadable, after an invalid external edit.
    invalid: Option<String>,
    digests: HashMap<PathBuf, (Stamp, String)>,
}

fn now() -> f64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (t.as_secs_f64() * 1000.0).round() / 1000.0
}

fn read_project(path: &Path) -> Result<(Project, Vec<u8>)> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (project, converted) = read(path, &bytes)?;
    let bytes = if converted { write_back(path, &bytes, &project)? } else { bytes };
    Ok((project, bytes))
}

/// A song's bytes read as the model reads them, converted in memory when
/// they hold patterns or tracks of pads (`aaw_model::convert::read`); the
/// flag says it was converted.
fn read(path: &Path, bytes: &[u8]) -> Result<(Project, bool)> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", path.display()))?;
    aaw_model::convert::read(text).map_err(|e| e.to_string())
}

/// A converted song written over the file, with the bytes as they were
/// kept beside it; the bytes now in the file.
fn write_back(path: &Path, bytes: &[u8], project: &Project) -> Result<Vec<u8>> {
    let text = String::from_utf8_lossy(bytes);
    aaw_model::convert::write_back(path, &text, project).map(String::into_bytes)
}

impl Session {
    /// Loads a song and verifies its samples.
    pub fn open(path: &Path, hosted: bool) -> Result<Session> {
        let dir = match path.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let (project, bytes) = read_project(path)?;
        let stamp = Stamp::of(path);
        aaw_model::verify_assets(&project, &dir).map_err(|e| e.to_string())?;
        let mut next = 0;
        let handles = tree::handles(&tree::carry(&project.dump(false), None, &mut next));
        let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(Session {
            path: path.to_path_buf(),
            dir,
            hosted,
            id: format!("{:x}", (t.as_nanos() as u64) ^ ((std::process::id() as u64) << 40)),
            doc: Doc::new(project, handles),
            revision: 0,
            saved_revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            log: VecDeque::new(),
            next,
            disk_bytes: bytes,
            disk_stamp: stamp,
            dirty: false,
            invalid: None,
            digests: HashMap::new(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    pub fn project(&self) -> &Arc<Project> {
        &self.doc.project
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    pub fn invalid(&self) -> Option<&str> {
        self.invalid.as_deref()
    }

    fn check_editable(&self) -> Result<()> {
        match &self.invalid {
            Some(e) => Err(format!(
                "{} was edited outside the host and does not load, so edits wait until it is fixed: {e}",
                self.path.display()
            )),
            None => Ok(()),
        }
    }

    /// The SHA-256 of a sample file, cached while the file is unchanged.
    fn digest(&mut self, path: &Path) -> Result<String> {
        let stamp = Stamp::of(path).ok_or_else(|| format!("{}: missing", path.display()))?;
        if let Some((s, d)) = self.digests.get(path) {
            if *s == stamp {
                return Ok(d.clone());
            }
        }
        let d = aaw_model::digest(path).map_err(|e| e.to_string())?;
        self.digests.insert(path.to_path_buf(), (stamp, d.clone()));
        Ok(d)
    }

    /// Checks the samples an edit adds or changes, as `daw apply` checks them.
    fn verify_changed(&mut self, new: &Project) -> Result<()> {
        let old = self.doc.project.clone();
        for (name, asset) in &new.samples {
            if old.samples.get(name).is_some_and(|o| o.path == asset.path && o.sha256 == asset.sha256) {
                continue;
            }
            let path = self.dir.join(&asset.path);
            if !path.is_file() {
                return Err(format!("Missing asset {name}"));
            }
            if let Some(sha) = &asset.sha256 {
                if &self.digest(&path)? != sha {
                    return Err(format!("Changed asset {name}"));
                }
            }
        }
        Ok(())
    }

    /// Refuses an edit of what a frozen track's file was rendered from, or
    /// of the tempo, the rate or the stretcher while any track is frozen:
    /// the file would no longer be the track. A track frozen or added
    /// frozen by this edit is matched to none and passes; one renamed
    /// keeps its file and is matched by it.
    fn check_frozen(&self, new: &Project) -> Result<()> {
        let old = &self.doc.project;
        let frozen: Vec<&aaw_model::Track> = new.tracks.iter().filter(|t| t.frozen.is_some()).collect();
        if frozen.is_empty() {
            return Ok(());
        }
        for t in &frozen {
            let Some(o) = old.tracks.iter().find(|o| o.frozen == t.frozen) else { continue };
            if !aaw_model::value::py_eq(&old.frozen_content(o), &new.frozen_content(t)) {
                return Err(format!(
                    "{} is frozen: daw track unfreeze {} before changing its clips, pads, instrument, effects or their automation",
                    t.id, t.id
                ));
            }
        }
        let (a, b) = (&old.session, &new.session);
        if a.tempo != b.tempo || old.tempo_map() != new.tempo_map() || a.sample_rate != b.sample_rate || a.stretcher != b.stretcher {
            let names: Vec<&str> = frozen.iter().map(|t| t.id.as_str()).collect();
            return Err(format!(
                "{} {} frozen: unfreeze before changing the tempo, the sample rate or the stretcher",
                names.join(", "),
                if names.len() == 1 { "is" } else { "are" }
            ));
        }
        Ok(())
    }

    /// Renders a track frozen: its file written under `frozen/`, and the
    /// `set` of its field. The track's content stays as it is.
    fn freeze(&self, track: &str) -> Result<Command> {
        let p = &self.doc.project;
        let track = p.find_track(track)?.id.as_str();
        // The devices of the person's own play from their caches in the
        // freeze as in the song: made here where they are not yet.
        let settled = crate::devices::settle(p, &self.dir, true)?;
        let frames = aaw_engine::freeze::freeze_track(p, &self.dir, track, 4096, &settled.caches)?;
        let relative = format!("frozen/{track}.wav");
        let path = self.dir.join(&relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let bytes = aaw_engine::wav::float_wav_bytes(&frames, p.session.sample_rate as u32);
        aaw_engine::wav::write_atomic(&path, &bytes)?;
        Ok(Command::Set {
            path: format!("tracks.{track}.frozen"),
            value: json!({"path": relative}),
        })
    }

    /// The `remove` of a frozen track's field; the file is left where it is.
    fn unfreeze(&self, track: &str) -> Result<Command> {
        let t = self.doc.project.find_track(track)?;
        match t.frozen {
            None => Err(format!("{} is not frozen", t.id)),
            Some(_) => Ok(Command::Remove {
                path: format!("tracks.{}.frozen", t.id),
            }),
        }
    }

    fn record(&mut self, origin: Origin, op: &str, outcome: Outcome, command: Json, gesture: Option<&str>) -> Change {
        self.revision += 1;
        let change = Change {
            revision: self.revision,
            origin,
            op: op.to_string(),
            label: outcome.label,
            also: outcome.also,
            command,
            project_sha256: self.doc.sha.clone(),
            time: now(),
            gesture: gesture.map(str::to_string),
        };
        if gesture.is_some() && self.log.back().is_some_and(|c| c.gesture == change.gesture && c.origin == origin) {
            self.log.pop_back();
        }
        self.log.push_back(change.clone());
        if self.log.len() > LOG_LIMIT {
            self.log.pop_front();
        }
        change
    }

    /// Makes `project` current as one undoable step, or as more of the step on
    /// top of the history when that step is the same gesture's. None if nothing
    /// changed.
    fn commit(
        &mut self,
        project: Project,
        handles: Vec<u64>,
        mut outcome: Outcome,
        origin: Origin,
        command: Json,
        gesture: Option<&str>,
    ) -> Option<Change> {
        let doc = Doc::new(project, handles);
        if doc.yaml == self.doc.yaml {
            return None;
        }
        let before = std::mem::replace(&mut self.doc, doc);
        let set = outcome.path.clone().map(|path| (path, outcome.before.clone()));
        let continued = self.undo.last_mut().filter(|step| {
            gesture.is_some() && step.origin == origin && step.gesture.as_ref().map(|g| g.id.as_str()) == gesture
        });
        match continued {
            Some(step) => {
                // A drag of one value reads as one move, from where it began.
                if let (Some(Gesture { set: Some((path, first)), .. }), Some((now, _))) = (&step.gesture, &set) {
                    if path == now {
                        outcome.label = set_label(path, first.as_ref(), &command["value"]);
                    }
                }
                step.after = self.doc.clone();
                step.label = outcome.label.clone();
                if step.before.yaml == step.after.yaml {
                    // The drag came back to where it began: nothing to undo.
                    self.undo.pop();
                }
            }
            None => {
                self.undo.push(Step {
                    before,
                    after: self.doc.clone(),
                    label: outcome.label.clone(),
                    origin,
                    gesture: gesture.map(|id| Gesture { id: id.to_string(), set }),
                });
                if self.undo.len() > UNDO_LIMIT {
                    self.undo.remove(0);
                }
            }
        }
        self.redo.clear();
        self.dirty = true;
        let op = command.get("op").and_then(Json::as_str).unwrap_or("edit").to_string();
        Some(self.record(origin, &op, outcome, command, gesture))
    }

    /// Applies an edit command. `expect` refuses it unless the song's SHA
    /// matches. `gesture` names the drag the edit is part of: while the step on
    /// top of the history is the same gesture's, the edit extends that step and
    /// its log entry instead of adding new ones.
    pub fn edit(
        &mut self,
        cmd: &Command,
        origin: Origin,
        expect: Option<&str>,
        gesture: Option<&str>,
    ) -> Result<(Json, Option<Change>)> {
        debug_assert_eq!(cmd.kind(), Kind::Edit);
        self.check_editable()?;
        if expect.is_some_and(|x| x != self.doc.sha) {
            return Err("Stale project revision; inspect and retry".into());
        }
        let (project, node, mut outcome) = match cmd {
            Command::VersionRestore { name } => {
                // Exactly as it was saved: not settled again, as a song loaded is not.
                let crate::versions::Loaded { project, record, unfrozen } = crate::versions::load(&self.dir, name)?;
                let node = tree::matched(&project.dump(false), Some(&self.doc.tree()), &mut self.next);
                let mut outcome = Outcome {
                    label: format!("Restore version {}", record.name),
                    ..Outcome::default()
                };
                for t in &unfrozen {
                    outcome.also.push(format!(
                        "{t} is restored unfrozen, playing its devices: its frozen file is missing or was frozen again since the version was saved"
                    ));
                }
                outcome.report.insert("version".into(), json!(record.name));
                (project, node, outcome)
            }
            Command::Apply { patch, label } => {
                let merged = aaw_model::merge(&self.doc.project.dump(false), &json_value(patch)?);
                let mut project = Project::validate(&merged).map_err(|e| aaw_model::hint::explain(&merged, &e))?;
                self.settle(&mut project)?;
                let node = tree::matched(&project.dump(false), Some(&self.doc.tree()), &mut self.next);
                let outcome = Outcome {
                    label: label.clone().unwrap_or_else(|| "Apply a merge patch".into()),
                    ..Outcome::default()
                };
                (project, node, outcome)
            }
            _ => {
                let mut root = self.doc.tree();
                let mut next = self.next;
                // A freeze renders the track's file, then is its field set; an
                // unfreeze is the field removed.
                let (effective, label) = match cmd {
                    Command::TrackFreeze { track } => (self.freeze(track)?, Some(format!("Freeze {track}"))),
                    Command::TrackUnfreeze { track } => (self.unfreeze(track)?, Some(format!("Unfreeze {track}"))),
                    other => (other.clone(), None),
                };
                let mut outcome = Edit::new(&mut root, self.hosted, &mut next).by(origin).in_dir(self.dir.clone()).run(&effective)?;
                if let Some(label) = label {
                    outcome = Outcome {
                        label,
                        ..Outcome::default()
                    };
                }
                let value = root.value();
                let mut project = Project::validate(&value).map_err(|e| aaw_model::hint::explain(&value, &e))?;
                self.settle(&mut project)?;
                let node = tree::carry(&project.dump(false), Some(&root), &mut next);
                self.next = next;
                (project, node, outcome)
            }
        };
        self.verify_changed(&project)?;
        // A restored version's frozen files were checked against its record.
        if !matches!(cmd, Command::VersionRestore { .. }) {
            self.check_frozen(&project)?;
        }
        crate::devices::check_song(&project, &self.dir)?;
        if outcome.report.contains_key("length_beats") {
            // A range command reports the song's length: as settled.
            outcome.report.insert("length_beats".into(), value_json(&project.session.length_beats.to_value()));
        }
        if let Command::VersionRestore { name } = cmd {
            // The song as it was, kept unless a version holds it already.
            let now = &self.doc.project;
            if self.doc.yaml.as_str() != aaw_model::to_yaml(&project) && crate::versions::matching(&self.dir, now).is_none() {
                let before = crate::versions::free_name(&self.dir, &format!("Before {}", crate::versions::name(name)?));
                crate::versions::save(&self.dir, &before, now, false, None, None, None)?;
                outcome.report.insert("saved_before".into(), json!(before));
            }
        }
        let batch = matches!(cmd, Command::Batch { .. });
        let made: Vec<(u64, String)> = outcome
            .made
            .iter()
            .filter_map(|h| tree::find(&node, *h).map(|loc| (*h, tree::path_text(&node, &loc))))
            .collect();
        let before = outcome.before.clone();
        let label = outcome.label.clone();
        let also = outcome.also.clone();
        let report = outcome.report.clone();
        let change = self.commit(project, tree::handles(&node), outcome, origin, cmd.json(), gesture);
        let mut reply = self.stamp_reply(change.is_some());
        // A gesture's edits share a label, which names the whole drag.
        let label = change.as_ref().map_or(label, |c| c.label.clone());
        reply.insert("label".into(), json!(label));
        if batch || made.len() > 1 {
            // What a batch or a command made, in the order it was made.
            if self.hosted {
                reply.insert("handles".into(), json!(made.iter().map(|(h, _)| tree::handle_text(*h)).collect::<Vec<_>>()));
            }
            reply.insert("paths".into(), json!(made.iter().map(|(_, path)| path).collect::<Vec<_>>()));
        } else if let Some((h, path)) = made.first() {
            if self.hosted {
                reply.insert("handle".into(), json!(tree::handle_text(*h)));
            }
            reply.insert("path".into(), json!(path));
        }
        if let Some(b) = before {
            reply.insert("before".into(), b);
        }
        if !also.is_empty() {
            reply.insert("also".into(), json!(also));
        }
        reply.extend(report);
        Ok((Json::Object(reply), change))
    }

    /// Sets the song's length to its content: the next whole bar after the
    /// last sound, so that nothing lies past the end (D130). An audio clip
    /// that plays to its file's end needs the file's length. With a tempo
    /// lane, `session.tempo` is the lane's tempo at beat 0, and an edit of
    /// the field alone is refused: the lane is the song's tempo.
    fn settle(&self, project: &mut Project) -> Result<()> {
        if project.tempo_lane().is_some() {
            let opening = project.tempo_map().opening();
            let set = project.session.tempo != self.doc.project.session.tempo;
            if set && project.session.tempo != opening {
                return Err(format!(
                    "The song's tempo changes along its tempo lane (master.automation.{}): daw tempo set PROJECT --at BAR --bpm {} sets the step at a bar, and daw tempo clear goes back to one tempo",
                    project.master.automation.iter().position(|l| l.param == aaw_model::TEMPO_PARAM).unwrap_or(0),
                    aaw_model::pyfmt::float_repr(project.session.tempo)
                ));
            }
            project.session.tempo = opening;
        }
        let seconds = |sample: &str| -> Option<f64> {
            let asset = project.samples.get(sample)?;
            aaw_engine::sndfile::info(&self.dir.join(&asset.path)).ok().map(|info| info.seconds())
        };
        let length = aaw_model::fitted_length(project, &seconds);
        project.session.length_beats = aaw_model::Beat::from_exact(&length);
        Ok(())
    }

    fn stamp_reply(&self, changed: bool) -> Map<String, Json> {
        let mut m = Map::new();
        if self.hosted {
            m.insert("revision".into(), json!(self.revision));
        }
        m.insert("project_sha256".into(), json!(self.doc.sha));
        m.insert("changed".into(), json!(changed));
        m
    }

    /// Steps back through history. Undo and redo are themselves logged.
    pub fn undo(&mut self, origin: Origin, redo: bool) -> Result<(Json, Change)> {
        self.check_editable()?;
        let (from, verb) = if redo { (&mut self.redo, "Redo") } else { (&mut self.undo, "Undo") };
        let step = from.pop().ok_or_else(|| format!("Nothing to {}", verb.to_lowercase()))?;
        self.doc = if redo { step.after.clone() } else { step.before.clone() };
        let label = format!("{verb} {} ({})", step.label, step.origin.as_str());
        if redo {
            self.undo.push(step);
        } else {
            self.redo.push(step);
        }
        self.dirty = true;
        let op = verb.to_lowercase();
        let outcome = Outcome {
            label: label.clone(),
            ..Outcome::default()
        };
        let change = self.record(origin, &op, outcome, json!({"op": op}), None);
        let mut reply = self.stamp_reply(true);
        reply.insert("label".into(), json!(label));
        Ok((Json::Object(reply), change))
    }

    /// The saved versions, and whether the song is one of them now.
    pub fn versions(&self) -> Json {
        crate::versions::list(&self.dir, &self.doc.project)
    }

    /// Saves the song as the version `name`, or with `render` that render's
    /// song, with `export` the file exported from it.
    pub fn save_version(&self, name: &str, replace: bool, render: Option<&Path>, export: Option<&Path>) -> Result<Json> {
        let (project, render_id, played) = match render {
            None => (self.doc.project.as_ref().clone(), None, None),
            Some(folder) => {
                let snapshot = folder.join("song.snapshot.yaml");
                let text = std::fs::read_to_string(&snapshot).map_err(|e| format!("Not a render: {}: {e}", snapshot.display()))?;
                let (project, _) = aaw_model::convert::read(&text).map_err(|e| format!("{}: {e}", snapshot.display()))?;
                let report: Json = std::fs::read_to_string(folder.join("report.json"))
                    .ok()
                    .and_then(|t| serde_json::from_str(&t).ok())
                    .unwrap_or_default();
                // The frozen files the render played; none known from a render
                // made before the report kept them.
                let played = report["frozen_sha256"]
                    .as_object()
                    .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                    .unwrap_or_default();
                (project, report["render_id"].as_str().map(str::to_string), Some(played))
            }
        };
        let export = match export {
            None => None,
            Some(file) => Some(crate::versions::Export {
                file: file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                sha256: aaw_model::digest(file).map_err(|e| format!("{}: {e}", file.display()))?,
            }),
        };
        let record = crate::versions::save(&self.dir, name, &project, replace, render_id, export, played)?;
        let mut reply = serde_json::to_value(&record).expect("a record serializes");
        reply["file"] = json!(crate::versions::folder(&self.dir).join(format!("{}.yaml", record.name)));
        reply["current"] = json!(aaw_model::fingerprints(&self.doc.project).contains(&record.project_sha256));
        Ok(reply)
    }

    /// Writes the song if it changed since the last write. Nothing is written
    /// while the file holds an invalid external edit.
    pub fn save(&mut self) -> Result<bool> {
        if !self.dirty || self.invalid.is_some() {
            return Ok(false);
        }
        let text = self.doc.yaml.clone();
        let wrote = text.as_bytes() != self.disk_bytes.as_slice() || Stamp::of(&self.path).is_none();
        if wrote {
            aaw_model::atomic_write(&self.path, &text).map_err(|e| e.to_string())?;
        }
        self.disk_bytes = text.as_bytes().to_vec();
        self.disk_stamp = Stamp::of(&self.path);
        self.dirty = false;
        self.saved_revision = self.revision;
        Ok(wrote)
    }

    /// Writes the song in canonical form, replacing whatever the file holds,
    /// including an invalid external edit.
    pub fn write(&mut self) -> Result<()> {
        self.invalid = None;
        self.dirty = true;
        self.disk_bytes.clear();
        self.save().map(|_| ())
    }

    /// Notices an external change to the file. A valid one is loaded as one
    /// undoable `external` step; an invalid one pauses edits until it is fixed.
    pub fn sync(&mut self) -> Option<Change> {
        let stamp = Stamp::of(&self.path);
        if stamp == self.disk_stamp {
            return None;
        }
        self.disk_stamp = stamp;
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) => {
                self.invalid = Some(format!("{}: {e}", self.path.display()));
                self.disk_bytes.clear();
                return None;
            }
        };
        if bytes == self.disk_bytes {
            return None;
        }
        let loaded = read(&self.path, &bytes).and_then(|(p, converted)| {
            self.verify_changed(&p)?;
            Ok((p, converted))
        });
        // An edit that brings patterns or tracks of pads is converted as a
        // song opened with them is, and the file then holds the converted
        // song.
        let (loaded, bytes) = match loaded {
            Ok((p, true)) => match write_back(&self.path, &bytes, &p) {
                Ok(written) => {
                    self.disk_stamp = Stamp::of(&self.path);
                    (Ok(p), written)
                }
                Err(e) => (Err(e), bytes),
            },
            Ok((p, false)) => (Ok(p), bytes),
            Err(e) => (Err(e), bytes),
        };
        self.disk_bytes = bytes;
        match loaded {
            Err(e) => {
                self.invalid = Some(e);
                None
            }
            Ok(project) => {
                self.invalid = None;
                let node = tree::matched(&project.dump(false), Some(&self.doc.tree()), &mut self.next);
                let outcome = Outcome {
                    label: "External edit of song.yaml".into(),
                    ..Outcome::default()
                };
                let dirty = self.dirty;
                let change = self.commit(project, tree::handles(&node), outcome, Origin::External, json!({"op": "reload"}), None);
                // The file already holds this revision.
                self.dirty = dirty && change.is_none();
                change
            }
        }
    }

    /// Gives every revision in the history a title, as after the project
    /// was saved under a name: undoing an earlier edit then keeps the name.
    fn retitle(&mut self, title: &str) {
        // Steps share revisions, and each is made once.
        let mut made: HashMap<*const String, Doc> = HashMap::new();
        let mut titled = |doc: &Doc| -> Doc {
            if doc.project.session.title == title {
                return doc.clone();
            }
            made.entry(Arc::as_ptr(&doc.yaml))
                .or_insert_with(|| {
                    let mut project = (*doc.project).clone();
                    project.session.title = title.to_string();
                    Doc::new(project, (*doc.handles).clone())
                })
                .clone()
        };
        self.doc = titled(&self.doc);
        for steps in [&mut self.undo, &mut self.redo] {
            for step in steps.iter_mut() {
                step.before = titled(&step.before);
                step.after = titled(&step.after);
            }
            // A step that only changed the title has nothing left to undo.
            steps.retain(|step| step.before.yaml != step.after.yaml);
        }
    }

    /// Saves the project as the folder `to`, where nothing is yet, and names
    /// the song after it: a move of the folder, or with `copy` a copy that
    /// leaves the original as it was. The session carries on at the new path
    /// with its history. It is one change in the log and not an undo step.
    pub fn relocate(&mut self, to: &Path, copy: bool, origin: Origin, command: Json) -> Result<(Json, Change)> {
        self.check_editable()?;
        self.save()?;
        let from = std::fs::canonicalize(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let to = crate::project::target(to, &from)?;
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let file = self.path.file_name().map(PathBuf::from).unwrap_or_else(|| crate::project::SONG_FILE.into());
        if copy {
            crate::project::copy_folder(&from, &to)?;
        } else {
            crate::project::move_folder(&from, &to)?;
        }
        let was = from.join(&file);
        self.path = to.join(&file);
        self.dir = to;
        self.digests.clear();
        self.retitle(&name);
        // The file there holds the old title. A save that fails is tried
        // again with the next edit.
        self.disk_bytes.clear();
        self.disk_stamp = Stamp::of(&self.path);
        self.dirty = true;
        let _ = self.save();
        let outcome = Outcome {
            label: format!("Saved as {name}"),
            ..Outcome::default()
        };
        let op = command.get("op").and_then(Json::as_str).unwrap_or("project.move").to_string();
        let change = self.record(origin, &op, outcome, command, None);
        let mut reply = self.stamp_reply(true);
        reply.insert("label".into(), json!(change.label));
        reply.insert("project".into(), json!(self.path));
        reply.insert("from".into(), json!(was));
        Ok((Json::Object(reply), change))
    }

    pub fn changes(&self, since: u64) -> Json {
        let changes: Vec<&Change> = self.log.iter().filter(|c| c.revision > since).collect();
        json!({"revision": self.revision, "session": self.id, "changes": changes})
    }

    pub fn history(&self) -> History {
        let top = |steps: &[Step]| steps.last().map(|s| (s.label.clone(), s.origin));
        History {
            undo: top(&self.undo),
            redo: top(&self.redo),
        }
    }

    /// Where a selected object is now, as `status` lists it. None once the
    /// object is gone.
    pub fn located(&self, root: &Node, handle: u64) -> Option<Json> {
        let loc = tree::find(root, handle)?;
        Some(json!({"ref": tree::handle_text(handle), "path": tree::path_text(root, &loc)}))
    }

    /// The handle of the list item a reference names, such as a clip or a track.
    pub fn handle(&self, root: &Node, reference: &str) -> Result<u64> {
        let loc = tree::resolve(root, reference, self.hosted)?;
        match tree::handle_at(root, &loc) {
            0 => Err(format!("{reference} is not a track, a clip or another object with a handle")),
            h => Ok(h),
        }
    }

    fn step_json(step: Option<&Step>) -> Json {
        step.map_or(Json::Null, |s| json!({"label": s.label, "origin": s.origin}))
    }

    /// The song's side of `daw status`; the host adds the transport.
    pub fn status(&self) -> Map<String, Json> {
        let mut m = Map::new();
        m.insert("project".into(), json!(self.path));
        m.insert("title".into(), json!(self.doc.project.session.title));
        m.insert("host".into(), json!(self.hosted));
        if self.hosted {
            m.insert("session".into(), json!(self.id));
            m.insert("revision".into(), json!(self.revision));
            m.insert("saved_revision".into(), json!(self.saved_revision));
        }
        m.insert("project_sha256".into(), json!(self.doc.sha));
        if self.hosted {
            m.insert("undo".into(), Self::step_json(self.undo.last()));
            m.insert("redo".into(), Self::step_json(self.redo.last()));
            m.insert("invalid_external_edit".into(), json!(self.invalid));
        }
        m
    }

    /// How commands refer to the list item at `loc`: its handle while hosted,
    /// else its path.
    fn reference(&self, root: &Node, loc: &[tree::Step]) -> String {
        if self.hosted {
            tree::handle_text(tree::handle_at(root, loc))
        } else {
            tree::path_text(root, loc)
        }
    }

    /// `daw inspect`: a summary of the song, with each clip's reference and,
    /// while hosted, the revision.
    pub fn inspect(&self) -> Json {
        let p = &self.doc.project;
        let root = self.doc.tree();
        let triggers = aaw_model::schedule::schedule(p);
        let rate = p.session.sample_rate;
        let frames = p.tempo_map().frame(&p.session.length_exact(), rate);
        fn types(effects: &[aaw_model::Effect]) -> Vec<&str> {
            effects.iter().map(|e| e.kind()).collect()
        }
        fn params(lanes: &[aaw_model::Lane]) -> Vec<&str> {
            lanes.iter().map(|l| l.param.as_str()).collect()
        }
        // Clips are listed in the order they play; each keeps the reference
        // of its place in the song, which is the order they were made.
        fn in_order<T>(items: &[T], at: impl Fn(&T) -> num_rational::BigRational) -> Vec<(usize, &T)> {
            let mut listed: Vec<(usize, &T)> = items.iter().enumerate().collect();
            listed.sort_by_key(|(_, c)| at(c));
            listed
        }
        let tracks: Vec<Json> = p
            .tracks
            .iter()
            .enumerate()
            .map(|(ti, t)| {
                let audio: Vec<Json> = in_order(&t.audio, |c| c.at_exact())
                    .into_iter()
                    .map(|(ci, c)| {
                        let loc = [
                            tree::Step::Key("tracks".into()),
                            tree::Step::Index(ti),
                            tree::Step::Key("audio".into()),
                            tree::Step::Index(ci),
                        ];
                        let mut clip = json!({
                            "ref": self.reference(&root, &loc),
                            "sample": c.sample,
                            "at": crate::command::node_json(&Node::Leaf(c.at.to_value())),
                            "source_start_seconds": c.source_start_seconds,
                            "source_end_seconds": c.source_end_seconds,
                        });
                        if !c.active {
                            clip["active"] = json!(false);
                        }
                        if let Some(color) = &c.color {
                            clip["color"] = json!(color);
                        }
                        clip
                    })
                    .collect();
                if let Some(midi) = &t.midi {
                    let clips: Vec<Json> = in_order(&midi.clips, |c| c.at_exact())
                        .into_iter()
                        .map(|(ci, c)| {
                            let loc = [
                                tree::Step::Key("tracks".into()),
                                tree::Step::Index(ti),
                                tree::Step::Key("clips".into()),
                                tree::Step::Index(ci),
                            ];
                            let mut clip = json!({
                                "ref": self.reference(&root, &loc),
                                "id": c.id,
                                "at": beat_json(&c.at_exact()),
                                "length_beats": beat_json(&c.length_exact()),
                                "notes": c.notes.len(),
                            });
                            if !c.active {
                                clip["active"] = json!(false);
                            }
                            if let Some(color) = &c.color {
                                clip["color"] = json!(color);
                            }
                            clip
                        })
                        .collect();
                    return with_name(json!({
                        "id": t.id,
                        "type": "midi",
                        "instrument": midi.instrument.as_ref().map(|i| i.kind()),
                        "events": triggers.iter().filter(|x| x.track_id == t.id).count(),
                        "gain_db": t.gain_db,
                        "mute": t.mute,
                        "solo": t.solo,
                        "effects": types(&t.effects),
                        "sidechain": t.sidechains(),
                        "sends": t.sends.iter().map(|s| value_json(&s.dump(false))).collect::<Vec<_>>(),
                        "automation": params(&t.automation),
                        "clips": clips,
                    }), &t.name, &t.color);
                }
                with_name(json!({
                    "id": t.id,
                    "gain_db": t.gain_db,
                    "mute": t.mute,
                    "solo": t.solo,
                    "effects": types(&t.effects),
                    "sidechain": t.sidechains(),
                    "sends": t.sends.iter().map(|s| value_json(&s.dump(false))).collect::<Vec<_>>(),
                    "automation": params(&t.automation),
                    "audio": audio,
                }), &t.name, &t.color)
            })
            .collect();
        let groups: Vec<Json> = p
            .groups
            .iter()
            .map(|g| {
                with_name(json!({
                    "id": g.id,
                    "tracks": p.members(&g.id).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
                    "groups": p.child_groups(&g.id).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
                    "returns": p.returns_in(&g.id).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
                    "group": g.group,
                    "gain_db": g.gain_db,
                    "mute": g.mute,
                    "solo": g.solo,
                    "effects": types(&g.effects),
                    "sidechain": g.sidechains(),
                    "sends": g.sends.iter().map(|s| value_json(&s.dump(false))).collect::<Vec<_>>(),
                    "automation": params(&g.automation),
                }), &g.name, &g.color)
            })
            .collect();
        let returns: Vec<Json> = p
            .returns
            .iter()
            .map(|r| {
                with_name(json!({
                    "id": r.id,
                    "group": r.group,
                    "gain_db": r.gain_db,
                    "mute": r.mute,
                    "effects": types(&r.effects),
                    "sidechain": r.sidechains(),
                    "senders": p.senders(&r.id),
                    "automation": params(&r.automation),
                }), &r.name, &r.color)
            })
            .collect();
        let mut out = json!({
            "valid": true,
            "project_sha256": self.doc.sha,
            "session": value_json(&p.session.dump(false)),
            "duration_seconds": frames as f64 / rate as f64,
            "samples": p.samples.len(),
            "tracks": tracks,
            "groups": groups,
            "returns": returns,
            "master_effects": types(&p.master.effects),
            "master_automation": params(&p.master.automation),
            "sections": p.sections.iter().map(|s| value_json(&s.dump(false))).collect::<Vec<_>>(),
            "markers": p.markers.iter().map(|m| value_json(&m.dump(false))).collect::<Vec<_>>(),
        });
        if self.hosted {
            out["host"] = json!({"session": self.id, "revision": self.revision});
        }
        out
    }

    /// `daw marker list`: the person's markers in time order, each with the
    /// bar it is in and the beat of that bar, the section over it, and the
    /// clips sounding there, a track each.
    /// `daw tempo list`: the song's tempo, a step from each beat on, with
    /// its bar and beat in the bar, the second it starts on and its tempo.
    pub fn tempo_list(&self) -> Json {
        let p = &self.doc.project;
        let meter = p.session.meter();
        let map = p.tempo_map();
        let round = |x: f64| (x * 1e6).round() / 1e6;
        let steps: Vec<Json> = map
            .steps()
            .iter()
            .map(|s| {
                let (bar, beat) = meter.bar_beat(s.beat_f64());
                json!({
                    "at": value_json(&aaw_model::Beat::from_exact(&s.beat).to_value()),
                    "bar": bar,
                    "beat": beat,
                    "seconds": round(s.seconds_f64()),
                    "bpm": s.bpm,
                })
            })
            .collect();
        let length = p.session.length_exact();
        json!({
            "tempo": map.opening(),
            "changes": map.constant_tempo().is_none(),
            "steps": steps,
            "length_seconds": round(map.seconds(num_traits::ToPrimitive::to_f64(&length).unwrap_or(0.0))),
        })
    }

    pub fn markers(&self) -> Json {
        let p = &self.doc.project;
        let root = self.doc.tree();
        let meter = p.session.meter();
        let float = |x: &num_rational::BigRational| num_traits::ToPrimitive::to_f64(x).unwrap_or(f64::NAN);
        let mut order: Vec<&aaw_model::Marker> = p.markers.iter().collect();
        order.sort_by(|a, b| a.at_exact().cmp(&b.at_exact()));
        let markers: Vec<Json> = order
            .iter()
            .map(|m| {
                let at = m.at_exact();
                let (bar, beat) = meter.bar_beat(float(&at));
                // The shortest section over it, where sections overlap.
                let section = p
                    .sections
                    .iter()
                    .filter(|s| s.at_exact() <= at && at < s.at_exact() + s.length_exact())
                    .min_by_key(|s| s.length_exact())
                    .map(|s| s.id.as_str());
                json!({
                    "id": m.id,
                    "at": value_json(&m.at.to_value()),
                    "bar": bar,
                    "beat": beat,
                    "section": section,
                    "text": m.text,
                    "playing": crate::map::sounding(p, self.dir(), float(&at), &|loc| self.reference(&root, loc)),
                })
            })
            .collect();
        json!({"markers": markers})
    }

    /// `daw map`: the song as a grid of tracks by cells of `per` (a number of
    /// bars, `bar` or `beat`), from beat `from` until beat `to`, of the
    /// tracks named, with a row a lane when `lanes`.
    pub fn map(&self, per: Option<&Json>, from: Option<&Json>, to: Option<&Json>, tracks: &[String], lanes: bool) -> Result<Json> {
        let bar = self.project().session.meter().bar_f64();
        let per = match per {
            None => bar,
            Some(Json::String(s)) if s == "bar" => bar,
            Some(Json::String(s)) if s == "beat" => 1.0,
            Some(j) => {
                let bars = beat_arg(j).map_err(|_| format!("--per takes a number of bars, bar or beat, not {j}"))?;
                num_traits::ToPrimitive::to_f64(&bars).unwrap_or(f64::NAN) * bar
            }
        };
        let beat = |j: Option<&Json>| -> Result<Option<f64>> {
            j.map(|j| beat_arg(j).map(|b| num_traits::ToPrimitive::to_f64(&b).unwrap_or(f64::NAN))).transpose()
        };
        let options = crate::map::Options {
            per,
            from: beat(from)?.unwrap_or(0.0),
            to: beat(to)?,
            tracks: tracks.to_vec(),
            lanes,
        };
        let root = self.doc.tree();
        crate::map::map(&self.doc.project, &self.dir, &options, &|loc| self.reference(&root, loc))
    }

    /// `daw get PATH`: part of the song in its saved form, each list item led by
    /// the reference commands use for it.
    pub fn get(&self, path: &str) -> Result<Json> {
        let full = self.doc.tree();
        let loc = tree::resolve(&full, path, self.hosted)?;
        let saved = tree::attach(&self.doc.project.dump(true), &self.doc.handles);
        let exists = {
            let mut n = Some(&saved);
            for s in &loc {
                n = n.and_then(|x| match (x, s) {
                    (Node::Map(m), tree::Step::Key(k)) => m.get(k.as_str()),
                    (Node::List(items), tree::Step::Index(i)) => items.get(*i).map(|i| &i.node),
                    _ => None,
                });
            }
            n
        };
        let node = exists.unwrap_or_else(|| tree::get(&full, &loc));
        Ok(self.view(node, &full, &loc))
    }

    /// `daw note list`: the notes of a note clip, or of each clip of a MIDI
    /// track, each with its name and the song beat it starts on. `from` and
    /// `to` keep the notes that start from one song beat until another, and
    /// the clips that have such notes.
    /// Writes the notes of a note clip that play as a MIDI file at `file`:
    /// a note outside the clip is left out, and one that lasts past its end
    /// is shortened to it.
    pub fn export_midi(&self, clip: &str, file: &str) -> Result<Json> {
        let p = &self.doc.project;
        let root = self.doc.tree();
        let loc = tree::resolve(&root, clip, self.hosted)?;
        let (t, c) = match loc.as_slice() {
            [tree::Step::Key(k), tree::Step::Index(t), tree::Step::Key(c), tree::Step::Index(i)] if k == "tracks" && c == "clips" => (*t, *i),
            _ => return Err(format!("{clip} is not a note clip")),
        };
        let track = &p.tracks[t];
        let c = track.midi.as_ref().and_then(|m| m.clips.get(c)).ok_or_else(|| format!("{clip} is not a note clip"))?;
        let length = c.length_exact();
        let (mut outside, mut shortened) = (0, 0);
        let mut notes: Vec<(&str, crate::midi_file::FileNote)> = Vec::new();
        for n in &c.notes {
            if !c.plays(n) {
                outside += 1;
                continue;
            }
            let at = n.at_exact();
            let mut duration = n.duration_exact();
            if &at + &duration > length {
                duration = &length - &at;
                shortened += 1;
            }
            let note = crate::midi_file::FileNote { pitch: n.pitch as u8, at, duration, velocity: n.velocity as u8 };
            notes.push((n.id.as_str(), note));
        }
        if notes.is_empty() {
            return Err(format!("Clip {} has no notes that play, so there is nothing to write", c.id));
        }
        notes.sort_by(|(_, a), (_, b)| a.at.cmp(&b.at).then(a.pitch.cmp(&b.pitch)));
        let file_notes: Vec<_> = notes.iter().map(|(_, n)| n.clone()).collect();
        // The song's tempo where the clip plays, from the clip's start.
        let map = p.tempo_map();
        let start = c.at_exact();
        let mut tempo = vec![(num_rational::BigRational::from_integer(0.into()), map.tempo_at_exact(&start))];
        tempo.extend(map.steps().iter().filter(|s| s.beat > start && s.beat < &start + &length).map(|s| (&s.beat - &start, s.bpm)));
        let written = crate::midi_file::write(&file_notes, &track.id, &tempo, p.session.meter());
        std::fs::write(file, &written.bytes).map_err(|e| format!("{file}: {e}"))?;
        let mut left_out = Map::new();
        if outside > 0 {
            left_out.insert("notes outside the clip".into(), json!(outside));
        }
        let mut adjusted = Map::new();
        if shortened > 0 {
            adjusted.insert("notes shortened to the clip's end".into(), json!(shortened));
        }
        if !written.rounded.is_empty() {
            adjusted.insert("notes rounded to the nearest tick".into(), json!(written.rounded.len()));
        }
        if written.nested > 0 {
            adjusted.insert("notes inside a longer one of their pitch, read back with its length".into(), json!(written.nested));
        }
        Ok(json!({
            "file": file,
            "clip": tree::path_text(&root, &loc),
            "notes": written.notes,
            "ticks_per_beat": crate::midi_file::TICKS_PER_BEAT,
            "left_out": left_out,
            "adjusted": adjusted,
            "rounded": written.rounded.iter().map(|i| notes[*i].0).collect::<Vec<_>>(),
        }))
    }

    /// With `text`, each clip's notes as note text on `grid` beats a cell,
    /// 1/4 unless given, and `off_grid`, the refs of the notes the grid
    /// could not hold.
    pub fn notes(&self, path: &str, from: Option<&Json>, to: Option<&Json>, text: bool, grid: Option<&Json>) -> Result<Json> {
        let p = &self.doc.project;
        let root = self.doc.tree();
        // A track may be named by its ID alone.
        let loc = match tree::resolve(&root, path, self.hosted) {
            Err(e) if !path.contains('.') && !path.starts_with('@') => tree::resolve(&root, &format!("tracks.{path}"), false).map_err(|_| e)?,
            other => other?,
        };
        let (ti, only) = match loc.as_slice() {
            [tree::Step::Key(k), tree::Step::Index(t)] if k == "tracks" => (*t, None),
            [tree::Step::Key(k), tree::Step::Index(t), tree::Step::Key(c), tree::Step::Index(i)] if k == "tracks" && c == "clips" => (*t, Some(*i)),
            _ => return Err(format!("{path} is not a MIDI track or a note clip")),
        };
        let t = &p.tracks[ti];
        let midi = t.midi.as_ref().ok_or_else(|| format!("{} is not a MIDI track", t.id))?;
        let beat = |j: Option<&Json>| j.map(beat_arg).transpose();
        let (from, to) = (beat(from)?, beat(to)?);
        let grid = match grid {
            Some(g) => beat_arg(g)?,
            None => num_rational::BigRational::new(1.into(), 4.into()),
        };
        let sampler = midi.sampler();
        let mut clips = Vec::new();
        for (ci, c) in midi.clips.iter().enumerate() {
            if only.is_some_and(|i| i != ci) {
                continue;
            }
            let clip_loc = [
                tree::Step::Key("tracks".into()),
                tree::Step::Index(ti),
                tree::Step::Key("clips".into()),
                tree::Step::Index(ci),
            ];
            let (at, length) = (c.at_exact(), c.length_exact());
            let mut notes = Vec::new();
            let mut kept = Vec::new();
            for (ni, n) in c.notes.iter().enumerate() {
                let song_at = &at + n.at_exact();
                if from.as_ref().is_some_and(|f| &song_at < f) || to.as_ref().is_some_and(|t| &song_at >= t) {
                    continue;
                }
                let note_loc = [clip_loc.to_vec(), vec![tree::Step::Key("notes".into()), tree::Step::Index(ni)]].concat();
                kept.push(n.clone());
                let mut row = json!({
                    "ref": self.reference(&root, &note_loc),
                    "id": n.id,
                    "pitch": n.pitch,
                    "name": aaw_model::rules::note_name(n.pitch).unwrap_or_default(),
                    "at": beat_json(&n.at_exact()),
                    "duration": beat_json(&n.duration_exact()),
                    "velocity": n.velocity,
                    "song_at": beat_json(&song_at),
                });
                if !c.plays(n) {
                    row["outside"] = json!(true);
                }
                if let Some(s) = sampler {
                    row["pad"] = json!(s.entry(n.pitch).map(|m| m.pad.as_str()));
                }
                notes.push(row);
            }
            if only.is_none() && notes.is_empty() && (from.is_some() || to.is_some()) {
                continue;
            }
            let mut clip = json!({
                "ref": self.reference(&root, &clip_loc),
                "path": tree::path_text(&root, &clip_loc),
                "id": c.id,
                "at": beat_json(&at),
                "length_beats": beat_json(&length),
                "notes": notes,
            });
            if text {
                let printed = aaw_model::note_text::print(&kept, &grid, &p.session.meter().bar());
                clip["text"] = json!(printed.text);
                clip["off_grid"] = json!(printed.off_grid.iter().map(|i| notes[*i]["ref"].clone()).collect::<Vec<_>>());
            }
            clips.push(clip);
        }
        let mut out = json!({
            "track": t.id,
            "instrument": midi.instrument.as_ref().map(|i| i.kind()),
            "clips": clips,
        });
        if text {
            out["grid"] = beat_json(&grid);
        }
        Ok(out)
    }

    fn view(&self, node: &Node, full: &Node, loc: &[tree::Step]) -> Json {
        match node {
            Node::Leaf(_) => node_json(node),
            Node::Map(m) => Json::Object(
                m.iter()
                    .map(|(k, n)| {
                        let child = [loc.to_vec(), vec![tree::Step::Key(k.clone())]].concat();
                        (k.clone(), self.view(n, full, &child))
                    })
                    .collect(),
            ),
            Node::List(items) => Json::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let child = [loc.to_vec(), vec![tree::Step::Index(i)]].concat();
                        match self.view(&item.node, full, &child) {
                            Json::Object(m) => {
                                let mut out = Map::new();
                                out.insert("ref".into(), json!(self.reference(full, &child)));
                                out.extend(m);
                                Json::Object(out)
                            }
                            other => other,
                        }
                    })
                    .collect(),
            ),
        }
    }
}

/// An exact beat as JSON: an integer, an exact decimal or a fraction.
/// A beat a command was given: a number or a fraction such as `"1/3"`.
fn beat_arg(j: &Json) -> Result<num_rational::BigRational> {
    let b = match json_value(j)? {
        aaw_model::value::Value::Int(n) => aaw_model::Beat::Int(n),
        aaw_model::value::Value::Float(f) => aaw_model::Beat::Float(f),
        aaw_model::value::Value::Str(s) => aaw_model::Beat::Str(s),
        _ => return Err(format!("{j} is not a beat")),
    };
    aaw_model::beat(&b)
}

fn beat_json(x: &num_rational::BigRational) -> Json {
    node_json(&Node::Leaf(crate::command::beat_value(x)))
}

/// A model value as JSON.
pub fn value_json(v: &aaw_model::value::Value) -> Json {
    node_json(&Node::Leaf(v.clone()))
}

/// A row's summary with its name and its color after its ID, where it has
/// them.
fn with_name(row: Json, name: &Option<String>, color: &Option<String>) -> Json {
    let Json::Object(map) = &row else {
        return row;
    };
    let mut out = serde_json::Map::new();
    for (k, v) in map {
        out.insert(k.clone(), v.clone());
        if k == "id" {
            if let Some(name) = name {
                out.insert("name".into(), json!(name));
            }
            if let Some(color) = color {
                out.insert("color".into(), json!(color));
            }
        }
    }
    Json::Object(out)
}
