//! Commands: every change to the song, and the transport, history and reading
//! requests a host answers. Edits are small changes to the song tree; the
//! session validates the whole song after each one and applies it only if valid.
//!
//! Commands are JSON objects tagged by `op`, the form they take over the socket,
//! in `batch` files and in the change log. Objects added by a command take their
//! fields from the command's other keys, e.g.
//! `{"op": "clip.add", "track": "drums", "length_beats": 4, "at": 8}`.

use crate::tree::{self, Item, Loc, Node, Step};
use aaw_model::value::Value;
use aaw_model::Beat;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as Json};

pub type Fields = Map<String, Json>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    User,
    Agent,
    External,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::User => "user",
            Origin::Agent => "agent",
            Origin::External => "external",
        }
    }
}

/// A field that may be given as null, which is not the same as left out:
/// `Some(None)` for null, `None` for absent (with `#[serde(default)]`).
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// A second of an audio clip's file pinned to a beat of the session by
/// `tempo.follow`: bar `bar` of the file's beat map, counted on as the map
/// counts it, and beat `beat` of that bar's `beats`, both from 1.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Pin {
    pub seconds: f64,
    pub bar: i64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub beat: i64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub beats: i64,
}

/// A warp marker given to `audio.warp`: the clip's beat, counted from its
/// start and before it when negative, and the second of its file pinned
/// there; without `seconds`, an added marker pins the second playing there now.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WarpPin {
    pub beat: Json,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

fn one() -> i64 {
    1
}

fn is_one(x: &i64) -> bool {
    *x == 1
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "op")]
pub enum Command {
    // Values
    #[serde(rename = "set")]
    Set { path: String, value: Json },
    #[serde(rename = "toggle")]
    Toggle { path: String },
    #[serde(rename = "remove")]
    Remove { path: String },

    // Tracks and returns
    #[serde(rename = "track.add")]
    TrackAdd {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "track.remove")]
    TrackRemove { track: String },
    #[serde(rename = "track.rename")]
    TrackRename { track: String, to: String },
    /// Moves a track to `index` among the tracks, counting after it is
    /// taken out, and with `group` puts it in that group, or with null
    /// takes it to the master. With a group and no index it goes after the
    /// group's last track, or, leaving groups for one it was in, after the
    /// last track of the group it leaves; the song is checked once, after
    /// both.
    #[serde(rename = "track.move")]
    TrackMove {
        track: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
        group: Option<Option<String>>,
    },
    /// Freezes a track: what its instrument, inserts and their lanes make,
    /// rendered before its fader over the whole song to `frozen/TRACK.wav`
    /// at the song's rate, which plays in their place until
    /// `track.unfreeze`. While it is frozen, an edit of its clips, pads,
    /// instrument, effects or their lanes, of the samples they name, or of
    /// the tempo, the rate or the
    /// stretcher is refused; the fader, pan, mute, solo, sends and their
    /// lanes are live. A frozen track renders again from its content.
    #[serde(rename = "track.freeze")]
    TrackFreeze { track: String },
    /// Unfreezes a track: its content plays again. The file is left.
    #[serde(rename = "track.unfreeze")]
    TrackUnfreeze { track: String },
    #[serde(rename = "return.add")]
    ReturnAdd {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "return.remove")]
    ReturnRemove {
        #[serde(rename = "return")]
        id: String,
    },
    #[serde(rename = "return.rename")]
    ReturnRename {
        #[serde(rename = "return")]
        id: String,
        to: String,
    },
    #[serde(rename = "return.move")]
    ReturnMove {
        #[serde(rename = "return")]
        id: String,
        index: usize,
    },
    /// A group of the tracks and groups named, whose tracks are moved
    /// together to where the first of them is; a track or group in another
    /// group leaves it. `group` among the fields puts the new group in one.
    #[serde(rename = "group.add")]
    GroupAdd {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        groups: Vec<String>,
        #[serde(flatten)]
        fields: Fields,
    },
    /// Removes a group; its tracks and groups go to its own group, or to
    /// the master.
    #[serde(rename = "group.remove")]
    GroupRemove { group: String },
    /// Renames a group and the tracks' and groups' `group` naming it.
    #[serde(rename = "group.rename")]
    GroupRename { group: String, to: String },
    /// Moves a group with every track under it to `index` among the tracks,
    /// counting after they are taken out, and with `parent` puts it in that
    /// group, or with null takes it to the master; without an index, as
    /// `track.move` places a track.
    #[serde(rename = "group.move")]
    GroupMove {
        group: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
        parent: Option<Option<String>>,
    },
    /// Colors every track under a group, in the groups within it too, with
    /// the color the group is drawn in: its own, or the default by its
    /// place. The groups within keep theirs.
    #[serde(rename = "group.color-tracks")]
    GroupColorTracks { group: String },

    // Clips
    #[serde(rename = "clip.add")]
    ClipAdd {
        track: String,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "clip.move")]
    ClipMove {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Json>,
    },
    #[serde(rename = "clip.duplicate")]
    ClipDuplicate {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Json>,
        /// A note clip copy's ID; without one it is given the next free one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// How many copies, one after another; one when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        times: Option<Json>,
    },
    #[serde(rename = "clip.remove")]
    ClipRemove { clip: String },
    /// Sets a note clip's length; its notes stay where they are. On a looped
    /// audio clip, how long it plays.
    #[serde(rename = "clip.resize")]
    ClipResize { clip: String, length_beats: Json },
    /// Loops a note clip or an audio clip: its first `loop_beats` play again
    /// and again until its end. `off` or null plays it once again. An audio
    /// clip's length is `length`, or its current length.
    #[serde(rename = "clip.loop")]
    ClipLoop {
        clip: String,
        loop_beats: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<Json>,
    },
    /// Deactivates a clip, or activates it again: a note clip or an audio
    /// clip. A deactivated clip stays where it is and plays
    /// nothing.
    #[serde(rename = "clip.active")]
    ClipActive { clip: String, active: bool },
    /// Colors a clip, a note clip or an audio clip, with one of the named
    /// colors; none takes its own color away, and it takes its track's.
    #[serde(rename = "clip.color")]
    ClipColor { clip: String, color: Option<String> },
    /// Moves a note clip's start, its end or both to a song beat. Its notes
    /// stay where they are in the song: those the start passes are kept,
    /// before the clip, and do not play.
    #[serde(rename = "clip.trim")]
    ClipTrim {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Json>,
    },
    /// Makes one clip of two or more clips of one track that plays what they
    /// played. Note clips become one note clip from the first's start to the
    /// last's end, holding every note that played, loops unrolled; audio
    /// clips join only where they meet and are one music: the same file
    /// played on from where the one before leaves. The first clip is the one kept, with its ID and reference.
    #[serde(rename = "clip.join")]
    ClipJoin { clips: Vec<String> },
    /// Makes two clips of one at a beat inside it; they play as the one did.
    /// A note clip's note across the beat is held to it on the left and the
    /// rest starts the right clip, which gets the next free ID; an audio clip
    /// as `audio.split` splits it. A looped clip's halves keep the loop, the right
    /// starting as far into it as the cut is.
    #[serde(rename = "clip.split")]
    ClipSplit { clip: String, at: Json },

    // Notes of note clips
    /// Adds notes to a note clip: `notes`, a list of notes, or one note from
    /// the command's other keys.
    #[serde(rename = "note.add")]
    NoteAdd {
        clip: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<Fields>,
        #[serde(flatten)]
        fields: Fields,
    },
    /// Writes the notes `text` describes, a token a cell on a grid with rows
    /// as voices (daw describe midi, text), into a note clip from `at` beats
    /// after its start, 0 unless given, each cell `grid` beats, 1/4 unless
    /// given. With `replace`, the clip's notes that start within the span
    /// the text covers go first. A text past the clip's end makes the clip
    /// long enough.
    #[serde(rename = "note.write")]
    NoteWrite {
        clip: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grid: Option<Json>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
    },
    #[serde(rename = "note.set")]
    NoteSet {
        note: String,
        #[serde(flatten)]
        fields: Fields,
    },
    /// Moves notes later, or earlier for a negative `by`, by exact beats. A
    /// clip in `notes` stands for all of its notes.
    #[serde(rename = "note.move")]
    NoteMove { notes: Vec<String>, by: Json },
    /// Moves notes up, or down for a negative `by`, by semitones.
    #[serde(rename = "note.transpose")]
    NoteTranspose { notes: Vec<String>, by: i64 },
    /// Moves notes' starts onto the nearest line of `grid`, beats counted
    /// from their clip's start as the piano roll draws them, 1/4 (a sixteenth
    /// note) unless given: all the way, or `strength` percent of the way.
    /// Lengths stay. A clip in `notes` stands for all of its notes.
    #[serde(rename = "note.quantize")]
    NoteQuantize {
        notes: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grid: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength: Option<i64>,
    },
    #[serde(rename = "note.remove")]
    NoteRemove { notes: Vec<String> },

    // MIDI files
    /// Reads a MIDI file of one part into a note clip at `at`, 0 unless
    /// given: on `track`, a MIDI track, or else on a new MIDI track named
    /// after the file, at `index` among the tracks or last. The song grows
    /// to hold the clip. The reply counts what the file has that the song
    /// does not hold.
    #[serde(rename = "midi.import")]
    MidiImport {
        file: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },

    // Instruments of MIDI tracks
    /// Attaches or replaces a MIDI track's instrument; null removes it. The
    /// notes are not touched.
    #[serde(rename = "instrument.set")]
    InstrumentSet { track: String, instrument: Json },
    /// Maps a note or a range of notes to a pad of a MIDI track's sampler:
    /// `notes`, `pad` and `pitched`.
    #[serde(rename = "instrument.map")]
    InstrumentMap {
        track: String,
        #[serde(flatten)]
        fields: Fields,
    },

    // The Synth
    /// Attaches the plain saw, or the patch `patch` names, to a MIDI track,
    /// or makes a new MIDI track with it, at `index` among the tracks or
    /// last.
    #[serde(rename = "synth.add")]
    SynthAdd {
        track: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        patch: Option<String>,
    },
    /// Loads a patch into a MIDI track: the patch's `synth` mapping takes
    /// the instrument's place whole, and the notes stay. `patch` is a
    /// patch's name, a saved patch's or a factory one's, or a `.yaml` file.
    #[serde(rename = "patch.load")]
    PatchLoad { track: String, patch: String },
    /// Saves a MIDI track's synth to the library as a patch named `name`,
    /// with a description and tags, and names the song's patch after it.
    /// Over a patch already saved under that name only with `replace`.
    #[serde(rename = "patch.save")]
    PatchSave {
        track: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tags: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
    },
    /// Sets fields of a MIDI track's synth by their paths in the patch, as
    /// one step: `values` maps each path to its value, null removing an
    /// oscillator, an LFO or a macro.
    #[serde(rename = "synth.set")]
    SynthSet { track: String, values: Fields },
    /// Adds an entry to the synth's matrix, or changes the amount of the
    /// entry with that source and target; `remove` takes it out.
    #[serde(rename = "synth.mod")]
    SynthMod {
        track: String,
        source: String,
        target: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        amount: Option<Json>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remove: bool,
    },

    // Audio clips
    #[serde(rename = "audio.add")]
    AudioAdd {
        track: String,
        #[serde(flatten)]
        fields: Fields,
    },
    /// Moves a clip to another beat, another track or both. Its audio moves
    /// with it, and it keeps its handle.
    #[serde(rename = "audio.move")]
    AudioMove {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Json>,
    },
    /// Makes two clips of one at a beat inside it; they play as the one did.
    #[serde(rename = "audio.split")]
    AudioSplit { clip: String, at: Json },
    /// Moves a clip's start or end to a beat, keeping its audio where it is.
    #[serde(rename = "audio.trim")]
    AudioTrim {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Json>,
    },
    /// Crossfades a clip with the one before it on its track: that one fades
    /// out over `ms` under this one, which starts `lead_ms` before its beat.
    #[serde(rename = "audio.crossfade")]
    AudioCrossfade {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        in_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead_ms: Option<f64>,
    },
    /// An audio clip's warp markers, seconds of its file pinned to its beats
    /// counted from its start: `markers` all of them, or one `add`ed (at the
    /// second playing there unless given), `move`d to another second or
    /// `remove`d, or `clear` to unwarp it. A clip without markers is first
    /// given the two its playing implies, at its start and its end, and
    /// loses its `source_bpm` to them.
    #[serde(rename = "audio.warp")]
    AudioWarp {
        clip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        markers: Option<Vec<WarpPin>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        add: Option<WarpPin>,
        #[serde(default, rename = "move", skip_serializing_if = "Option::is_none")]
        moved: Option<WarpPin>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remove: Option<Json>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        clear: bool,
    },
    /// Removes the beats from `from` to `to` of a track's audio clips, moves
    /// what follows earlier to close the gap, and crossfades the join.
    #[serde(rename = "audio.cut")]
    AudioCut {
        track: String,
        from: Json,
        to: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        in_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead_ms: Option<f64>,
    },

    // Pads
    #[serde(rename = "pad.add")]
    PadAdd {
        track: String,
        pad: String,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "pad.set")]
    PadSet {
        track: String,
        pad: String,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "pad.remove")]
    PadRemove { track: String, pad: String },

    // Effects
    #[serde(rename = "effect.add")]
    EffectAdd {
        owner: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "effect.remove")]
    EffectRemove { effect: String },
    /// Moves an effect to `index` of its chain, or with `owner` into another
    /// chain at `index`: a rack of the chain, the chain out of a rack, or
    /// another row's chain or a rack of it. The lanes on it follow, to the
    /// row it lands on; an id the chain has is numbered.
    #[serde(rename = "effect.move")]
    EffectMove {
        effect: String,
        index: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    #[serde(rename = "effect.bypass")]
    EffectBypass { effect: String, bypass: bool },
    /// Adds a saved rack to a chain, at `index` or its end, as one rack
    /// device named for it, with its effects inside; or with `flat`, and
    /// into a rack or a patch, its effects laid in the chain, each keeping
    /// its ID unless the chain has it, when a number is added. A
    /// compressor's or a gate's sidechain is kept when the chain is a track's, a
    /// group's or a return's and it names another track of the song, and
    /// dropped otherwise. `rack` is a rack's name or slug, or a `.yaml` file.
    #[serde(rename = "rack.load")]
    RackLoad {
        owner: String,
        rack: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        flat: bool,
    },
    /// Wraps effects of one chain in a new rack where the first of them
    /// was, in their order, the lanes on them following; `name` and `id`
    /// are the rack's. The rack is what the command makes.
    #[serde(rename = "rack.wrap")]
    RackWrap {
        effects: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Lays a rack's effects out in its chain where it was, each bypassed
    /// if the rack was, the lanes on them following; an id the chain has
    /// is numbered. The effects are what the command makes.
    #[serde(rename = "rack.unwrap")]
    RackUnwrap { effect: String },
    /// Saves a MIDI track's instrument with its chain to the library as an
    /// instrument rack named `name`, the files its sampler's pads play
    /// named by their place in the project. Over one already saved under
    /// that name only with `replace`. The song does not change.
    #[serde(rename = "instrument.rack.save")]
    InstrumentRackSave {
        track: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tags: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
    },
    /// Loads an instrument rack onto a MIDI track: its samples brought into
    /// the project where the song does not have them, its instrument in
    /// place of the track's, and its effects as one rack device first in
    /// the track's chain, as one step. `rack` is a name or slug, or a
    /// `.yaml` file.
    #[serde(rename = "instrument.rack.load")]
    InstrumentRackLoad { track: String, rack: String },
    /// Saves a chain to the library as a rack named `name`, with a
    /// description and tags. Over a rack already saved under that name only
    /// with `replace`. The song does not change.
    #[serde(rename = "rack.save")]
    RackSave {
        owner: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tags: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
    },

    // Sends
    /// A send of a track or a group, which `track` names.
    #[serde(rename = "send.set")]
    SendSet {
        track: String,
        to: String,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "send.remove")]
    SendRemove { track: String, to: String },

    // Automation
    #[serde(rename = "lane.set")]
    LaneSet { owner: String, param: String, points: Json },
    #[serde(rename = "lane.remove")]
    LaneRemove { owner: String, param: String },
    #[serde(rename = "point.add")]
    PointAdd {
        owner: String,
        param: String,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "point.set")]
    PointSet {
        point: String,
        #[serde(flatten)]
        fields: Fields,
    },
    #[serde(rename = "point.remove")]
    PointRemove { point: String },

    // Ranges of beats across tracks
    /// Puts a copy of the beats from `start` for `length` at `to`, with the
    /// clips, audio, automation and sections in them, over what is there;
    /// `insert` opens time for it instead. `tracks` limits it to some
    /// tracks, whose lanes go with them. Clips across an edge are cut there.
    #[serde(rename = "range.copy")]
    RangeCopy {
        start: Json,
        length: Json,
        to: Json,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        insert: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
    },
    /// Opens `length` empty beats at `at`: everything from there moves
    /// later, and the song grows.
    #[serde(rename = "range.insert")]
    RangeInsert {
        at: Json,
        length: Json,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
    },
    /// Removes the beats from `start` for `length` and closes the gap: the
    /// song shrinks.
    #[serde(rename = "range.delete")]
    RangeDelete {
        start: Json,
        length: Json,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
    },
    /// Removes what is in the beats from `start` for `length`; nothing moves.
    #[serde(rename = "range.clear")]
    RangeClear {
        start: Json,
        length: Json,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
    },
    /// Puts a range the app's Copy took over the beats at `at`, on the
    /// tracks it came from or from `track` down: the whole length is
    /// replaced, beats that held nothing too.
    #[serde(rename = "range.paste")]
    RangePaste {
        copied: Json,
        at: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<String>,
    },

    // Sections
    #[serde(rename = "section.add")]
    SectionAdd { id: String, at: Json, length_beats: Json },
    /// Moves a section's label to `at`; with `with_content`, its beats too,
    /// over what is there.
    #[serde(rename = "section.move")]
    SectionMove {
        section: String,
        at: Json,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_content: bool,
    },
    /// Removes a section's label; with `with_content`, its beats too, as
    /// `range.delete` does.
    #[serde(rename = "section.remove")]
    SectionRemove {
        section: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_content: bool,
    },
    /// The section and what is under it again at `to`, or right after it,
    /// pushing what follows later; the copy is named `id`, or after the
    /// section.
    #[serde(rename = "section.duplicate")]
    SectionDuplicate {
        section: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },

    // The song's tempo
    /// The song's tempo from beat `at` on, at `bpm`: a step of the master's
    /// tempo lane, added or changed, which everything placed in beats
    /// follows. At beat 0 of a song without a lane it is the song's one
    /// tempo. A lane left with one tempo goes, and that tempo is the song's.
    #[serde(rename = "tempo.set")]
    TempoSet { at: Json, bpm: f64 },
    /// Takes out the step of the tempo at beat `at`: the tempo before it holds on.
    #[serde(rename = "tempo.remove")]
    TempoRemove { at: Json },
    /// Goes back to one tempo, the one at beat 0: the tempo lane goes.
    #[serde(rename = "tempo.clear")]
    TempoClear,
    /// The tempo lane written from an audio clip's beats, `pins` of its file
    /// (a beat map's downbeats, or its beats), so that each falls on its bar
    /// and beat of the session, and the clip moved so its first pin is on bar
    /// `bar` (the first its lead-in fits before, unless given). The clip plays
    /// at its own speed: one with `source_bpm` or a loop is refused. `bpm` is
    /// the tempo before the first pin. A step within 0.05 BPM of the one
    /// before is left out. With `keep_time`, everything else placed in beats
    /// moves to the beat that sounds at the second it sounds at now, and the
    /// tempo before the first pin is fitted so the clip stays where it sounds.
    #[serde(rename = "tempo.follow")]
    TempoFollow {
        clip: String,
        pins: Vec<Pin>,
        bpm: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<i64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_time: bool,
    },

    // Markers
    /// A note at a beat, the person's as they listen: "too busy". Without
    /// `at` it lands where the song is playing, which a host fills in.
    #[serde(rename = "marker.add")]
    MarkerAdd {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Json>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
        /// Without one it is given the next free `mN`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    #[serde(rename = "marker.move")]
    MarkerMove { marker: String, at: Json },
    #[serde(rename = "marker.text")]
    MarkerText { marker: String, text: String },
    /// Removes the markers named, or with `all` every one.
    #[serde(rename = "marker.remove")]
    MarkerRemove {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        markers: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },

    // Whole-document edits
    #[serde(rename = "apply")]
    Apply {
        patch: Json,
        /// What the patch does, for the change log and undo.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Makes the song a saved version again, as one edit. The song as it
    /// was is saved first as "Before NAME" unless it is a version already.
    #[serde(rename = "version.restore")]
    VersionRestore { name: String },
    #[serde(rename = "batch")]
    Batch {
        commands: Vec<Command>,
        /// What the batch does as a whole, for the change log and undo.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },

    // History
    #[serde(rename = "undo")]
    Undo,
    #[serde(rename = "redo")]
    Redo,

    // Transport
    #[serde(rename = "play")]
    Play {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Json>,
    },
    #[serde(rename = "stop")]
    Stop,
    /// Plays a note now through a MIDI track's Synth and the track's chain,
    /// outside the timeline and the undo history: `pitch` a MIDI number or
    /// a name such as `C4`, `velocity` 1 to 127 (100 unless given) and
    /// `length_beats` how long it is held (1 unless given), and `replace`
    /// whether the track's earlier previews are let go first, each through
    /// its release, so one is heard at a time (false unless given: they
    /// sound together, as a chord on the keys). Monitoring, as the
    /// metronome is: never an edit of the song.
    #[serde(rename = "note.preview")]
    NotePreview {
        track: String,
        pitch: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length_beats: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace: Option<bool>,
    },
    /// Holds a note through a MIDI track's instrument until `note.off` lets
    /// it go: a key of the typing keyboard, or `daw note on`. `pitch` a MIDI
    /// number or a name, `velocity` 1 to 127 (100 unless given). A note of
    /// the same pitch already held on the track is let go first. While the
    /// track records, the note and its end are taken into the clip the
    /// recording makes, at the beat being heard. Never an edit itself.
    #[serde(rename = "note.on")]
    NoteOn {
        track: String,
        pitch: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity: Option<i64>,
    },
    /// Lets go the notes of `pitch` held on the track by `note.on`, each
    /// through its release; nothing happens for a pitch not held.
    #[serde(rename = "note.off")]
    NoteOff { track: String, pitch: Json },
    /// Monitoring only; never an edit of the song.
    #[serde(rename = "metronome")]
    Metronome { enabled: bool },
    /// Arms a track to record when recording starts, or disarms it: an
    /// audio track from its `input`, a MIDI track with an instrument the
    /// notes played through it by `note.on`. Host state, as the loop is:
    /// not saved, never an edit.
    #[serde(rename = "arm")]
    Arm { track: String, armed: bool },
    /// Arms the tracks named, if any, and records every armed track: the
    /// metronome counts `count_in` bars in from the start position (1
    /// unless given, 0 for none), then the song plays and each take is
    /// taken from the track's input, a device or the song's own sound, or
    /// from the notes played through a MIDI track, until `record.stop`,
    /// `stop` or the end of the loop. The end makes one edit: the takes as
    /// samples and audio clips, and note clips, from the start position.
    #[serde(rename = "record.start")]
    RecordStart {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count_in: Option<u32>,
    },
    /// Ends the recording, the song playing on, and adds the takes to the
    /// song as one undoable edit.
    #[serde(rename = "record.stop")]
    RecordStop,
    /// Captures a sound from an input with no track, for the agent panel's
    /// Record Audio and a quick capture: `input` part of an input device's
    /// name or `default` for the audio settings' input, which it is when
    /// left out, `channels` counted from 1 (the first unless given), into
    /// `file`, a path under the project's folder unless absolute, which
    /// must not exist. Drained every tick until `capture.stop`; while the
    /// song plays, the beat the first frame was heard against is kept.
    /// Never an edit of the song.
    #[serde(rename = "capture.start")]
    CaptureStart {
        file: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        channels: Vec<i64>,
    },
    /// Ends the capture: the sound written at the song's rate as a 32-bit
    /// float WAV, reported in the reply's `captured`; with `discard`
    /// nothing is written.
    #[serde(rename = "capture.stop")]
    CaptureStop {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        discard: bool,
    },
    /// The devices the host plays and records through and its buffer, each
    /// kept as it is when left out: `output` and `input` part of a device's
    /// name, ignoring case, or `default` for the system's; `buffer` in
    /// frames. An open output is opened again at the same beat. Never an
    /// edit of the song.
    #[serde(rename = "audio")]
    Audio {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        buffer: Option<u32>,
    },
    #[serde(rename = "locate")]
    Locate { at: Json },
    /// Without `start` and `length`, turns the loop off.
    #[serde(rename = "loop")]
    Loop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<Json>,
    },

    // Reading and host control
    #[serde(rename = "inspect")]
    Inspect,
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "changes")]
    Changes {
        #[serde(default)]
        since: u64,
    },
    #[serde(rename = "get")]
    Get {
        #[serde(default)]
        path: String,
    },
    /// The notes of a note clip, or of a MIDI track's clips, with their names
    /// and song beats; `from` and `to` keep those that start in a range of
    /// song beats. With `text`, each clip's notes as note text too, a token
    /// a cell of `grid` beats, 1/4 unless given, and which notes the grid
    /// could not hold.
    #[serde(rename = "notes")]
    Notes {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Json>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        text: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grid: Option<Json>,
    },
    /// The song as a grid of tracks by bars: where each plays, the same
    /// music under the same letter, and clips that sound at once. `per` is
    /// a number of bars a cell, `bar` or `beat`; `from` and `to` are beats;
    /// `tracks` keeps those tracks; `lanes` adds a row a lane.
    #[serde(rename = "map")]
    Map {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        per: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Json>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lanes: bool,
    },
    /// The markers, each with the bar it is in, the section over it and the
    /// clips sounding there.
    #[serde(rename = "markers")]
    Markers,
    /// The song's tempo steps, each with its bar, beat, second and tempo.
    /// The versions saved in the project's `versions/` folder, oldest
    /// first, and whether the song is one of them now.
    #[serde(rename = "version.list")]
    VersionList,
    #[serde(rename = "tempo.list")]
    TempoList,
    /// Writes the notes of a note clip that play as a MIDI file at `file`.
    #[serde(rename = "midi.export")]
    MidiExport { clip: String, file: String },
    /// What the person has selected in the app, as references; `status` reports
    /// it. It is host state like the loop: not saved, and not a change.
    #[serde(rename = "select")]
    Select {
        #[serde(default)]
        items: Vec<String>,
    },
    /// Whether the project's window is the one in front in the app; `status`
    /// and `daw projects` report it. Host state, as the selection is.
    #[serde(rename = "front")]
    Front { front: bool },
    /// Moves the project's folder to `to`, an absolute path where nothing is
    /// yet, and names the song after it. The host carries on at the new path
    /// with its history, and still answers at the old one.
    #[serde(rename = "project.move")]
    Move { to: String },
    /// Copies the project's folder to `to` and carries on in the copy, named
    /// after it; the original stays as it was. The host still answers at the
    /// original's path until that is released.
    #[serde(rename = "project.copy")]
    Copy { to: String },
    /// Stops answering for a path the project had before it was saved under
    /// another name, so that the project there can be opened.
    #[serde(rename = "project.release")]
    Release { project: String },
    /// Writes the song in canonical form.
    #[serde(rename = "fmt")]
    Fmt,
    /// Saves the song as it is now under a name, in the project's
    /// `versions/` folder, to go back to with `version.restore`. `render`
    /// saves a render's song instead, and `export` names the file exported
    /// from it, which the version's record keeps.
    #[serde(rename = "version.save")]
    VersionSave {
        name: String,
        /// Saves over a version of the same name.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replace: bool,
        /// A render's folder: its song is saved, with its ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        render: Option<String>,
        /// The file exported from the render, whose name and hash are kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        export: Option<String>,
    },
    /// Saves and shuts the host down.
    #[serde(rename = "close")]
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Edit,
    History,
    Transport,
    Read,
    Host,
}

impl Command {
    pub fn kind(&self) -> Kind {
        use Command::*;
        match self {
            Undo | Redo => Kind::History,
            Play { .. } | Stop | Locate { .. } | Loop { .. } | Metronome { .. } | NotePreview { .. } | Audio { .. } => Kind::Transport,
            NoteOn { .. } | NoteOff { .. } => Kind::Transport,
            Arm { .. } | RecordStart { .. } | RecordStop | CaptureStart { .. } | CaptureStop { .. } => Kind::Transport,
            Inspect | Status | Changes { .. } | Get { .. } | Notes { .. } | Map { .. } | Markers | TempoList | MidiExport { .. } | VersionList => {
                Kind::Read
            }
            Select { .. } | Front { .. } | Move { .. } | Copy { .. } | Release { .. } | Fmt | Close | VersionSave { .. } => Kind::Host,
            _ => Kind::Edit,
        }
    }

    pub fn op(&self) -> String {
        match serde_json::to_value(self) {
            Ok(Json::Object(m)) => m.get("op").and_then(Json::as_str).unwrap_or_default().to_string(),
            _ => String::new(),
        }
    }

    pub fn json(&self) -> Json {
        serde_json::to_value(self).expect("commands serialize")
    }
}

impl Kind {
    /// The kind of command an op names, as `Command::kind` gives it.
    pub fn of(op: &str) -> Kind {
        match op {
            "undo" | "redo" => Kind::History,
            "play" | "stop" | "locate" | "loop" | "metronome" | "note.preview" | "note.on" | "note.off" | "audio" => Kind::Transport,
            "arm" | "record.start" | "record.stop" | "capture.start" | "capture.stop" => Kind::Transport,
            "inspect" | "status" | "changes" | "get" | "notes" | "map" | "markers" | "tempo.list" | "midi.export" | "version.list" => Kind::Read,
            "select" | "front" | "project.move" | "project.copy" | "project.release" | "fmt" | "close" | "version.save" => Kind::Host,
            _ => Kind::Edit,
        }
    }
}

/// The JSON Schema of the commands, made from the enum: one alternative an
/// op, with its keys. `daw describe batch` is made from it.
pub fn schema() -> Json {
    serde_json::to_value(schemars::schema_for!(Command)).expect("the schema serializes")
}

/// Every op with its alternative in `schema()`, in the enum's order.
pub fn ops() -> Vec<(String, Json)> {
    let schema = schema();
    let alternatives = schema["oneOf"].as_array().cloned().unwrap_or_default();
    alternatives
        .into_iter()
        .filter_map(|a| Some((a["properties"]["op"]["const"].as_str()?.to_string(), a)))
        .collect()
}

/// Whether a batch takes the op: the edits, apply aside, which replaces
/// the whole song, and range.paste, whose copy only the app's Copy writes:
/// an agent copies a range with range.copy.
pub fn batchable(op: &str) -> bool {
    Kind::of(op) == Kind::Edit && op != "apply" && op != "version.restore" && op != "range.paste"
}

/// The commands of a batch file's list. Each is checked before it is read:
/// an op a batch does not take, or a key its op does not have, is refused
/// with the nearest one, rather than the op refused among all of them or
/// the key ignored.
pub fn batch_commands(list: Json) -> Result<Vec<Command>> {
    let Json::Array(items) = list else {
        return Err("A batch is a JSON list of commands, or an object with commands and a label".into());
    };
    let ops = ops();
    let names: Vec<&str> = ops.iter().map(|(op, _)| op.as_str()).filter(|op| batchable(op)).collect();
    items
        .into_iter()
        .enumerate()
        .map(|(n, item)| {
            let place = |e: String| format!("command {n}: {e}");
            let op = item.get("op").and_then(Json::as_str).ok_or_else(|| place("an object with an op is wanted".into()))?.to_string();
            let op = op.as_str();
            let Some((_, alternative)) = ops.iter().find(|(o, _)| o == op) else {
                let near = names
                    .iter()
                    .find(|o| op.ends_with(&format!(".{o}")))
                    .map(|o| o.to_string())
                    .or_else(|| aaw_model::hint::nearest(op, &names));
                let near = near.map_or_else(String::new, |o| format!("did you mean `{o}`? "));
                return Err(place(format!("`{op}` is not an op; {near}daw describe batch lists them")));
            };
            if !batchable(op) {
                return Err(place(format!("a batch does not take `{op}`; run its command on its own")));
            }
            if alternative.get("additionalProperties").is_none() {
                let keys: Vec<&str> =
                    alternative["properties"].as_object().into_iter().flatten().map(|(k, _)| k.as_str()).filter(|k| *k != "op").collect();
                for key in item.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).filter(|k| *k != "op") {
                    if !keys.contains(&key) {
                        let takes = keys.join(", ");
                        return Err(place(match aaw_model::hint::nearest(key, &keys) {
                            Some(k) => format!("`{key}` is not a key of {op}; did you mean `{k}`? It takes {takes}"),
                            None => format!("`{key}` is not a key of {op}, which takes {takes}"),
                        }));
                    }
                }
            }
            serde_json::from_value(item).map_err(|e| place(format!("{op}: {e}")))
        })
        .collect()
}

/// A command applied to a tree: what changed, for the log and the reply.
#[derive(Default)]
pub struct Outcome {
    pub label: String,
    /// The objects the command created, by handle.
    pub made: Vec<u64>,
    /// A `set`'s readable path and previous value.
    pub path: Option<String>,
    pub before: Option<Json>,
    /// Changes the command made to keep references valid.
    pub also: Vec<String>,
    /// What the reply says besides, such as what a MIDI file had that the
    /// song does not hold.
    pub report: Map<String, Json>,
}

/// Applies edits to a tree. Created objects get handles at once.
pub struct Edit<'a> {
    pub root: &'a mut Node,
    /// Whether `@N` handles may be used in paths.
    pub handles: bool,
    pub next: &'a mut u64,
    /// Who is editing, for what an edit writes outside the song.
    pub origin: Origin,
    /// The project's folder, for an edit that reads or writes its files.
    pub dir: Option<std::path::PathBuf>,
    pub(crate) also: Vec<String>,
}

pub(crate) type Result<T> = std::result::Result<T, String>;

pub fn json_value(j: &Json) -> Result<Value> {
    aaw_model::json_value(&j.to_string()).map_err(|e| e.to_string())
}

pub(crate) fn to_json(v: &Value) -> Json {
    match v {
        Value::None => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(n) => serde_json::from_str(&n.to_string()).unwrap_or(Json::Null),
        Value::Float(f) => serde_json::Number::from_f64(*f).map_or(Json::Null, Json::Number),
        Value::Str(s) => Json::String(s.clone()),
        Value::List(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Dict(d) => Json::Object(
            d.iter()
                .map(|(k, v)| (k.as_str().unwrap_or_default().to_string(), to_json(v)))
                .collect(),
        ),
        Value::Bytes(_) | Value::Other(_) => Json::Null,
    }
}

/// A tree value as JSON, in insertion order.
pub fn node_json(n: &Node) -> Json {
    to_json(&n.value())
}

fn short(j: &Json) -> String {
    let s = j.to_string();
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(59).collect::<String>())
    } else {
        s
    }
}

/// A `set`'s label: the path, the value before it if there was one, and the new one.
pub fn set_label(path: &str, before: Option<&Json>, value: &Json) -> String {
    match before {
        Some(b) => format!("Set {path}: {} → {}", short(b), short(value)),
        None => format!("Set {path}: {}", short(value)),
    }
}

fn beat_of(v: &Value) -> Option<Beat> {
    match v {
        Value::Int(n) => Some(Beat::Int(n.clone())),
        Value::Float(f) => Some(Beat::Float(*f)),
        Value::Str(s) => Some(Beat::Str(s.clone())),
        _ => None,
    }
}

/// The exact beat a leaf holds, if it holds one: a note's may be negative.
/// Why the tempo lane's first step stays where it is.
const OPENING_STEP: &str = "The tempo step at beat 0 is the song's opening tempo: it stays at beat 0, its tempo can change, and removing the lane (daw tempo clear) goes back to one tempo";

/// A tempo lane's points, each holding unless it says otherwise: a step.
fn held(points: &Json) -> Json {
    let mut points = points.clone();
    if let Some(list) = points.as_array_mut() {
        for p in list.iter_mut().filter_map(Json::as_object_mut) {
            p.entry("curve").or_insert_with(|| Json::String("hold".into()));
        }
    }
    points
}

pub(crate) fn exact(n: Option<&Node>) -> Option<BigRational> {
    match n {
        Some(Node::Leaf(v)) => beat_of(v).and_then(|b| aaw_model::signed_beat(&b).ok()),
        _ => None,
    }
}

/// A beat written as an integer, an exact decimal or a fraction string.
pub fn beat_value(x: &BigRational) -> Value {
    if x.is_integer() {
        return Value::Int(x.to_integer());
    }
    let f = num_traits::ToPrimitive::to_f64(x).unwrap_or(f64::NAN);
    if aaw_model::signed_beat(&Beat::Float(f)).ok().as_ref() == Some(x) {
        Value::Float(f)
    } else {
        Value::Str(aaw_model::fraction_str(x))
    }
}

pub(crate) fn number(n: Option<&Node>) -> Option<f64> {
    match n {
        Some(Node::Leaf(Value::Float(f))) => Some(*f),
        Some(Node::Leaf(Value::Int(i))) => num_traits::ToPrimitive::to_f64(i),
        _ => None,
    }
}

pub(crate) fn set(node: &mut Node, key: &str, value: Value) {
    if let Some(map) = node.map_mut() {
        map.insert(key.to_string(), Node::Leaf(value));
    }
}

/// A written note as a note's fields.
fn note_fields(n: &aaw_model::note_text::Written) -> Fields {
    let beat = |x: &BigRational| node_json(&Node::Leaf(beat_value(x)));
    let mut f = Fields::new();
    f.insert("pitch".into(), Json::from(n.pitch));
    f.insert("at".into(), beat(&n.at));
    f.insert("duration".into(), beat(&n.duration));
    if n.velocity != 100 {
        f.insert("velocity".into(), Json::from(n.velocity));
    }
    f
}

/// A beat given to a command, exactly.
pub(crate) fn beat_at(j: &Json) -> Result<BigRational> {
    let value = json_value(j)?;
    beat_of(&value)
        .and_then(|b| aaw_model::beat(&b).ok())
        .ok_or_else(|| format!("{} is not a beat", short(j)))
}

/// A number of beats to move by, exactly, which may be negative: `-1/48`.
pub(crate) fn offset_at(j: &Json) -> Result<BigRational> {
    let negated = match j {
        Json::String(t) => t.trim().strip_prefix('-').map(|rest| Json::String(rest.to_string())),
        Json::Number(n) if n.as_f64().is_some_and(|x| x < 0.0) => {
            Some(serde_json::from_str(n.to_string().trim_start_matches('-')).map_err(|e| e.to_string())?)
        }
        _ => None,
    };
    match negated {
        Some(rest) => Ok(-beat_at(&rest)?),
        None => beat_at(j),
    }
}

pub(crate) fn beat_text(x: &BigRational) -> String {
    short(&to_json(&beat_value(x)))
}

/// An audio clip's place: the beat it is at, the seconds of its file it plays,
/// and how many of those seconds go by in a beat.
/// How near, in beats, a beat is to an audio clip's end to be its end: the
/// end comes from seconds, through floats.
pub(crate) const END_EPS: f64 = 1e-6;

pub(crate) struct Span {
    pub(crate) at: BigRational,
    pub(crate) start: f64,
    pub(crate) end: Option<f64>,
    /// How long its file is, in seconds, when the edit could read it: where
    /// a clip without an end, or with one past it, stops.
    pub(crate) file: Option<f64>,
    per_beat: f64,
    /// The song's tempo map, for a clip without a tempo of its own in a
    /// song whose tempo changes: its file plays at its own speed through it.
    map: Option<(std::sync::Arc<aaw_model::TempoMap>, f64)>,
    /// A looped clip's loop and its length on the timeline.
    pub(crate) every: Option<BigRational>,
    pub(crate) length: Option<BigRational>,
    /// How far into its loop a looped clip starts.
    pub(crate) offset: BigRational,
    /// A warped clip's markers: its file's seconds pinned to its beats,
    /// whatever the song's tempo.
    pub(crate) warp: Option<aaw_model::warp::Warp>,
}

impl Span {
    pub(crate) fn of(clip: &Node, map: &std::sync::Arc<aaw_model::TempoMap>) -> Result<Span> {
        let at = exact(clip.get("at")).ok_or("An audio clip has no beat")?;
        // A clip with a tempo of its own follows the session's, so a beat of
        // the session is a beat of its file; one transposed by repitching
        // plays its file faster as its pitch goes up.
        let repitch = match clip.get("stretch") {
            Some(Node::Leaf(Value::Str(s))) if s.as_str() != "repitch" => 1.0,
            _ => 2f64.powf(number(clip.get("transpose")).unwrap_or(0.0) / 12.0),
        };
        let own = number(clip.get("source_bpm"));
        let tempo = map.tempo_at_exact(&at);
        let per_beat = 60.0 / own.unwrap_or(tempo) * repitch;
        let stepped = (own.is_none() && map.constant_tempo().is_none()).then(|| (map.clone(), repitch));
        Ok(Span {
            at,
            start: number(clip.get("source_start_seconds")).unwrap_or(0.0),
            end: number(clip.get("source_end_seconds")),
            file: None,
            per_beat,
            map: stepped,
            every: exact(clip.get("loop_beats")),
            length: exact(clip.get("length_beats")),
            offset: exact(clip.get("loop_offset_beats")).unwrap_or_default(),
            warp: Span::warp_of(clip),
        })
    }

    /// A clip's warp markers, when it has them and they are one.
    pub(crate) fn warp_of(clip: &Node) -> Option<aaw_model::warp::Warp> {
        let points = clip
            .get("warp")?
            .items()
            .iter()
            .map(|m| Some((offset_at(&node_json(m.node.get("beat")?)).ok()?, number(m.node.get("seconds"))?)))
            .collect::<Option<Vec<_>>>()?;
        aaw_model::warp::Warp::new(points).ok()
    }

    /// The seconds of the file that play on a beat.
    pub(crate) fn source(&self, beat: &BigRational) -> f64 {
        if let Some(w) = &self.warp {
            return w.seconds_at(&(beat - &self.at));
        }
        if let Some((map, repitch)) = &self.map {
            let (at, to) = (num_traits::ToPrimitive::to_f64(&self.at).unwrap_or(0.0), num_traits::ToPrimitive::to_f64(beat).unwrap_or(f64::NAN));
            return self.start + map.seconds_between(at, to) * repitch;
        }
        let beats = num_traits::ToPrimitive::to_f64(&(beat - &self.at)).unwrap_or(f64::NAN);
        self.start + beats * self.per_beat
    }

    /// The second of its file the clip stops at: its end, and no later than
    /// its file's; None when it plays to the end of a file of unknown length.
    pub(crate) fn stop(&self) -> Option<f64> {
        match (self.end, self.file) {
            (Some(end), Some(file)) => Some(end.min(file)),
            (end, file) => end.or(file),
        }
    }

    /// The beat the clip ends on: where it stops, or where its file does,
    /// when that is before its start; None when it plays to the end of a
    /// file of unknown length.
    pub(crate) fn end_beat(&self) -> Option<BigRational> {
        if let Some(length) = &self.length {
            return Some(&self.at + length);
        }
        if let Some(w) = &self.warp {
            let beats = w.beat_at(self.stop()?.max(self.start)).max(0.0);
            return Some(&self.at + BigRational::from_float(beats)?);
        }
        let seconds = (self.stop()? - self.start).max(0.0);
        if let Some((map, repitch)) = &self.map {
            let at = num_traits::ToPrimitive::to_f64(&self.at).unwrap_or(0.0);
            let beats = map.beat_after(at, seconds / repitch) - at;
            return Some(&self.at + BigRational::from_float(beats)?);
        }
        Some(&self.at + BigRational::from_float(seconds / self.per_beat)?)
    }

    /// Whether `beat` is inside the clip, before its end: a beat a float's
    /// width from the end is the end, so a cut there leaves no sliver.
    pub(crate) fn before_end(&self, beat: &BigRational) -> bool {
        self.end_beat().is_none_or(|end| num_traits::ToPrimitive::to_f64(&(end - beat)).is_some_and(|d| d > END_EPS))
    }

    /// How far into its loop the clip is at `at`, when it loops every `every`.
    pub(crate) fn into_loop(&self, at: &BigRational, every: &BigRational) -> BigRational {
        into_loop(&self.at, &self.offset, at, every)
    }
}

/// How far into its loop a clip at `start`, which starts `offset` into a
/// loop of `every` beats, is at `at`: what a cut there starts the right half
/// with, or a start trimmed to there.
pub(crate) fn into_loop(start: &BigRational, offset: &BigRational, at: &BigRational, every: &BigRational) -> BigRational {
    let x = at - start + offset;
    let wraps = (&x / every).floor();
    x - wraps * every
}

/// Sets a looped clip's `loop_offset_beats`, leaving none for 0, its default.
pub(crate) fn set_offset(node: &mut Node, offset: &BigRational) {
    if let Some(m) = node.map_mut() {
        if offset.is_zero() {
            m.shift_remove("loop_offset_beats");
        } else {
            m.insert("loop_offset_beats".into(), Node::Leaf(beat_value(offset)));
        }
    }
}

fn map_node(fields: &Fields) -> Result<Node> {
    Ok(Node::new(&json_value(&Json::Object(fields.clone()))?))
}

/// A new object with the lists and maps it has when empty, so that later
/// commands of the same batch can add to them: a clip to a track just added.
fn with_empty(fields: &Fields, lists: &[&str], maps: &[&str]) -> Result<Node> {
    let mut node = map_node(fields)?;
    let map = node.map_mut().expect("an object");
    for key in lists {
        map.entry(key.to_string()).or_insert_with(|| Node::List(Vec::new()));
    }
    for key in maps {
        map.entry(key.to_string()).or_insert_with(|| Node::Map(indexmap::IndexMap::new()));
    }
    Ok(node)
}

/// A lane parameter's effect reference and the rest: `effects.REF.REST`.
fn effect_ref(param: &str) -> Option<(&str, &str)> {
    let rest = param.strip_prefix("effects.")?;
    rest.split_once('.')
}

fn index_ref(r: &str) -> Option<usize> {
    (!r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
        .then(|| r.parse().ok())
        .flatten()
}

impl<'a> Edit<'a> {
    pub fn new(root: &'a mut Node, handles: bool, next: &'a mut u64) -> Self {
        Edit {
            root,
            handles,
            next,
            origin: Origin::Agent,
            also: Vec::new(),
            dir: None,
        }
    }

    pub fn by(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    /// Tells the edit where the project's files are.
    pub fn in_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.dir = Some(dir);
        self
    }

    fn fresh(&mut self) -> u64 {
        *self.next += 1;
        *self.next
    }

    pub(crate) fn at(&self, path: &str) -> Result<Loc> {
        tree::resolve(self.root, path, self.handles)
    }

    pub(crate) fn node(&self, loc: &[Step]) -> &Node {
        tree::get(self.root, loc)
    }

    pub(crate) fn node_mut(&mut self, loc: &[Step]) -> &mut Node {
        tree::get_mut(self.root, loc)
    }

    pub(crate) fn text(&self, loc: &[Step]) -> String {
        tree::path_text(self.root, loc)
    }

    /// An effect of a chain or a MIDI effect of a MIDI track: its owner,
    /// which list it is in, `effects` or `midi_effects`, and its place.
    /// The slug of a MIDI effect of the person's own that an `effect.add`'s
    /// fields name by its type, or as `device` with a name.
    fn midi_device(&self, fields: &Map<String, Json>) -> Option<String> {
        let slug = match fields.get("type").and_then(Json::as_str)? {
            "device" => fields.get("name").and_then(Json::as_str)?,
            k if aaw_model::EFFECT_TYPES.contains(&k) || aaw_model::MIDI_EFFECT_TYPES.contains(&k) => return None,
            k => k,
        };
        crate::devices::find(self.dir.as_deref(), slug).ok().filter(|d| d.midi()).map(|d| d.manifest.slug)
    }

    fn effect_member(&self, path: &str) -> Result<(Loc, &'static str, usize)> {
        let loc = self.at(path)?;
        match loc.as_slice() {
            [owner @ .., Step::Key(k), Step::Index(i)] if k == "effects" => Ok((owner.to_vec(), "effects", *i)),
            [owner @ .., Step::Key(k), Step::Index(i)] if k == "midi_effects" => Ok((owner.to_vec(), "midi_effects", *i)),
            _ => Err(format!("{path} is not an effect")),
        }
    }

    /// The location of an item in a list named `list`, e.g. a clip in `clips`.
    fn member(&self, path: &str, list: &str, what: &str) -> Result<(Loc, usize)> {
        let loc = self.at(path)?;
        match loc.as_slice() {
            [owner @ .., Step::Key(k), Step::Index(i)] if k == list => Ok((owner.to_vec(), *i)),
            _ => Err(format!("{path} is not {what}")),
        }
    }

    pub(crate) fn list(&mut self, owner: &[Step], key: &str) -> Result<&mut Vec<Item>> {
        let name = self.text(owner);
        self.node_mut(owner)
            .get_mut(key)
            .and_then(Node::items_mut)
            .ok_or_else(|| format!("{name} has no {key}"))
    }

    pub(crate) fn insert(&mut self, owner: &[Step], key: &str, index: Option<usize>, node: Node) -> Result<u64> {
        let handle = self.fresh();
        let list = self.list(owner, key)?;
        let index = index.unwrap_or(list.len());
        if index > list.len() {
            return Err(format!("{key} index {index} is past the end ({} items)", list.len()));
        }
        list.insert(index, Item { handle, node });
        Ok(handle)
    }

    pub(crate) fn take(&mut self, owner: &[Step], key: &str, index: usize) -> Result<Item> {
        Ok(self.list(owner, key)?.remove(index))
    }

    /// Sets or, for null, removes each field of a map node.
    fn merge(&mut self, loc: &[Step], fields: &Fields) -> Result<()> {
        let mut values = Vec::new();
        for (k, v) in fields {
            values.push((k.clone(), if v.is_null() { None } else { Some(Node::new(&json_value(v)?)) }));
        }
        let name = self.text(loc);
        let map = self
            .node_mut(loc)
            .map_mut()
            .ok_or_else(|| format!("{name} is not an object"))?;
        for (k, v) in values {
            match v {
                Some(n) => {
                    map.insert(k, n);
                }
                None => {
                    map.shift_remove(&k);
                }
            }
        }
        Ok(())
    }

    /// A chain's owner: a track, a group, a return, the master, a MIDI
    /// track's synth, whose patch has a chain of its own, or a rack in one
    /// of their chains.
    fn owner(&self, path: &str) -> Result<Loc> {
        let loc = self.at(path)?;
        if self.node(&loc).get("effects").is_none() || self.lane_owner(&loc).is_none() {
            return Err(format!("{path} is not a track, group, return, master, synth or rack"));
        }
        Ok(loc)
    }

    /// Whether a chain owner is a rack.
    fn is_rack(&self, owner: &[Step]) -> bool {
        matches!(owner, [.., Step::Key(e), Step::Index(_)] if e == "effects") && self.node(owner).field("type") == Some("rack")
    }

    /// Whether a chain owner is a Synth's patch.
    fn is_synth(&self, owner: &[Step]) -> bool {
        matches!(owner, [.., Step::Key(i), Step::Key(s)] if i == "instrument" && s == "synth")
    }

    /// Where the lanes on a chain owner's effects live, and the prefixes
    /// they address the chain by: an owner's own lanes as
    /// `effects.REF.FIELD`, for a synth the track's as
    /// `instrument.effects.REF.FIELD`, and for a rack its chain's owner's
    /// through the rack, by its id and by its index, as
    /// `effects.RACK.effects.REF.FIELD`. The first prefix is the one a
    /// lane is written with.
    fn lane_owner(&self, owner: &[Step]) -> Option<(Loc, Vec<String>)> {
        if self.node(owner).get("automation").is_some() {
            return Some((owner.to_vec(), vec![String::new()]));
        }
        match owner {
            [track @ .., Step::Key(i), Step::Key(s)] if i == "instrument" && s == "synth" => Some((track.to_vec(), vec!["instrument.".into()])),
            [chain @ .., Step::Key(e), Step::Index(i)] if e == "effects" && self.node(owner).field("type") == Some("rack") => {
                let (lane_owner, outer) = self.lane_owner(chain)?;
                let mut prefixes = Vec::new();
                for p in &outer {
                    if let Some(id) = self.node(owner).field("id").filter(|id| !id.is_empty()) {
                        prefixes.push(format!("{p}effects.{id}."));
                    }
                    prefixes.push(format!("{p}effects.{i}."));
                }
                Some((lane_owner, prefixes))
            }
            _ => None,
        }
    }

    pub(crate) fn track(&self, id: &str) -> Result<Loc> {
        self.at(&format!("tracks.{id}"))
    }

    /// Rewrites or removes an owner's lanes on effects after its chain changes:
    /// `index` maps old effect positions to new ones, None where removed.
    /// A synth's chain is automated from its track, as `instrument.effects`.
    fn remap_lanes(&mut self, owner: &[Step], index: impl Fn(usize) -> Option<usize>, removed_id: Option<&str>) -> Result<()> {
        let (lane_owner, prefixes) = self.lane_owner(owner).ok_or_else(|| format!("{} has no chain", self.text(owner)))?;
        let name = self.text(&lane_owner);
        let lanes = self.list(&lane_owner, "automation")?;
        let mut notes = Vec::new();
        lanes.retain_mut(|lane| {
            let Some(param) = lane.node.field("param").map(str::to_string) else {
                return true;
            };
            let Some((prefix, own)) = prefixes.iter().find_map(|p| param.strip_prefix(p.as_str()).map(|own| (p.as_str(), own))) else {
                return true;
            };
            let Some((r, rest)) = effect_ref(own) else {
                return true;
            };
            let target = match index_ref(r) {
                Some(i) => index(i).map(|j| format!("{prefix}effects.{j}.{rest}")),
                None if Some(r) == removed_id => None,
                None => return true,
            };
            match target {
                Some(p) if p == param => true,
                Some(p) => {
                    notes.push(format!("{name}: lane {param} is now {p}"));
                    *lane.node.get_mut("param").expect("param") = Node::Leaf(Value::Str(p));
                    true
                }
                None => {
                    notes.push(format!("{name}: removed lane {param}"));
                    false
                }
            }
        });
        self.also.extend(notes);
        Ok(())
    }

    /// Takes the lanes on the effects of a chain owner that `which` names
    /// by their reference, as the lanes address them, out of the owner's
    /// automation: each with its reference and the rest of its parameter
    /// after it, for `attach_lanes` to put back under another reference.
    fn detach_lanes(&mut self, owner: &[Step], which: &dyn Fn(&str) -> bool) -> Result<Vec<(Item, String, String)>> {
        let (lane_owner, prefixes) = self.lane_owner(owner).ok_or_else(|| format!("{} has no chain", self.text(owner)))?;
        let lanes = self.list(&lane_owner, "automation")?;
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for lane in lanes.drain(..) {
            let found = lane.node.field("param").and_then(|param| {
                let own = prefixes.iter().find_map(|p| param.strip_prefix(p.as_str()))?;
                let (r, rest) = effect_ref(own)?;
                which(r).then(|| (r.to_string(), rest.to_string()))
            });
            match found {
                Some((r, rest)) => taken.push((lane, r, rest)),
                None => kept.push(lane),
            }
        }
        *lanes = kept;
        Ok(taken)
    }

    /// Puts lanes `detach_lanes` took back into the automation of a chain
    /// owner, on the effect `reference` names there, with their parameters
    /// rewritten, each change noted.
    fn attach_lanes(&mut self, owner: &[Step], reference: &str, lanes: Vec<(Item, String, String)>) -> Result<()> {
        let (lane_owner, prefixes) = self.lane_owner(owner).ok_or_else(|| format!("{} has no chain", self.text(owner)))?;
        let name = self.text(&lane_owner);
        let prefix = prefixes.first().cloned().unwrap_or_default();
        let list = self.list(&lane_owner, "automation")?;
        let mut notes = Vec::new();
        for (mut lane, _, rest) in lanes {
            let was = lane.node.field("param").unwrap_or_default().to_string();
            let now = format!("{prefix}effects.{reference}.{rest}");
            if now != was {
                notes.push(format!("{name}: lane {was} is now {now}"));
                *lane.node.get_mut("param").expect("param") = Node::Leaf(Value::Str(now));
            }
            list.push(lane);
        }
        self.also.extend(notes);
        Ok(())
    }

    /// The ids of a chain owner's effects.
    fn chain_ids(&self, owner: &[Step]) -> Vec<String> {
        self.node(owner).get("effects").map(|e| e.items().iter().filter_map(|i| i.node.field("id")).map(str::to_string).collect()).unwrap_or_default()
    }

    /// Puts an item with its handle into a list at `index`, as `insert`
    /// does a new node.
    fn insert_item(&mut self, owner: &[Step], key: &str, index: usize, item: Item) -> Result<u64> {
        let handle = item.handle;
        let list = self.list(owner, key)?;
        if index > list.len() {
            return Err(format!("{key} index {index} is past the end ({} items)", list.len()));
        }
        list.insert(index, item);
        Ok(handle)
    }

    /// Moves effect `from` of one chain into another chain, of the same row
    /// or another, at `index`, the lanes on it following to the row it
    /// lands on and an id the chain has numbered: the chain it landed in,
    /// as it is afterwards, and where.
    fn move_between(&mut self, from_owner: &[Step], from: usize, to_owner: &[Step], index: usize) -> Result<(Loc, usize)> {
        self.lane_owner(from_owner).ok_or_else(|| format!("{} has no chain", self.text(from_owner)))?;
        self.lane_owner(to_owner).ok_or_else(|| format!("{} has no chain", self.text(to_owner)))?;
        let loc = [from_owner.to_vec(), vec![Step::Key("effects".into()), Step::Index(from)]].concat();
        if self.node(&loc).field("type") == Some("rack") {
            if self.is_rack(to_owner) {
                return Err("A rack holds no rack: unwrap it first".into());
            }
            if self.is_synth(to_owner) {
                return Err("A rack is not offered inside a patch: the patch's chain is the synth's own".into());
            }
        }
        let id = self.node(&loc).field("id").map(str::to_string);
        let detached = self.detach_lanes(from_owner, &|r| index_ref(r) == Some(from) || Some(r) == id.as_deref())?;
        let mut item = self.take(from_owner, "effects", from)?;
        self.remap_lanes(
            from_owner,
            |j| match j.cmp(&from) {
                std::cmp::Ordering::Less => Some(j),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(j - 1),
            },
            None,
        )?;
        // A rack of the same chain after the effect moved up one.
        let mut to_owner = to_owner.to_vec();
        if to_owner.len() == from_owner.len() + 2 && to_owner[..from_owner.len()] == *from_owner {
            if let Step::Index(k) = &mut to_owner[from_owner.len() + 1] {
                if *k > from {
                    *k -= 1;
                }
            }
        }
        let to_owner = &to_owner[..];
        let mut id = id;
        if let Some(had) = &id {
            let ids = self.chain_ids(to_owner);
            if ids.contains(had) {
                let fresh = numbered(had, &ids);
                self.also.push(format!("{}: effect {had} is {fresh} here, since the chain has {had}", self.text(to_owner)));
                if let Some(m) = item.node.map_mut() {
                    m.insert("id".into(), Node::Leaf(Value::str(&fresh)));
                }
                id = Some(fresh);
            }
        }
        let count = self.node(to_owner).get("effects").map_or(0, |e| e.items().len());
        let to = index.min(count);
        self.insert_item(to_owner, "effects", to, item)?;
        self.remap_lanes(to_owner, |j| Some(if j >= to { j + 1 } else { j }), None)?;
        let reference = id.unwrap_or_else(|| to.to_string());
        self.attach_lanes(to_owner, &reference, detached)?;
        Ok((to_owner.to_vec(), to))
    }

    /// A saved rack's effects as they go into a chain: an id the chain has
    /// numbered when `number_ids`, as laid-in effects need and a rack's own
    /// do not, and a compressor's or a gate's sidechain kept only where the song allows
    /// one and it names another track that is there. With what was changed.
    fn rack_effects(&self, owner: &[Step], effects: &[Value], number_ids: bool) -> Result<(Vec<Json>, Vec<String>)> {
        let name = self.text(owner);
        let chain_owner = match owner {
            [chain @ .., Step::Key(e), Step::Index(_)] if e == "effects" => chain.to_vec(),
            _ => owner.to_vec(),
        };
        let keyed = matches!(&chain_owner[..], [Step::Key(list), Step::Index(_)] if list == "tracks" || list == "groups" || list == "returns");
        let own_id = self.node(&chain_owner).field("id").map(str::to_string);
        let tracks: Vec<String> =
            self.root.get("tracks").map(|t| t.items().iter().filter_map(|i| i.node.field("id")).map(str::to_string).collect()).unwrap_or_default();
        let mut ids = if number_ids { self.chain_ids(owner) } else { Vec::new() };
        let mut notes = Vec::new();
        let mut out = Vec::new();
        for effect in effects {
            let mut fields = to_json(effect);
            let map = fields.as_object_mut().ok_or("an effect is a mapping")?;
            if number_ids {
                if let Some(id) = map.get("id").and_then(Json::as_str).map(str::to_string) {
                    if ids.contains(&id) {
                        let fresh = numbered(&id, &ids);
                        notes.push(format!("{name}: effect {id} of the rack is {fresh} here, since the chain has {id}"));
                        map.insert("id".into(), Json::String(fresh.clone()));
                        ids.push(fresh);
                    } else {
                        ids.push(id);
                    }
                }
            }
            if let Some(side) = map.get("sidechain").and_then(Json::as_str).map(str::to_string) {
                let allowed = keyed && tracks.contains(&side) && own_id.as_deref() != Some(side.as_str());
                if !allowed {
                    map.remove("sidechain");
                    let kind = map.get("type").and_then(Json::as_str).unwrap_or("compressor");
                    notes.push(format!("{name}: the rack's {kind} was keyed by {side}, which this chain cannot be; set its sidechain"));
                }
            }
            out.push(fields);
        }
        Ok((out, notes))
    }

    /// Adds a rack device named `name` with `effects` inside to a chain at
    /// `at`, its id the slug of the name, numbered when the chain has it:
    /// the device's handle.
    fn add_rack_device(&mut self, owner: &[Step], name: &str, effects: Vec<Json>, at: usize) -> Result<u64> {
        let ids = self.chain_ids(owner);
        let slug = crate::patches::slug(name);
        let id = if slug.is_empty() { "rack".to_string() } else { slug };
        let id = if ids.contains(&id) { numbered(&id, &ids) } else { id };
        let device = json!({"type": "rack", "id": id, "name": name, "effects": effects});
        let handle = self.insert(owner, "effects", Some(at), Node::new(&json_value(&device)?))?;
        self.remap_lanes(owner, |j| Some(if j >= at { j + 1 } else { j }), None)?;
        Ok(handle)
    }

    /// Removes lanes whose parameter is `param` exactly.
    fn drop_lanes(&mut self, owner: &[Step], param: &str) -> Result<()> {
        let name = self.text(owner);
        let lanes = self.list(owner, "automation")?;
        let before = lanes.len();
        lanes.retain(|l| l.node.field("param") != Some(param));
        if lanes.len() < before {
            self.also.push(format!("{name}: removed lane {param}"));
        }
        Ok(())
    }

    /// Every track, return and the master, as locations.
    fn owners(&self) -> Vec<Loc> {
        let mut out = self.senders();
        for i in 0..self.root.get("returns").map_or(0, |n| n.items().len()) {
            out.push(vec![Step::Key("returns".into()), Step::Index(i)]);
        }
        out.push(vec![Step::Key("master".into())]);
        out
    }

    /// Every channel that sends: the tracks, then the groups.
    fn senders(&self) -> Vec<Loc> {
        let mut out = Vec::new();
        for key in ["tracks", "groups"] {
            for i in 0..self.root.get(key).map_or(0, |n| n.items().len()) {
                out.push(vec![Step::Key(key.into()), Step::Index(i)]);
            }
        }
        out
    }

    /// The tracks in a group: the ones that name it.
    fn tracks_in(&self, group: &str) -> Vec<Loc> {
        self.naming("tracks", group)
    }

    /// The groups in a group: the ones that name it.
    fn groups_in(&self, group: &str) -> Vec<Loc> {
        self.naming("groups", group)
    }

    /// The returns in a group: the ones that name it.
    fn returns_in(&self, group: &str) -> Vec<Loc> {
        self.naming("returns", group)
    }

    /// The items of a list whose `group` is the one named.
    fn naming(&self, list: &str, group: &str) -> Vec<Loc> {
        (0..self.root.get(list).map_or(0, |n| n.items().len()))
            .map(|i| vec![Step::Key(list.into()), Step::Index(i)])
            .filter(|loc| self.node(loc).field("group") == Some(group))
            .collect()
    }

    /// Every track under a group: its own and those of the groups in it,
    /// in their order.
    fn tracks_under(&self, group: &str) -> Vec<Loc> {
        let mut groups: Vec<String> = vec![group.to_string()];
        let mut i = 0;
        while i < groups.len() {
            for loc in self.groups_in(&groups[i].clone()) {
                let id = self.node(&loc).field("id").unwrap_or_default().to_string();
                if !groups.contains(&id) {
                    groups.push(id);
                }
            }
            i += 1;
        }
        (0..self.root.get("tracks").map_or(0, |n| n.items().len()))
            .map(|i| vec![Step::Key("tracks".into()), Step::Index(i)])
            .filter(|loc| self.node(loc).field("group").is_some_and(|g| groups.iter().any(|x| x == g)))
            .collect()
    }

    /// A group's own group and the groups over that, the innermost first.
    fn group_path(&self, group: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut at = self.at(&format!("groups.{group}")).ok().and_then(|l| self.node(&l).field("group").map(str::to_string));
        while let Some(g) = at {
            if out.contains(&g) {
                break;
            }
            at = self.at(&format!("groups.{g}")).ok().and_then(|l| self.node(&l).field("group").map(str::to_string));
            out.push(g);
        }
        out
    }

    /// Sets or removes the `group` of the track or group at `loc`.
    fn regroup(&mut self, loc: &[Step], group: Option<&str>) {
        match group {
            Some(g) => self.set_leaf(loc, "group", Value::str(g)),
            None => {
                if let Some(m) = self.node_mut(loc).map_mut() {
                    m.shift_remove("group");
                }
            }
        }
    }

    /// Where tracks at `rows` go when they leave group `was` for group
    /// `to` and no index is given, counting after they are taken out:
    /// leaving for a group over the one they were in, after the last track
    /// of the outermost group they leave; else after the last track under
    /// `to`, or under the nearest group over it with tracks; else where
    /// they are (None).
    fn landing(&self, rows: &[usize], was: Option<&str>, to: Option<&str>) -> Option<usize> {
        if was == to {
            return None;
        }
        let mut path: Vec<String> = was.map(|w| std::iter::once(w.to_string()).chain(self.group_path(w)).collect()).unwrap_or_default();
        let after = |group: &str| -> Option<usize> {
            let under: Vec<usize> = self.tracks_under(group).iter().map(|l| index_of(l)).filter(|i| !rows.contains(i)).collect();
            under.last().map(|last| last + 1 - rows.iter().filter(|r| **r < *last).count())
        };
        match to {
            // Outward: `to` is on the path above `was`, or the master.
            _ if to.is_none_or(|t| path.iter().any(|g| g == t)) => {
                if let Some(t) = to {
                    let at = path.iter().position(|g| g == t).expect("on the path");
                    path.truncate(at);
                }
                let outermost = path.last()?;
                after(outermost).or(Some(rows[0]))
            }
            Some(t) => std::iter::once(t.to_string()).chain(self.group_path(t)).find_map(|g| after(&g)),
            None => unreachable!(),
        }
    }

    /// Takes the tracks at `rows` out and puts them back together, in
    /// their order, at `at` among the tracks left.
    fn place_tracks(&mut self, rows: &[usize], at: usize) -> Result<()> {
        let list = self.list(&[], "tracks")?;
        let left = list.len() - rows.len();
        if at > left {
            return Err(format!("tracks index {at} is past the end ({left} other tracks)"));
        }
        let mut sorted = rows.to_vec();
        sorted.sort_unstable();
        let mut taken: Vec<Item> = sorted.iter().rev().map(|&i| list.remove(i)).collect();
        taken.reverse();
        for (k, item) in taken.into_iter().enumerate() {
            list.insert(at + k, item);
        }
        Ok(())
    }

    /// A track or a group, by ID or handle: what a send belongs to.
    /// The ID of the row of `list` (tracks, groups or returns) that `r`
    /// names by its ID, handle or name; `r` itself where none answers, for
    /// the song's check to refuse.
    pub(crate) fn row_id(&self, list: &str, r: &str) -> String {
        self.at(&format!("{list}.{r}")).map_or_else(|_| r.to_string(), |l| self.name(&l))
    }

    /// A command's fields with a `group` that names a group by its name or
    /// handle given as the group's ID, as the song stores it.
    fn group_by_id(&self, fields: &Fields) -> Fields {
        let mut f = fields.clone();
        if let Some(g) = f.get("group").and_then(Json::as_str).map(str::to_string) {
            f.insert("group".into(), Json::String(self.row_id("groups", &g)));
        }
        f
    }

    /// The color the group with ID `id` is drawn in: its own, or the
    /// default by its place among the groups.
    fn group_shown_color(&self, id: &str) -> Option<String> {
        let groups = self.root.get("groups").map(Node::items).unwrap_or(&[]);
        let i = groups.iter().position(|g| g.node.field("id") == Some(id))?;
        Some(groups[i].node.field("color").unwrap_or(aaw_model::default_group_color(i)).to_string())
    }

    fn sender(&self, id: &str) -> Result<Loc> {
        self.track(id).or_else(|e| self.at(&format!("groups.{id}")).map_err(|_| e))
    }

    /// Removes the object at `loc`, with what refers to it where that is
    /// unambiguous: an effect's lanes, a send's lane, a return's sends.
    fn remove_at(&mut self, loc: &[Step]) -> Result<String> {
        let what = self.text(loc);
        match loc {
            [owner @ .., Step::Key(k), Step::Index(i)] => {
                let owner = owner.to_vec();
                let item = self.take(&owner, k, *i)?;
                match k.as_str() {
                    "effects" => {
                        let removed = *i;
                        let id = item.node.field("id").map(str::to_string);
                        self.remap_lanes(
                            &owner,
                            |j| match j.cmp(&removed) {
                                std::cmp::Ordering::Less => Some(j),
                                std::cmp::Ordering::Equal => None,
                                std::cmp::Ordering::Greater => Some(j - 1),
                            },
                            id.as_deref(),
                        )?;
                    }
                    "sends" => {
                        if let Some(to) = item.node.field("to") {
                            self.drop_lanes(&owner, &format!("sends.{to}.gain_db"))?;
                        }
                    }
                    "returns" => {
                        if let Some(id) = item.node.field("id").map(str::to_string) {
                            self.drop_sends(&id)?;
                        }
                    }
                    "groups" => {
                        // Its tracks, groups and returns go to its own group,
                        // or to the master again.
                        if let Some(id) = item.node.field("id").map(str::to_string) {
                            let parent = item.node.field("group").map(str::to_string);
                            for member in self.tracks_in(&id).into_iter().chain(self.groups_in(&id)).chain(self.returns_in(&id)) {
                                if let Some(m) = self.node_mut(&member).map_mut() {
                                    match &parent {
                                        Some(parent) => {
                                            m.insert("group".into(), Node::Leaf(Value::str(parent)));
                                        }
                                        None => {
                                            m.shift_remove("group");
                                        }
                                    }
                                }
                            }
                        }
                    }
                    "points" => {
                        // A lane needs a point; the last one takes the lane with it.
                        let lane = owner.clone();
                        if self.node(&lane).get("points").is_some_and(|p| p.items().is_empty()) {
                            if let [lane_owner @ .., Step::Key(_), Step::Index(l)] = lane.as_slice() {
                                let param = self.node(&lane).field("param").unwrap_or_default().to_string();
                                let lane_owner = lane_owner.to_vec();
                                self.take(&lane_owner, "automation", *l)?;
                                self.also.push(format!("{}: removed lane {param}, which had no points left", self.text(&lane_owner)));
                            }
                        }
                    }
                    _ => {}
                }
            }
            [owner @ .., Step::Key(k)] => {
                let owner = owner.to_vec();
                let map = self
                    .node_mut(&owner)
                    .map_mut()
                    .ok_or_else(|| format!("{what} cannot be removed"))?;
                map.shift_remove(k.as_str());
            }
            _ => return Err("The song itself cannot be removed".into()),
        }
        Ok(what)
    }

    fn drop_sends(&mut self, return_id: &str) -> Result<()> {
        for sender in self.senders() {
            let sends = self.list(&sender, "sends")?;
            if let Some(j) = sends.iter().position(|s| s.node.field("to") == Some(return_id)) {
                let loc = [sender.clone(), vec![Step::Key("sends".into()), Step::Index(j)]].concat();
                let what = self.remove_at(&loc)?;
                self.also.push(format!("removed {what}"));
            }
        }
        Ok(())
    }

    pub(crate) fn set_leaf(&mut self, loc: &[Step], key: &str, v: Value) {
        if let Some(m) = self.node_mut(loc).map_mut() {
            m.insert(key.to_string(), Node::Leaf(v));
        }
    }

    fn move_item(&mut self, owner: &[Step], key: &str, from: usize, to: usize) -> Result<()> {
        let list = self.list(owner, key)?;
        if to >= list.len() {
            return Err(format!("{key} index {to} is past the end ({} items)", list.len()));
        }
        let item = list.remove(from);
        list.insert(to, item);
        Ok(())
    }

    /// Where a point at `at` goes to keep a lane in time order: after points at
    /// or before it.
    fn point_slot(points: &[Item], at: Option<&BigRational>) -> usize {
        match at {
            Some(t) => points
                .iter()
                .position(|p| exact(p.node.get("at")).is_some_and(|x| &x > t))
                .unwrap_or(points.len()),
            None => points.len(),
        }
    }

    /// Whether a place in the song is the master's.
    fn is_master(loc: &[Step]) -> bool {
        matches!(loc, [Step::Key(k)] if k == "master")
    }

    /// Whether a lane is the master's tempo lane, whose points are steps.
    fn is_tempo_lane(&self, lane: &[Step]) -> bool {
        Self::is_master(&lane[..lane.len().saturating_sub(2)]) && self.node(lane).field("param") == Some(aaw_model::TEMPO_PARAM)
    }

    /// A tempo lane's steps after a point of it was added or moved: the
    /// first, the song's opening tempo, at beat 0 and alone there, as
    /// `daw tempo` writes it.
    fn check_tempo_steps(&self, lane: &[Step]) -> Result<()> {
        if !self.is_tempo_lane(lane) {
            return Ok(());
        }
        let ats: Vec<Option<BigRational>> = self.node(lane).get("points").map_or(&[][..], Node::items).iter().map(|p| exact(p.node.get("at"))).collect();
        match ats.as_slice() {
            [Some(first), ..] if !first.is_zero() => Err(OPENING_STEP.into()),
            [_, Some(second), ..] if second.is_zero() => {
                Err("Beat 0 has the song's opening tempo: change that step's tempo, or place a step after it".into())
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn lane(&self, owner: &[Step], param: &str) -> Option<usize> {
        self.node(owner)
            .get("automation")?
            .items()
            .iter()
            .position(|l| l.node.field("param") == Some(param))
    }

    /// Applies one edit command.
    pub fn run(&mut self, cmd: &Command) -> Result<Outcome> {
        use Command::*;
        let mut out = Outcome::default();
        match cmd {
            // The session renders the file and sets the field, or removes it.
            TrackFreeze { .. } | TrackUnfreeze { .. } => return Err("a freeze is the session's".into()),
            Set { path, value } => {
                if path == "session.length_beats" {
                    return Err("The length is the song's content: the next whole bar after the last clip, automation point or section, set after every edit. Place something where the song should reach".into());
                }
                let new = Node::new(&json_value(value)?);
                // A missing key of a map is added, e.g. a new pad; anything else
                // must exist.
                let loc = match self.at(path) {
                    Ok(loc) => loc,
                    Err(e) => {
                        let (parent_path, last) = path.rsplit_once('.').unwrap_or(("", path.as_str()));
                        let parent = self.at(parent_path)?;
                        if !matches!(self.node(&parent), Node::Map(_)) || last.starts_with('@') {
                            return Err(e);
                        }
                        [parent, vec![Step::Key(last.to_string())]].concat()
                    }
                };
                let before = match loc.split_last() {
                    Some((Step::Key(k), parent)) => {
                        let old = self.node(parent).get(k).map(node_json);
                        self.node_mut(parent).map_mut().expect("map").insert(k.clone(), new);
                        old
                    }
                    Some((Step::Index(i), parent)) => {
                        let parent = parent.to_vec();
                        let list = self.node_mut(&parent).items_mut().expect("list");
                        let old = node_json(&list[*i].node);
                        list[*i].node = new;
                        Some(old)
                    }
                    None => return Err("Set a field of the song, not the whole song; use apply".into()),
                };
                let path = self.text(&loc);
                out.label = set_label(&path, before.as_ref(), value);
                out.path = Some(path);
                out.before = before;
            }
            Toggle { path } => {
                let loc = self.at(path)?;
                let now = match self.node(&loc) {
                    Node::Leaf(Value::Bool(b)) => !b,
                    _ => return Err(format!("{path} is not a boolean")),
                };
                *self.node_mut(&loc) = Node::Leaf(Value::Bool(now));
                out.label = format!("Toggle {} to {now}", self.text(&loc));
            }
            Remove { path } => {
                let loc = self.at(path)?;
                out.label = format!("Remove {}", self.remove_at(&loc)?);
            }
            TrackAdd { id, index, fields } | ReturnAdd { id, index, fields } => {
                let (key, what) = match cmd {
                    TrackAdd { .. } => ("tracks", "track"),
                    _ => ("returns", "return"),
                };
                let mut f = Fields::new();
                f.insert("id".into(), Json::String(id.clone()));
                f.extend(self.group_by_id(fields));
                // A track made in a group takes the group's color as its
                // own, the one the group is drawn in, unless it is given one.
                if key == "tracks" && !f.contains_key("color") {
                    if let Some(color) = f.get("group").and_then(Json::as_str).and_then(|g| self.group_shown_color(g)) {
                        f.insert("color".into(), Json::String(color));
                    }
                }
                // A track is a MIDI track unless `type: audio` asks for an
                // audio track, which the song writes with no type.
                let node = match key {
                    "tracks" => match f.get("type").and_then(Json::as_str) {
                        None | Some("midi") => {
                            f.insert("type".into(), json!("midi"));
                            with_empty(&f, &["clips", "effects", "sends", "automation"], &[])?
                        }
                        Some("audio") => {
                            f.shift_remove("type");
                            with_empty(&f, &["audio", "effects", "sends", "automation"], &[])?
                        }
                        Some(other) => return Err(format!("A track's type is midi or audio, not {other}")),
                    },
                    _ => with_empty(&f, &["effects", "automation"], &[])?,
                };
                out.made.push(self.insert(&[], key, *index, node)?);
                out.label = format!("Add {what} {id}");
            }
            TrackRemove { track } => {
                let loc = self.track(track)?;
                out.label = format!("Remove {}", self.remove_at(&loc)?);
            }
            ReturnRemove { id } => {
                let loc = self.at(&format!("returns.{id}"))?;
                out.label = format!("Remove {}", self.remove_at(&loc)?);
            }
            GroupAdd { id, index, tracks: members, groups: inner, fields } => {
                let mut f = Fields::new();
                f.insert("id".into(), Json::String(id.clone()));
                f.extend(self.group_by_id(fields));
                let node = with_empty(&f, &["effects", "sends", "automation"], &[])?;
                out.made.push(self.insert(&[], "groups", *index, node)?);
                // The groups named join it.
                let mut names = Vec::new();
                let mut inner_ids: Vec<String> = Vec::new();
                for g in inner {
                    let loc = self.at(&format!("groups.{g}"))?;
                    let name = self.name(&loc);
                    if name == *id {
                        return Err(format!("{id}: a group cannot be in itself"));
                    }
                    if !inner_ids.contains(&name) {
                        inner_ids.push(name.clone());
                        names.push(name);
                        self.set_leaf(&loc, "group", Value::str(id));
                    }
                }
                // The tracks named join it, and are moved with every track
                // under the groups named together to where the first of
                // them is, in their order.
                let mut places: Vec<usize> = Vec::new();
                let mut joining: Vec<usize> = Vec::new();
                for t in members {
                    let loc = self.track(t)?;
                    let Some(Step::Index(i)) = loc.last() else { unreachable!() };
                    places.push(*i);
                    joining.push(*i);
                }
                for g in &inner_ids {
                    for loc in self.tracks_under(g) {
                        let Some(Step::Index(i)) = loc.last() else { unreachable!() };
                        places.push(*i);
                    }
                }
                places.sort_unstable();
                places.dedup();
                if let Some(&first) = places.first() {
                    let list = self.list(&[], "tracks")?;
                    let mut taken: Vec<(usize, Item)> = places.iter().rev().map(|&i| (i, list.remove(i))).collect();
                    taken.reverse();
                    for (k, (was, mut item)) in taken.into_iter().enumerate() {
                        if joining.contains(&was) {
                            names.push(item.node.field("id").unwrap_or_default().to_string());
                            if let Some(m) = item.node.map_mut() {
                                m.insert("group".into(), Node::Leaf(Value::str(id)));
                            }
                        }
                        list.insert(first + k, item);
                    }
                }
                out.label = if names.is_empty() {
                    format!("Add group {id}")
                } else {
                    format!("Add group {id} of {}", names.join(", "))
                };
            }
            GroupRemove { group } => {
                let loc = self.at(&format!("groups.{group}"))?;
                out.label = format!("Remove {}", self.remove_at(&loc)?);
            }
            GroupRename { group, to } => {
                let loc = self.at(&format!("groups.{group}"))?;
                let old = self.name(&loc);
                self.set_leaf(&loc, "id", Value::str(to));
                for member in self.tracks_in(&old).into_iter().chain(self.groups_in(&old)).chain(self.returns_in(&old)) {
                    self.set_leaf(&member, "group", Value::str(to));
                }
                out.label = format!("Rename group {old} to {to}");
            }
            GroupMove { group, index, parent } => {
                let loc = self.at(&format!("groups.{group}"))?;
                let name = self.name(&loc);
                let was = self.node(&loc).field("group").map(str::to_string);
                if let Some(Some(p)) = parent {
                    let ploc = self.at(&format!("groups.{p}"))?;
                    let p = self.name(&ploc);
                    if p == name || self.group_path(&p).contains(&name) {
                        return Err(format!("{name}: cannot be in group {p}, which is in {name}"));
                    }
                }
                let to = match parent {
                    Some(p) => p.as_ref().map(|p| self.name(&self.at(&format!("groups.{p}")).expect("found above"))),
                    None => was.clone(),
                };
                let rows: Vec<usize> = self.tracks_under(&name).iter().map(|l| index_of(l)).collect();
                let at = match index {
                    Some(i) => Some(*i),
                    None => self.landing(&rows, was.as_deref(), to.as_deref()),
                };
                self.regroup(&loc, to.as_deref());
                if let Some(at) = at {
                    self.place_tracks(&rows, at)?;
                }
                out.label = moved_label("group", &name, was.as_deref(), to.as_deref(), *index);
            }
            GroupColorTracks { group } => {
                let loc = self.at(&format!("groups.{group}"))?;
                let name = self.name(&loc);
                let color = self.group_shown_color(&name).expect("found above");
                let tracks = self.tracks_under(&name);
                if tracks.is_empty() {
                    return Err(format!("{name}: no tracks under it to color"));
                }
                for t in &tracks {
                    self.set_leaf(t, "color", Value::str(&color));
                }
                out.label = format!("Color the tracks of {name} {color}");
            }
            TrackRename { track, to } => {
                let loc = self.track(track)?;
                let old = self.node(&loc).field("id").unwrap_or_default().to_string();
                self.set_leaf(&loc, "id", Value::str(to));
                // Sidechains name tracks.
                for owner in self.owners() {
                    for e in self.list(&owner, "effects")?.iter_mut() {
                        if e.node.field("sidechain") == Some(old.as_str()) {
                            *e.node.get_mut("sidechain").expect("sidechain") = Node::Leaf(Value::str(to));
                        }
                    }
                }
                out.label = format!("Rename track {old} to {to}");
            }
            ReturnRename { id, to } => {
                let loc = self.at(&format!("returns.{id}"))?;
                let id = &self.name(&loc);
                self.set_leaf(&loc, "id", Value::str(to));
                let (old_lane, new_lane) = (format!("sends.{id}.gain_db"), format!("sends.{to}.gain_db"));
                for sender in self.senders() {
                    for s in self.list(&sender, "sends")?.iter_mut() {
                        if s.node.field("to") == Some(id.as_str()) {
                            *s.node.get_mut("to").expect("to") = Node::Leaf(Value::str(to));
                        }
                    }
                    for l in self.list(&sender, "automation")?.iter_mut() {
                        if l.node.field("param") == Some(old_lane.as_str()) {
                            *l.node.get_mut("param").expect("param") = Node::Leaf(Value::str(&new_lane));
                        }
                    }
                }
                out.label = format!("Rename return {id} to {to}");
            }
            TrackMove { track, index, group } => {
                let loc = self.track(track)?;
                let name = self.name(&loc);
                let was = self.node(&loc).field("group").map(str::to_string);
                let to = match group {
                    Some(Some(g)) => Some(self.name(&self.at(&format!("groups.{g}"))?)),
                    Some(None) => None,
                    None => was.clone(),
                };
                if index.is_none() && group.is_none() {
                    return Err("Give an index, a group, or both".into());
                }
                let rows = vec![index_of(&loc)];
                let at = match index {
                    Some(i) => Some(*i),
                    None => self.landing(&rows, was.as_deref(), to.as_deref()),
                };
                self.regroup(&loc, to.as_deref());
                if let Some(at) = at {
                    self.place_tracks(&rows, at)?;
                }
                out.label = moved_label("track", &name, was.as_deref(), to.as_deref(), *index);
            }
            ReturnMove { id, index } => {
                let loc = self.at(&format!("returns.{id}"))?;
                let name = self.name(&loc);
                let Some(Step::Index(from)) = loc.last().cloned() else { unreachable!() };
                self.move_item(&[], "returns", from, *index)?;
                out.label = format!("Move return {name} to position {index}");
            }
            ClipAdd { track, fields } => {
                let loc = self.track(track)?;
                if self.is_midi(&loc) {
                    // Notes can be added to it by later commands of a batch,
                    // by the ID it is given here.
                    let mut f = fields.clone();
                    if !f.contains_key("id") {
                        f.insert("id".into(), Json::String(self.next_clip_id()));
                    }
                    // A text makes the clip's notes, and its length in whole
                    // bars unless one is given.
                    let (text, grid) = (f.shift_remove("text"), f.shift_remove("grid"));
                    if let Some(text) = text {
                        let text = match &text {
                            Json::String(t) => t.clone(),
                            other => other.to_string(),
                        };
                        let parsed = self.written(&text, grid.as_ref(), &BigRational::zero())?;
                        if !f.contains_key("length_beats") {
                            let bar = self.meter().bar();
                            let bars = (&parsed.span / &bar).ceil().max(BigRational::one());
                            f.insert("length_beats".into(), node_json(&Node::Leaf(beat_value(&(bars * bar)))));
                        }
                        f.insert("notes".into(), Json::Array(parsed.notes.iter().map(|n| Json::Object(note_fields(n))).collect()));
                        out.report.insert("notes".into(), Json::from(parsed.notes.len()));
                    }
                    let mut node = with_empty(&f, &["notes"], &[])?;
                    self.name_notes(&mut node);
                    out.made.push(self.insert(&loc, "clips", None, node)?);
                    let at = fields.get("at").map_or_else(|| "0".to_string(), short);
                    out.label = format!("Add note clip to {} at {at}", self.name(&loc));
                } else {
                    return Err(format!("{track} is an audio track: a note clip goes on a MIDI track, and audio on this one with audio add"));
                }
            }
            ClipMove { clip, track, at } => {
                let (owner, i) = self.member(clip, "clips", "a clip")?;
                let mut clip_loc = [owner.clone(), vec![Step::Key("clips".into()), Step::Index(i)]].concat();
                if let Some(at) = at {
                    self.set_leaf(&clip_loc, "at", json_value(at)?);
                }
                if let Some(t) = track {
                    let dest = self.track(t)?;
                    if !self.is_midi(&dest) {
                        return Err(format!("A note clip moves only to a MIDI track, and {t} is not one"));
                    }
                    if dest != owner {
                        let item = self.take(&owner, "clips", i)?;
                        let list = self.list(&dest, "clips")?;
                        list.push(item);
                        clip_loc = [dest, vec![Step::Key("clips".into()), Step::Index(list.len() - 1)]].concat();
                    }
                }
                out.label = format!("Move clip {}", self.clip_name(&clip_loc));
            }
            ClipDuplicate { clip, track, at, id, times } => {
                let (owner, i) = self.member(clip, "clips", "a clip")?;
                let source = self.node(&owner).get("clips").expect("clips").items()[i].node.clone();
                let midi = self.is_midi(&owner);
                let times = match times {
                    None => 1,
                    Some(t) => match t.as_i64() {
                        Some(n @ 1..=1000) => n as usize,
                        _ => return Err(format!("times is a number of copies from 1 to 1000, not {}", short(t))),
                    },
                };
                if times > 1 && id.is_some() {
                    return Err(format!("{clip}: id names one copy; leave it out to make {times}"));
                }
                let dest = match track {
                    Some(t) => self.track(t)?,
                    None => owner.clone(),
                };
                if self.is_midi(&dest) != midi {
                    return Err(format!("{clip} cannot be copied to {}, which holds the other kind of clip", self.name(&dest)));
                }
                let span = self.clip_span(&source);
                // Copies at a beat given go one after another from it; without
                // one, each goes right after the original or, past clips that
                // already follow it there, after the last of them, so that
                // duplicating again lays the copies in a row.
                let mut next = match at {
                    Some(a) => Some(beat_at(a)?),
                    None => match (exact(source.get("at")).or_else(|| source.get("at").is_none().then(BigRational::default)), &span) {
                        (Some(s), Some(l)) => Some(s + l),
                        _ => return Err(format!("{clip}: cannot place the copy; pass at")),
                    },
                };
                let name = self.clip_name(&[owner.clone(), vec![Step::Key("clips".into()), Step::Index(i)]].concat());
                for k in 0..times {
                    let mut place = next.take().ok_or_else(|| format!("{clip}: cannot place the next copy; pass at"))?;
                    // A copy goes in the list after the clip it follows, so
                    // the list reads in the order the copies play.
                    let mut index = (dest == owner).then_some(i + 1 + k);
                    if at.is_none() {
                        let (beat, after) = self.past_run(&dest, place);
                        place = beat;
                        index = after.map(|j| j + 1).or(index);
                    }
                    // The copy owns its notes, as new objects. A note clip's copy
                    // has an ID of its own, and its notes keep theirs, which are
                    // their clip's.
                    let mut copy = Node::new(&source.value());
                    let id = match id {
                        Some(id) => Some(id.clone()),
                        None => midi.then(|| self.next_clip_id()),
                    };
                    let value = match (k, at) {
                        // A beat given for one copy is written as it was given.
                        (0, Some(a)) => json_value(a)?,
                        _ => beat_value(&place),
                    };
                    if let Some(m) = copy.map_mut() {
                        m.insert("at".into(), Node::Leaf(value));
                        if let Some(id) = id {
                            m.insert("id".into(), Node::Leaf(Value::Str(id)));
                        }
                    }
                    out.made.push(self.insert(&dest, "clips", index, copy)?);
                    next = span.as_ref().map(|l| place + l);
                }
                out.label = match times {
                    1 => format!("Duplicate clip {name}"),
                    n => format!("Duplicate clip {name} {n} times"),
                };
            }
            ClipRemove { clip } => {
                let (owner, i) = self.member(clip, "clips", "a clip")?;
                let loc = [owner, vec![Step::Key("clips".into()), Step::Index(i)]].concat();
                let name = self.clip_name(&loc);
                self.remove_at(&loc)?;
                out.label = format!("Remove clip {name}");
            }
            ClipResize { clip, length_beats } => {
                let length = beat_at(length_beats)?;
                if !length.is_positive() {
                    return Err(format!("Clip {clip} must be longer than 0 beats"));
                }
                let loc = match self.audio_clip(clip) {
                    Some(loc) => {
                        if exact(self.node(&loc).get("loop_beats")).is_none() {
                            return Err(format!(
                                "Audio clip {} does not loop, so its length is its audio's: audio trim --end moves its end, and clip loop makes it repeat",
                                self.audio_name(&loc)
                            ));
                        }
                        loc
                    }
                    None => self.note_clip(clip)?,
                };
                self.set_leaf(&loc, "length_beats", beat_value(&length));
                out.label = format!("Resize clip {} to {} beats", self.clip_name(&loc), short(length_beats));
            }
            ClipLoop { clip, loop_beats, length } => {
                let off = loop_beats.is_null() || loop_beats.as_str().is_some_and(|s| s.eq_ignore_ascii_case("off"));
                let every = if off { None } else { Some(beat_at(loop_beats)?) };
                if every.as_ref().is_some_and(|l| !l.is_positive()) {
                    return Err("A loop is longer than 0 beats, or off".into());
                }
                let audio = self.audio_clip(clip);
                let loc = match &audio {
                    Some(loc) => loc.clone(),
                    None => self.note_clip(clip)?,
                };
                let name = self.clip_name(&loc);
                match every {
                    Some(every) => {
                        if audio.is_some() {
                            // How long it plays: as given, as it did while looped, or as
                            // long as its audio.
                            let length = match (length, exact(self.node(&loc).get("length_beats"))) {
                                (Some(l), _) => beat_at(l)?,
                                (None, Some(l)) => l,
                                // Its file's length is not how long it is told to play.
                                (None, None) => match Span::of(self.node(&loc), &self.tempo())?.end_beat() {
                                    Some(end) => end - exact(self.node(&loc).get("at")).unwrap_or_default(),
                                    None => {
                                        return Err(format!(
                                            "Audio clip {name} plays to its file's end; give length, how many beats it should play"
                                        ))
                                    }
                                },
                            };
                            if !length.is_positive() {
                                return Err(format!("Audio clip {name} must play longer than 0 beats"));
                            }
                            self.set_leaf(&loc, "length_beats", beat_value(&length));
                        } else if length.is_some() {
                            return Err(format!("Clip {name} is a note clip, whose length clip resize sets"));
                        }
                        self.set_leaf(&loc, "loop_beats", beat_value(&every));
                        // A start into the loop stays where it is, while the loop holds it.
                        let offset = exact(self.node(&loc).get("loop_offset_beats")).unwrap_or_default();
                        if offset >= every {
                            set_offset(self.node_mut(&loc), &BigRational::zero());
                        }
                        out.label = format!("Loop clip {name} every {} beats", aaw_model::fraction_str(&every));
                    }
                    None => {
                        // A clip that started into its loop plays from there once.
                        let offset = exact(self.node(&loc).get("loop_offset_beats")).unwrap_or_default();
                        if !offset.is_zero() {
                            if audio.is_some() {
                                let span = self.span(&loc)?;
                                let from = span.source(&(&span.at + &offset));
                                self.set_leaf(&loc, "source_start_seconds", Value::Float(from));
                                crate::warp::shift_warp(self.node_mut(&loc), &offset);
                                // It starts inside its audio, which a lead would play before.
                                if let Some(m) = self.node_mut(&loc).map_mut() {
                                    m.shift_remove("lead_ms");
                                }
                            } else {
                                let count = self.node(&loc).get("notes").map_or(0, |n| n.items().len());
                                for i in 0..count {
                                    let note = [loc.clone(), vec![Step::Key("notes".into()), Step::Index(i)]].concat();
                                    let moved = exact(self.node(&note).get("at")).unwrap_or_default() - &offset;
                                    self.set_leaf(&note, "at", beat_value(&moved));
                                }
                            }
                            set_offset(self.node_mut(&loc), &BigRational::zero());
                        }
                        self.set_leaf(&loc, "loop_beats", Value::None);
                        if audio.is_some() {
                            self.set_leaf(&loc, "length_beats", Value::None);
                        }
                        out.label = format!("Loop clip {name} off");
                    }
                }
            }
            ClipActive { clip, active } => {
                let loc = match self.audio_clip(clip) {
                    Some(loc) => loc,
                    None => {
                        let (owner, i) = self.member(clip, "clips", "a clip")?;
                        [owner, vec![Step::Key("clips".into()), Step::Index(i)]].concat()
                    }
                };
                // Active is the default, so a clip activated again is written as before.
                if *active {
                    if let Some(m) = self.node_mut(&loc).map_mut() {
                        m.shift_remove("active");
                    }
                } else {
                    self.set_leaf(&loc, "active", Value::Bool(false));
                }
                out.label = format!("{} clip {}", if *active { "Activate" } else { "Deactivate" }, self.clip_name(&loc));
            }
            ClipColor { clip, color } => {
                let loc = match self.audio_clip(clip) {
                    Some(loc) => loc,
                    None => {
                        let (owner, i) = self.member(clip, "clips", "a clip")?;
                        [owner, vec![Step::Key("clips".into()), Step::Index(i)]].concat()
                    }
                };
                match color {
                    Some(name) => {
                        if !aaw_model::COLORS.iter().any(|(n, _)| n == name) {
                            let names: Vec<&str> = aaw_model::COLORS.iter().map(|(n, _)| *n).collect();
                            return Err(format!("No color {name:?}; the colors are {}", names.join(", ")));
                        }
                        self.set_leaf(&loc, "color", Value::str(name));
                        out.label = format!("Color clip {} {name}", self.clip_name(&loc));
                    }
                    // Without a color of its own the clip takes its track's.
                    None => {
                        if let Some(m) = self.node_mut(&loc).map_mut() {
                            m.shift_remove("color");
                        }
                        out.label = format!("Clear the color of clip {}", self.clip_name(&loc));
                    }
                }
            }
            ClipTrim { clip, start, end } => {
                let loc = self.note_clip(clip)?;
                if start.is_none() && end.is_none() {
                    return Err("Trim needs a start or an end".into());
                }
                let at = exact(self.node(&loc).get("at")).unwrap_or_default();
                let length = exact(self.node(&loc).get("length_beats")).unwrap_or_default();
                let from = start.as_ref().map(beat_at).transpose()?.unwrap_or_else(|| at.clone());
                let to = end.as_ref().map(beat_at).transpose()?.unwrap_or_else(|| &at + &length);
                if to <= from {
                    return Err(format!("Clip {} would end before it starts", self.clip_name(&loc)));
                }
                let every = exact(self.node(&loc).get("loop_beats")).filter(|e| e.is_positive());
                if let (Some(every), true) = (&every, from != at) {
                    // A looped clip's loop stays where it is in the song: it
                    // starts as far into its loop as its start is moved.
                    let offset = exact(self.node(&loc).get("loop_offset_beats")).unwrap_or_default();
                    let into = into_loop(&at, &offset, &from, every);
                    set_offset(self.node_mut(&loc), &into);
                    self.set_leaf(&loc, "at", beat_value(&from));
                } else if from != at {
                    // The notes stay where they are in the song.
                    let by = &from - &at;
                    let count = self.node(&loc).get("notes").map_or(0, |n| n.items().len());
                    for i in 0..count {
                        let note = [loc.clone(), vec![Step::Key("notes".into()), Step::Index(i)]].concat();
                        let moved = exact(self.node(&note).get("at")).unwrap_or_default() - &by;
                        self.set_leaf(&note, "at", beat_value(&moved));
                    }
                    self.set_leaf(&loc, "at", beat_value(&from));
                }
                self.set_leaf(&loc, "length_beats", beat_value(&(&to - &from)));
                out.label = format!("Trim clip {} to beats {} to {}", self.clip_name(&loc), beat_text(&from), beat_text(&to));
            }
            ClipSplit { clip, at } => {
                use crate::range::Kind;
                if self.audio_clip(clip).is_some() {
                    return self.run(&AudioSplit { clip: clip.clone(), at: at.clone() });
                }
                let (owner, i) = self.member(clip, "clips", "a clip")?;
                let loc = [owner.clone(), vec![Step::Key("clips".into()), Step::Index(i)]].concat();
                let kind = Kind::Note;
                let at = beat_at(at)?;
                let node = self.node(&loc).clone();
                let name = self.clip_name(&loc);
                let (start, end) = self.timed(kind, &node)?;
                if at <= start || end.is_some_and(|end| at >= end) {
                    return Err(format!("Beat {} is not inside clip {name}", beat_text(&at)));
                }
                let (left, right) = self.split_node(kind, &node, &at)?;
                *self.node_mut(&loc) = left;
                out.made.push(self.insert(&owner, "clips", Some(i + 1), right)?);
                out.label = format!("Split clip {name} at beat {}", beat_text(&at));
            }
            ClipJoin { clips } => {
                use crate::range::Kind;
                // Each clip once: its track, its list and its index there.
                let mut found: Vec<(Loc, &'static str, usize)> = Vec::new();
                for path in clips {
                    let place = match self.audio_clip(path) {
                        Some(loc) => match loc.as_slice() {
                            [owner @ .., Step::Key(_), Step::Index(i)] => (owner.to_vec(), "audio", *i),
                            _ => return Err(format!("{path} is not a clip")),
                        },
                        None => {
                            let (owner, i) = self.member(path, "clips", "a clip")?;
                            (owner, "clips", i)
                        }
                    };
                    if !found.contains(&place) {
                        found.push(place);
                    }
                }
                if found.len() < 2 {
                    return Err("Name two or more clips of one track to join".into());
                }
                let (owner, key) = (found[0].0.clone(), found[0].1);
                if found.iter().any(|(o, _, _)| *o != owner) {
                    return Err("The clips are on two tracks; clips joined are on one".into());
                }
                if found.iter().any(|(_, k, _)| *k != key) {
                    return Err("Note clips and audio clips are not joined into one; join each kind by itself".into());
                }
                let kind = if key == "audio" { Kind::Audio } else { Kind::Note };
                let loc_of = |i: usize| [owner.clone(), vec![Step::Key(key.into()), Step::Index(i)]].concat();
                // A deactivated clip and one that plays are not one music.
                let active = |i: usize| !matches!(self.node(&loc_of(i)).get("active").map(Node::value), Some(Value::Bool(false)));
                if let Some((_, _, off)) = found.iter().find(|(_, _, i)| active(*i) != active(found[0].2)) {
                    let (on, off) = if active(found[0].2) { (found[0].2, *off) } else { (*off, found[0].2) };
                    return Err(format!(
                        "{} is deactivated and {} is not; activate or deactivate both to join them",
                        self.clip_name(&loc_of(off)),
                        self.clip_name(&loc_of(on))
                    ));
                }
                // In the order they play.
                let mut order: Vec<(BigRational, Option<BigRational>, usize)> = Vec::new();
                for (_, _, i) in &found {
                    let node = self.node(&loc_of(*i));
                    let (start, end) = self.timed(kind, node)?;
                    // A clip that plays to its file's end has nothing to go on from.
                    let to_file_end = kind == Kind::Audio && number(node.get("source_end_seconds")).is_none() && exact(node.get("length_beats")).is_none();
                    order.push((start, if to_file_end { None } else { end }, *i));
                }
                order.sort();
                let first = loc_of(order[0].2);
                let joined = match kind {
                    Kind::Note => self.joined_notes(&order.iter().map(|(_, _, i)| loc_of(*i)).collect::<Vec<_>>())?,
                    _ => {
                        let mut acc = self.node(&first).clone();
                        for pair in order.windows(2) {
                            let (a, b) = (self.clip_name(&loc_of(pair[0].2)), self.clip_name(&loc_of(pair[1].2)));
                            let right = self.node(&loc_of(pair[1].2));
                            let Some(end) = &pair[0].1 else {
                                return Err(format!("Audio clip {a} plays to its file's end, so nothing goes on from it"));
                            };
                            if num_traits::ToPrimitive::to_f64(&(&pair[1].0 - end)).is_none_or(|d| d.abs() >= 1e-6) {
                                return Err(format!(
                                    "{b} does not start where {a} ends, at beat {}; clips joined into one meet there",
                                    beat_text(end)
                                ));
                            }
                            acc = self.merged(kind, &acc, right).ok_or_else(|| self.not_one_music(kind, &acc, right, &a, &b))?;
                        }
                        acc
                    }
                };
                let count = order.len();
                *self.node_mut(&first) = joined;
                let kept = tree::handle_at(self.root, &first);
                let mut gone: Vec<usize> = order[1..].iter().map(|(_, _, i)| *i).collect();
                gone.sort_unstable();
                for i in gone.into_iter().rev() {
                    self.take(&owner, key, i)?;
                }
                out.made.push(kept);
                out.label = format!("Join {count} clips into {}", self.clip_name(&tree::find(self.root, kept).unwrap_or(first)));
            }
            MidiImport { file, track, at, index } => {
                let path = std::path::Path::new(file);
                let shown = path.file_name().map_or_else(|| file.clone(), |n| n.to_string_lossy().into_owned());
                let bytes = std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
                let part = crate::midi_file::read(&bytes).map_err(|e| format!("{shown}: {e}"))?;
                let start = at.as_ref().map(beat_at).transpose()?.unwrap_or_default();
                let meter = self.meter();
                let length = part.length(meter);
                let target = match track {
                    Some(t) => {
                        let loc = self.track(t)?;
                        if !self.is_midi(&loc) {
                            return Err(format!("A MIDI file's notes go on a MIDI track, and {} is not one", self.name(&loc)));
                        }
                        out.label = format!("Import {shown} to {}", self.name(&loc));
                        t.clone()
                    }
                    None => {
                        let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let taken: Vec<String> = ["tracks", "returns"]
                            .iter()
                            .flat_map(|k| self.root.get(k).map(Node::items).unwrap_or(&[]))
                            .filter_map(|i| i.node.field("id").map(str::to_string))
                            .collect();
                        let id = unique(&ident(&stem, "midi"), |n| taken.iter().any(|t| t == n));
                        let mut fields = Fields::new();
                        fields.insert("type".into(), Json::String("midi".into()));
                        let o = self.run(&TrackAdd { id: id.clone(), index: *index, fields })?;
                        out.made.extend(o.made);
                        out.label = format!("Import {shown} to new track {id}");
                        id
                    }
                };
                let notes: Vec<Json> = part
                    .notes
                    .iter()
                    .map(|n| {
                        serde_json::json!({
                            "pitch": n.pitch,
                            "at": to_json(&beat_value(&n.at)),
                            "duration": to_json(&beat_value(&n.duration)),
                            "velocity": n.velocity,
                        })
                    })
                    .collect();
                let mut fields = Fields::new();
                fields.insert("at".into(), to_json(&beat_value(&start)));
                fields.insert("length_beats".into(), to_json(&beat_value(&length)));
                fields.insert("notes".into(), Json::Array(notes));
                let o = self.run(&ClipAdd { track: target, fields })?;
                out.made.extend(o.made);
                let report = &mut out.report;
                report.insert("notes".into(), Json::from(part.notes.len()));
                report.insert("file_tempo".into(), part.tempo.map_or(Json::Null, |t| serde_json::json!((t * 1000.0).round() / 1000.0)));
                report.insert("left_out".into(), part.left_out_json());
                report.insert("adjusted".into(), part.adjusted_json());
            }
            NoteAdd { clip, notes, fields } => {
                let loc = self.note_clip(clip)?;
                let mut all: Vec<Fields> = notes.clone();
                if !fields.is_empty() {
                    all.push(fields.clone());
                }
                if all.is_empty() {
                    return Err("Give a note's fields, or notes".into());
                }
                for f in &all {
                    out.made.push(self.insert(&loc, "notes", None, map_node(f)?)?);
                }
                let mut clip_node = self.node(&loc).clone();
                self.name_notes(&mut clip_node);
                *self.node_mut(&loc) = clip_node;
                out.label = format!("Add {} to clip {}", count(all.len(), "note"), self.clip_name(&loc));
            }
            NoteWrite { clip, text, at, grid, replace } => {
                let loc = self.note_clip(clip)?;
                let at = match at {
                    Some(a) => beat_at(a)?,
                    None => BigRational::zero(),
                };
                let parsed = self.written(text, grid.as_ref(), &at)?;
                let end = &at + &parsed.span;
                if *replace {
                    // From the last, so each index still names its note.
                    let starts: Vec<usize> = self
                        .node(&loc)
                        .get("notes")
                        .map_or(&[][..], Node::items)
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| exact(n.node.get("at")).is_some_and(|a| a >= at && a < end))
                        .map(|(i, _)| i)
                        .collect();
                    for i in starts.iter().rev() {
                        self.take(&loc, "notes", *i)?;
                    }
                    out.report.insert("removed".into(), Json::from(starts.len()));
                }
                let made = parsed.notes.len();
                for n in &parsed.notes {
                    out.made.push(self.insert(&loc, "notes", None, map_node(&note_fields(n))?)?);
                }
                let mut clip_node = self.node(&loc).clone();
                self.name_notes(&mut clip_node);
                *self.node_mut(&loc) = clip_node;
                if exact(self.node(&loc).get("length_beats")).is_some_and(|l| l < end) {
                    self.set_leaf(&loc, "length_beats", beat_value(&end));
                    out.report.insert("resized".into(), node_json(&Node::Leaf(beat_value(&end))));
                }
                out.label = format!("Write {} to clip {}", count(made, "note"), self.clip_name(&loc));
            }
            NoteSet { note, fields } => {
                let (clip, i) = self.member(note, "notes", "a note")?;
                let loc = [clip.clone(), vec![Step::Key("notes".into()), Step::Index(i)]].concat();
                if fields.contains_key("id") {
                    return Err("A note's ID cannot be changed".into());
                }
                self.merge(&loc, fields)?;
                let id = self.node(&loc).field("id").unwrap_or("?").to_string();
                out.label = format!("Change note {id} of clip {}", self.clip_name(&clip));
            }
            NoteMove { notes, by } => {
                let by = offset_at(by)?;
                let found = self.notes_of(notes)?;
                for (clip, i) in &found {
                    let loc = [clip.clone(), vec![Step::Key("notes".into()), Step::Index(*i)]].concat();
                    // A note moved before its clip is kept and does not play.
                    let at = exact(self.node(&loc).get("at")).unwrap_or_default() + &by;
                    self.set_leaf(&loc, "at", beat_value(&at));
                }
                out.label = format!("Move {} by {} beats", count(found.len(), "note"), signed(&aaw_model::fraction_str(&by)));
            }
            NoteTranspose { notes, by } => {
                let found = self.notes_of(notes)?;
                for (clip, i) in &found {
                    let loc = [clip.clone(), vec![Step::Key("notes".into()), Step::Index(*i)]].concat();
                    let pitch = number(self.node(&loc).get("pitch")).unwrap_or(f64::NAN) as i64 + by;
                    if !(0..=127).contains(&pitch) {
                        let id = self.node(&loc).field("id").unwrap_or("?").to_string();
                        return Err(format!("Note {id} of clip {} would be pitch {pitch}, outside 0 to 127", self.clip_name(clip)));
                    }
                    self.set_leaf(&loc, "pitch", Value::int(pitch));
                }
                out.label = format!("Transpose {} by {} semitones", count(found.len(), "note"), signed(&by.to_string()));
            }
            NoteQuantize { notes, grid, strength } => {
                let grid = match grid {
                    Some(g) => beat_at(g)?,
                    None => BigRational::new(1.into(), 4.into()),
                };
                if !grid.is_positive() {
                    return Err("The grid is beats, more than 0: 1/4 is a sixteenth note".into());
                }
                let strength = strength.unwrap_or(100);
                if !(0..=100).contains(&strength) {
                    return Err(format!("strength is a percentage, 0 to 100, not {strength}"));
                }
                let amount = BigRational::new(strength.into(), 100.into());
                let half = BigRational::new(1.into(), 2.into());
                let found = self.notes_of(notes)?;
                let mut moved = 0usize;
                for (clip, i) in &found {
                    let loc = [clip.clone(), vec![Step::Key("notes".into()), Step::Index(*i)]].concat();
                    let at = exact(self.node(&loc).get("at")).unwrap_or_default();
                    // The nearest line, from the clip's start; halfway goes later.
                    let line = (&at / &grid + &half).floor() * &grid;
                    let to = &at + (line - &at) * &amount;
                    if to != at {
                        self.set_leaf(&loc, "at", beat_value(&to));
                        moved += 1;
                    }
                }
                out.report.insert("moved".into(), Json::from(moved));
                let by = if strength == 100 { String::new() } else { format!(" by {strength}%") };
                out.label = format!("Quantize {} to {}{by}", count(found.len(), "note"), aaw_model::fraction_str(&grid));
            }
            NoteRemove { notes } => {
                let mut found = self.notes_of(notes)?;
                // From the last, so each index still names its note.
                found.sort_by(|a, b| b.1.cmp(&a.1));
                for (clip, i) in &found {
                    self.take(clip, "notes", *i)?;
                }
                out.label = format!("Remove {}", count(found.len(), "note"));
            }
            InstrumentSet { track, instrument } => {
                let loc = self.midi_track(track)?;
                let had = !matches!(self.node(&loc).get("instrument"), None | Some(Node::Leaf(Value::None)));
                // An instrument of the person's own by its slug, at its
                // manifest's defaults.
                let resolved;
                let instrument = match instrument {
                    Json::String(slug) => {
                        resolved = crate::devices::instrument_node(self.dir.as_deref(), slug)?;
                        &resolved
                    }
                    other => other,
                };
                let value = json_value(instrument)?;
                let kind = match &value {
                    Value::Dict(d) => d
                        .iter()
                        .find(|(_, v)| !v.is_none())
                        .and_then(|(k, _)| k.as_str())
                        .unwrap_or("instrument")
                        .to_string(),
                    _ => "instrument".to_string(),
                };
                // An instrument of the person's own goes by its slug.
                let plugin = match value.get("device").and_then(|d| d.get("name")) {
                    Some(Value::Str(n)) => Some(n.clone()),
                    _ => None,
                };
                let removing = value.is_none();
                self.node_mut(&loc).map_mut().expect("a track").insert("instrument".into(), Node::new(&value));
                // Lanes on the synth's fields that the new instrument lacks go.
                self.drop_instrument_lanes(&loc)?;
                let name = self.name(&loc);
                let kind = plugin.unwrap_or(format!("a {kind}"));
                out.label = match (had, removing) {
                    (_, true) => format!("Remove the instrument of {name}"),
                    (false, false) => format!("Attach {kind} to {name}"),
                    (true, false) => format!("Replace the instrument of {name} with {kind}"),
                };
            }
            InstrumentMap { track, fields } => {
                let loc = self.midi_track(track)?;
                let sampler = self.sampler(&loc)?;
                out.made.push(self.insert(&sampler, "map", None, map_node(fields)?)?);
                let notes = fields.get("notes").map_or_else(|| "?".to_string(), short);
                let pad = fields.get("pad").and_then(Json::as_str).unwrap_or("?");
                out.label = format!("Map notes {notes} to {pad} on {}", self.name(&loc));
            }
            SynthAdd { track, index, patch } => {
                let found = patch.as_deref().map(crate::patches::find).transpose()?;
                let instrument = match &found {
                    Some(p) => json!({"synth": to_json(&crate::patches::loaded(p))}),
                    None => json!({"synth": {"oscillators": {"a": {}}}}),
                };
                let with = found.as_ref().map_or(String::new(), |p| format!(" with {}", p.name));
                match self.track(track) {
                    Ok(loc) => {
                        if !self.is_midi(&loc) {
                            return Err(format!("{track} is not a MIDI track; a synth goes on one, or on a new track"));
                        }
                        let o = self.run(&InstrumentSet { track: track.clone(), instrument })?;
                        out.also.extend(o.also);
                        out.label = format!("Attach a Synth{with} to {}", self.name(&loc));
                    }
                    Err(_) => {
                        let mut fields = Fields::new();
                        fields.insert("type".into(), Json::String("midi".into()));
                        fields.insert("instrument".into(), instrument);
                        let o = self.run(&TrackAdd { id: track.clone(), index: *index, fields })?;
                        out.made.extend(o.made);
                        out.label = format!("Add Synth track {track}{with}");
                    }
                }
                if let Some(p) = &found {
                    out.report.insert("patch".into(), json!(p.name));
                    out.report.insert("factory".into(), json!(p.factory));
                }
            }
            PatchLoad { track, patch } => {
                let loc = self.midi_track(track)?;
                let p = crate::patches::find(patch)?;
                let instrument = json!({"synth": to_json(&crate::patches::loaded(&p))});
                let o = self.run(&InstrumentSet { track: track.clone(), instrument })?;
                out.also.extend(o.also);
                out.label = format!("Load patch {} into {}", p.name, self.name(&loc));
                out.report.insert("patch".into(), json!(p.name));
                out.report.insert("factory".into(), json!(p.factory));
            }
            PatchSave { track, name, description, tags, replace } => {
                let owner = self.midi_track(track)?;
                let loc = self.synth(track)?;
                let synth = crate::patches::validate(&self.node(&loc).value())?;
                // Written over, a patch keeps its description and tags unless new ones are given.
                let before = if *replace { crate::patches::find(name).ok().filter(|p| !p.factory) } else { None };
                let description = match (description, &before) {
                    (Some(d), _) => d.clone(),
                    (None, Some(b)) => b.description.clone(),
                    (None, None) => String::new(),
                };
                let tags = match (tags.is_empty(), &before) {
                    (true, Some(b)) => b.tags.clone(),
                    _ => tags.clone(),
                };
                let p = crate::patches::save(name, &description, &tags, &synth, self.origin.as_str(), *replace)?;
                let file = p.file.clone().unwrap_or_default();
                // The song says where the sound now comes from.
                if self.node(&loc).field("patch") != Some(p.name.as_str()) {
                    let o = self.run(&Set { path: format!("{}.patch", self.text(&loc)), value: json!(p.name) })?;
                    out.also.extend(o.also);
                }
                out.label = format!("Save patch {} from {}", p.name, self.name(&owner));
                out.report.insert("patch".into(), json!(p.name));
                out.report.insert("file".into(), json!(file));
                out.report.insert("shadows_factory".into(), json!(crate::patches::FACTORY.iter().any(|(s, _)| *s == p.slug)));
            }
            SynthSet { track, values } => {
                let loc = self.synth(track)?;
                if values.is_empty() {
                    return Err("Give a field's path and its value".into());
                }
                let base = self.text(&loc);
                let mut parts = Vec::new();
                for (field, value) in values {
                    let path = format!("{base}.{field}");
                    let o = if value.is_null() {
                        self.run(&Remove { path })?
                    } else {
                        self.run(&Set { path, value: value.clone() })?
                    };
                    out.also.extend(o.also);
                    parts.push(if value.is_null() { format!("{field} removed") } else { format!("{field} {}", short(value)) });
                }
                out.label = format!("Set synth of {track}: {}", parts.join(", "));
            }
            SynthMod { track, source, target, amount, remove } => {
                let loc = self.synth(track)?;
                let entries = self.list(&loc, "modulation")?;
                let found = entries.iter().position(|e| e.node.field("source") == Some(source.as_str()) && e.node.field("target") == Some(target.as_str()));
                if *remove {
                    let i = found.ok_or_else(|| format!("The synth of {track} has no entry from {source} to {target}"))?;
                    entries.remove(i);
                    out.label = format!("Remove modulation of {target} by {source} on {track}");
                } else {
                    let amount = amount
                        .as_ref()
                        .ok_or("Give the amount, or --remove")?
                        .as_f64()
                        .ok_or_else(|| format!("The amount must be a number, not {}", amount.as_ref().map_or(String::new(), short)))?;
                    match found {
                        Some(i) => {
                            set(&mut entries[i].node, "amount", Value::Float(amount));
                            out.label = format!("Set modulation of {target} by {source} to {amount} on {track}");
                        }
                        None => {
                            let entry = json_value(&json!({"source": source, "target": target, "amount": amount}))?;
                            out.made.push(self.insert(&loc, "modulation", None, Node::new(&entry))?);
                            out.label = format!("Modulate {target} by {source} by {amount} on {track}");
                        }
                    }
                }
            }
            AudioAdd { track, fields } => {
                let loc = self.track(track)?;
                if self.is_midi(&loc) {
                    return Err(format!("{track} is a MIDI track; an audio clip goes on an audio track (daw track add SONG ID --type audio)"));
                }
                out.made.push(self.insert(&loc, "audio", None, map_node(fields)?)?);
                let sample = fields.get("sample").and_then(Json::as_str).unwrap_or("?");
                out.label = format!("Add audio clip of {sample} to {}", self.name(&loc));
            }
            AudioMove { clip, track, at } => {
                let (owner, i) = self.member(clip, "audio", "an audio clip")?;
                let mut loc = [owner.clone(), vec![Step::Key("audio".into()), Step::Index(i)]].concat();
                if track.is_none() && at.is_none() {
                    return Err("Move needs a beat or a track".into());
                }
                if let Some(at) = at {
                    self.set_leaf(&loc, "at", beat_value(&beat_at(at)?));
                }
                if let Some(t) = track {
                    let dest = self.track(t)?;
                    if dest != owner {
                        let item = self.take(&owner, "audio", i)?;
                        let list = self.list(&dest, "audio")?;
                        list.push(item);
                        loc = [dest, vec![Step::Key("audio".into()), Step::Index(list.len() - 1)]].concat();
                    }
                }
                let sample = self.node(&loc).field("sample").unwrap_or("?").to_string();
                let beat = beat_text(&self.span(&loc)?.at);
                out.label = format!("Move audio clip {sample} to beat {beat} on {}", self.name(&loc[..2]));
            }
            AudioSplit { clip, at } => {
                let (owner, i) = self.member(clip, "audio", "an audio clip")?;
                let loc = [owner.clone(), vec![Step::Key("audio".into()), Step::Index(i)]].concat();
                let span = self.span(&loc)?;
                let at = beat_at(at)?;
                if at <= span.at || !span.before_end(&at) {
                    return Err(format!("Beat {} is not inside audio clip {}", beat_text(&at), self.audio_name(&loc)));
                }
                let name = self.audio_name(&loc);
                let mut right = self.node(&loc).clone();
                if let Some(every) = &span.every {
                    // Each half keeps the loop; the right starts as far into
                    // it as the cut is.
                    let cut = &at - &span.at;
                    self.set_leaf(&loc, "length_beats", beat_value(&cut));
                    let fields = right.map_mut().expect("an audio clip is an object");
                    fields.insert("at".into(), Node::Leaf(beat_value(&at)));
                    fields.insert("length_beats".into(), Node::Leaf(beat_value(&(span.length.clone().expect("a looped clip has a length") - &cut))));
                    set_offset(&mut right, &span.into_loop(&at, every));
                } else {
                    let cut = span.source(&at);
                    // The halves meet where the audio is continuous, so neither fades there.
                    self.set_leaf(&loc, "source_end_seconds", Value::Float(cut));
                    self.set_leaf(&loc, "fade_out_ms", Value::Float(0.0));
                    let fields = right.map_mut().expect("an audio clip is an object");
                    fields.insert("at".into(), Node::Leaf(beat_value(&at)));
                    fields.insert("source_start_seconds".into(), Node::Leaf(Value::Float(cut)));
                    fields.insert("fade_in_ms".into(), Node::Leaf(Value::Float(0.0)));
                    // The cut is at the beat: a lead on the right half would
                    // start it, and end the left, that long before the beat.
                    fields.shift_remove("lead_ms");
                    crate::warp::shift_warp(&mut right, &(&at - &span.at));
                }
                out.made.push(self.insert(&owner, "audio", Some(i + 1), right)?);
                out.label = format!("Split audio clip {name} at beat {}", beat_text(&at));
            }
            AudioTrim { clip, start, end } => {
                let (owner, i) = self.member(clip, "audio", "an audio clip")?;
                let loc = [owner, vec![Step::Key("audio".into()), Step::Index(i)]].concat();
                let span = self.span(&loc)?;
                let name = self.audio_name(&loc);
                if start.is_none() && end.is_none() {
                    return Err("Trim needs a start or an end".into());
                }
                if let (Some(every), Some(length)) = (&span.every, &span.length) {
                    // A looped clip's end is how long it plays; its start, how
                    // far into its loop it starts, so the loop stays where it is.
                    let from = start.as_ref().map(beat_at).transpose()?.unwrap_or_else(|| span.at.clone());
                    let to = end.as_ref().map(beat_at).transpose()?.unwrap_or_else(|| &span.at + length);
                    if to <= from {
                        return Err(format!("Audio clip {name} would end before it starts"));
                    }
                    if from != span.at {
                        self.set_leaf(&loc, "at", beat_value(&from));
                        let offset = span.into_loop(&from, every);
                        set_offset(self.node_mut(&loc), &offset);
                    }
                    self.set_leaf(&loc, "length_beats", beat_value(&(&to - &from)));
                    out.label = format!("Trim audio clip {name}");
                    return Ok(out);
                }
                let mut from = span.start;
                if let Some(start) = start {
                    let at = beat_at(start)?;
                    from = span.source(&at);
                    // A beat worked out from the file's start may fall a hair before it.
                    if from < -1e-6 || span.stop().is_some_and(|end| from >= end) {
                        return Err(format!("Audio clip {name} has no audio at beat {}", beat_text(&at)));
                    }
                    from = from.max(0.0);
                    self.set_leaf(&loc, "at", beat_value(&at));
                    self.set_leaf(&loc, "source_start_seconds", Value::Float(from));
                    crate::warp::shift_warp(self.node_mut(&loc), &(&at - &span.at));
                }
                if let Some(end) = end {
                    let to = span.source(&beat_at(end)?);
                    if to <= from {
                        return Err(format!("Audio clip {name} would end before it starts"));
                    }
                    self.set_leaf(&loc, "source_end_seconds", Value::Float(to));
                }
                out.label = format!("Trim audio clip {name}");
            }
            AudioWarp { clip, markers, add, moved, remove, clear } => {
                self.audio_warp(clip, markers.as_deref(), add.as_ref(), moved.as_ref(), remove.as_ref(), *clear, &mut out)?;
            }
            AudioCrossfade { clip, ms, in_ms, lead_ms } => {
                let (owner, i) = self.member(clip, "audio", "an audio clip")?;
                let loc = [owner.clone(), vec![Step::Key("audio".into()), Step::Index(i)]].concat();
                let at = self.span(&loc)?.at;
                // The clip before it: the latest that starts earlier on the track.
                let mut before: Option<(usize, BigRational)> = None;
                for j in 0..self.list(&owner, "audio")?.len() {
                    let other = self.span(&[owner.clone(), vec![Step::Key("audio".into()), Step::Index(j)]].concat())?;
                    if other.at < at && before.as_ref().is_none_or(|(_, b)| other.at > *b) {
                        before = Some((j, other.at));
                    }
                }
                let Some((j, _)) = before else {
                    return Err(format!("No audio clip comes before {} on its track", self.audio_name(&loc)));
                };
                let leaving = [owner, vec![Step::Key("audio".into()), Step::Index(j)]].concat();
                self.crossfade(&leaving, &loc, *ms, *in_ms, *lead_ms);
                out.label = format!("Crossfade audio clips at beat {}", beat_text(&at));
            }
            AudioCut { track, from, to, ms, in_ms, lead_ms } => {
                let owner = self.track(track)?;
                let (from, to) = (beat_at(from)?, beat_at(to)?);
                if from >= to || from < BigRational::from_integer(0.into()) {
                    return Err("A cut runs from a beat to a later one".into());
                }
                let gap = &to - &from;
                let old = std::mem::take(self.list(&owner, "audio")?);
                let mut kept: Vec<Item> = Vec::new();
                for item in old {
                    let span = self.audio_span(&item.node)?;
                    if !span.before_end(&from) {
                        // Before the cut.
                        kept.push(item);
                    } else if span.at >= to {
                        // After it: earlier by its length.
                        let mut item = item;
                        set(&mut item.node, "at", beat_value(&(&span.at - &gap)));
                        kept.push(item);
                    } else if span.every.is_some() {
                        let name = item.node.field("sample").unwrap_or("?").to_string();
                        *self.list(&owner, "audio")? = kept;
                        return Err(format!(
                            "Audio clip {name} at {} loops across the cut; daw range delete cuts a looped clip, or turn its loop off first",
                            beat_text(&span.at)
                        ));
                    } else {
                        // Across it: what it plays before the cut stays, and
                        // what it plays after starts where the cut began.
                        let mut handle = Some(item.handle);
                        if span.at < from {
                            let mut left = item.node.clone();
                            set(&mut left, "source_end_seconds", Value::Float(span.source(&from)));
                            kept.push(Item { handle: handle.take().expect("unused"), node: left });
                        }
                        if span.before_end(&to) {
                            let mut right = item.node;
                            set(&mut right, "at", beat_value(&from));
                            set(&mut right, "source_start_seconds", Value::Float(span.source(&to)));
                            crate::warp::shift_warp(&mut right, &(&to - &span.at));
                            let handle = handle.take().unwrap_or_else(|| {
                                let h = self.fresh();
                                out.made.push(h);
                                h
                            });
                            kept.push(Item { handle, node: right });
                        }
                    }
                }
                // The join: the clip that now ends where the cut began, and the
                // one that now starts there.
                let near = |end: &BigRational| num_traits::ToPrimitive::to_f64(&(end - &from)).is_some_and(|d| d.abs() < 1e-6);
                let spans: Vec<Span> = kept.iter().map(|item| self.audio_span(&item.node)).collect::<Result<_>>()?;
                let leaving = spans.iter().position(|s| s.at < from && s.end_beat().is_some_and(|end| near(&end)));
                let entering = spans.iter().position(|s| s.at == from);
                *self.list(&owner, "audio")? = kept;
                if let (Some(a), Some(b)) = (leaving, entering) {
                    let at = |i: usize| [owner.clone(), vec![Step::Key("audio".into()), Step::Index(i)]].concat();
                    self.crossfade(&at(a), &at(b), *ms, *in_ms, *lead_ms);
                }
                out.label = format!(
                    "Cut beats {} to {} from {} and close the gap",
                    beat_text(&from),
                    beat_text(&to),
                    self.name(&owner)
                );
            }
            PadAdd { track, pad, fields } => {
                let loc = self.pads(track)?;
                let node = map_node(fields)?;
                let pads = self.node_mut(&loc).map_mut().expect("pads");
                if pads.contains_key(pad) {
                    return Err(format!("{track} already has pad {pad}"));
                }
                pads.insert(pad.clone(), node);
                out.label = format!("Add pad {pad} to {track}");
            }
            PadSet { track, pad, fields } => {
                let loc = self.pad(track, pad)?;
                self.merge(&loc, fields)?;
                out.label = format!("Change pad {track}.{pad}");
            }
            PadRemove { track, pad } => {
                let loc = self.pad(track, pad)?;
                self.remove_at(&loc)?;
                out.label = format!("Remove pad {track}.{pad}");
            }
            EffectAdd { owner, index, fields } if fields.get("type").and_then(Json::as_str).is_some_and(|t| aaw_model::MIDI_EFFECT_TYPES.contains(&t)) => {
                let kind = fields.get("type").and_then(Json::as_str).unwrap_or("effect").to_string();
                let loc = self.at(owner)?;
                if !self.is_midi(&loc) {
                    return Err(format!("{kind} is a MIDI effect: it goes on a MIDI track, before its instrument (tracks.T), not on {owner}"));
                }
                let count = self.node(&loc).get("midi_effects").map_or(0, |e| e.items().len());
                if count >= aaw_model::MAX_MIDI_CHAIN {
                    return Err(format!("{} holds {count} MIDI effects, the most it can", self.text(&loc)));
                }
                let at = index.unwrap_or(count);
                out.made.push(self.insert(&loc, "midi_effects", Some(at), map_node(fields)?)?);
                out.label = format!("Add {kind} to {}", self.text(&loc));
            }
            EffectAdd { owner, index, fields } if self.midi_device(fields).is_some() => {
                // A MIDI effect of the person's own goes among the track's
                // MIDI effects, as the built-in kinds do.
                let slug = self.midi_device(fields).expect("a MIDI effect");
                let loc = self.at(owner)?;
                if !self.is_midi(&loc) {
                    return Err(format!("{slug} is a MIDI effect: it goes on a MIDI track, before its instrument (tracks.T), not on {owner}"));
                }
                let count = self.node(&loc).get("midi_effects").map_or(0, |e| e.items().len());
                if count >= aaw_model::MAX_MIDI_CHAIN {
                    return Err(format!("{} holds {count} MIDI effects, the most it can", self.text(&loc)));
                }
                let node = crate::devices::effect_node(self.dir.as_deref(), &slug, fields)?;
                let at = index.unwrap_or(count);
                out.made.push(self.insert(&loc, "midi_effects", Some(at), map_node(&node)?)?);
                out.label = format!("Add {slug} to {}", self.text(&loc));
            }
            EffectAdd { owner, index, fields } => {
                let loc = self.owner(owner)?;
                // A type that is no built-in kind names a device of the
                // person's own, as does `device` with a name: the node is
                // made from its manifest, with its defaults under the
                // fields given.
                let kind_given = fields.get("type").and_then(Json::as_str).unwrap_or("");
                let device_slug = match kind_given {
                    "device" => Some(fields.get("name").and_then(Json::as_str).unwrap_or("").to_string()),
                    k if !k.is_empty() && !aaw_model::EFFECT_TYPES.contains(&k) => Some(k.to_string()),
                    _ => None,
                };
                let resolved;
                let fields = match device_slug.clone() {
                    Some(slug) => {
                        if self.is_rack(&loc) || self.is_synth(&loc) {
                            return Err("A device of your own goes in a track's, a group's, a return's or the master's chain, not in a rack or a patch".into());
                        }
                        resolved = crate::devices::effect_node(self.dir.as_deref(), &slug, fields)?;
                        &resolved
                    }
                    None => fields,
                };
                if fields.get("type").and_then(Json::as_str) == Some("rack") {
                    if self.is_rack(&loc) {
                        return Err("A rack holds no rack: add the effect to the rack itself".into());
                    }
                    if self.is_synth(&loc) {
                        return Err("A rack is not offered inside a patch: the patch's chain is the synth's own; put the rack on the track's chain".into());
                    }
                }
                let at = index.unwrap_or(self.node(&loc).get("effects").map_or(0, |e| e.items().len()));
                out.made.push(self.insert(&loc, "effects", Some(at), map_node(fields)?)?);
                self.remap_lanes(&loc, |j| Some(if j >= at { j + 1 } else { j }), None)?;
                let kind = device_slug.unwrap_or_else(|| fields.get("type").map_or_else(|| "effect".to_string(), |t| t.as_str().unwrap_or("effect").to_string()));
                out.label = format!("Add {kind} to {}", self.text(&loc));
            }
            EffectRemove { effect } => {
                let (owner, list, i) = self.effect_member(effect)?;
                let loc = [owner, vec![Step::Key(list.into()), Step::Index(i)]].concat();
                out.label = format!("Remove effect {}", self.remove_at(&loc)?);
            }
            EffectMove { effect, index, owner: into } if self.effect_member(effect)?.1 == "midi_effects" => {
                let (owner, _, from) = self.effect_member(effect)?;
                if into.is_some() {
                    return Err("A MIDI effect stays before its track's instrument: it moves only within midi_effects".into());
                }
                self.move_item(&owner, "midi_effects", from, *index)?;
                let loc = [owner, vec![Step::Key("midi_effects".into()), Step::Index(*index)]].concat();
                out.label = format!("Move MIDI effect {} to position {index}", self.text(&loc));
            }
            EffectMove { effect, index, owner: into } => {
                let (owner, from) = self.member(effect, "effects", "an effect")?;
                let to = *index;
                if let Some(target) = into.as_deref().map(|o| self.owner(o)).transpose()?.filter(|t| *t != owner) {
                    let (target, landed) = self.move_between(&owner, from, &target, to)?;
                    let loc = [target.clone(), vec![Step::Key("effects".into()), Step::Index(landed)]].concat();
                    out.label = format!("Move effect {} into {}", self.text(&loc), self.text(&target));
                    return Ok(out);
                }
                self.move_item(&owner, "effects", from, to)?;
                self.remap_lanes(
                    &owner,
                    |j| {
                        Some(if j == from {
                            to
                        } else if from < to && j > from && j <= to {
                            j - 1
                        } else if to < from && j >= to && j < from {
                            j + 1
                        } else {
                            j
                        })
                    },
                    None,
                )?;
                let loc = [owner, vec![Step::Key("effects".into()), Step::Index(to)]].concat();
                out.label = format!("Move effect {} to position {to}", self.text(&loc));
            }
            EffectBypass { effect, bypass } => {
                let (owner, list, i) = self.effect_member(effect)?;
                let loc = [owner, vec![Step::Key(list.into()), Step::Index(i)]].concat();
                self.set_leaf(&loc, "bypass", Value::Bool(*bypass));
                out.label = format!("{} effect {}", if *bypass { "Bypass" } else { "Enable" }, self.text(&loc));
            }
            RackLoad { owner, rack, index, flat } => {
                let loc = self.owner(owner)?;
                let r = crate::racks::find(rack)?;
                let name = self.text(&loc);
                let count = self.node(&loc).get("effects").map_or(0, |e| e.items().len());
                let at = index.unwrap_or(count);
                if at > count {
                    return Err(format!("effects index {at} is past the end ({count} items)"));
                }
                let effects = match &r.effects {
                    Value::List(items) => items.clone(),
                    _ => Vec::new(),
                };
                // Into a rack or a patch the effects are laid in, since a
                // rack holds no rack.
                let laid = *flat || self.is_rack(&loc) || self.is_synth(&loc);
                if laid && !*flat {
                    self.also.push(format!("{name}: the rack's effects are laid in, since a rack holds no rack"));
                }
                let (effects, notes) = self.rack_effects(&loc, &effects, laid)?;
                self.also.extend(notes);
                if laid {
                    let n = effects.len();
                    for (k, fields) in effects.into_iter().enumerate() {
                        out.made.push(self.insert(&loc, "effects", Some(at + k), Node::new(&json_value(&fields)?))?);
                    }
                    self.remap_lanes(&loc, |j| Some(if j >= at { j + n } else { j }), None)?;
                } else {
                    out.made.push(self.add_rack_device(&loc, &r.name, effects, at)?);
                }
                out.label = format!("Add rack {} to {name}", r.name);
                out.report.insert("rack".into(), json!(r.name));
                out.report.insert("effects".into(), json!(r.kinds()));
                out.report.insert("device".into(), json!(!laid));
            }
            RackSave { owner, name, description, tags, replace } => {
                let loc = self.owner(owner)?;
                let effects = self.node(&loc).get("effects").map(node_json).unwrap_or(Json::Array(Vec::new()));
                // A rack in the chain is saved as its effects: the file is
                // one rack when it is loaded.
                let chain = aaw_model::Effect::laid_out(&crate::racks::validate(&json_value(&effects)?)?);
                if chain.is_empty() {
                    return Err(format!("{} has no effects to save", self.text(&loc)));
                }
                // Written over, a rack keeps its description and tags unless new ones are given.
                let before = if *replace { crate::racks::find(name).ok() } else { None };
                let description = match (description, &before) {
                    (Some(d), _) => d.clone(),
                    (None, Some(b)) => b.description.clone(),
                    (None, None) => String::new(),
                };
                let tags = match (tags.is_empty(), &before) {
                    (true, Some(b)) => b.tags.clone(),
                    _ => tags.clone(),
                };
                let r = crate::racks::save(name, &description, &tags, &chain, self.origin.as_str(), *replace)?;
                out.label = format!("Save rack {} from {}", r.name, self.text(&loc));
                out.report.insert("rack".into(), json!(r.name));
                out.report.insert("file".into(), json!(r.file.clone().unwrap_or_default()));
                out.report.insert("effects".into(), json!(r.kinds()));
            }
            RackWrap { effects, name, id } => {
                if effects.is_empty() {
                    return Err("Name the effects to wrap".into());
                }
                let mut places = Vec::new();
                for e in effects {
                    places.push(self.member(e, "effects", "an effect")?);
                }
                let owner = places[0].0.clone();
                if places.iter().any(|(o, _)| *o != owner) {
                    return Err("The effects of a rack come from one chain".into());
                }
                if self.is_rack(&owner) {
                    return Err(format!("{} is a rack already: unwrap it, or move the effects out of it first", self.text(&owner)));
                }
                if self.is_synth(&owner) {
                    return Err("A rack is not offered inside a patch: the patch's chain is the synth's own".into());
                }
                let mut indices: Vec<usize> = places.iter().map(|p| p.1).collect();
                indices.sort_unstable();
                indices.dedup();
                for &i in &indices {
                    let loc = [owner.clone(), vec![Step::Key("effects".into()), Step::Index(i)]].concat();
                    if self.node(&loc).field("type") == Some("rack") {
                        return Err(format!("A rack holds no rack: unwrap {} first", self.text(&loc)));
                    }
                }
                if let Some(id) = id.as_deref().filter(|id| !id.is_empty()) {
                    if self.chain_ids(&owner).contains(&id.to_string()) {
                        return Err(format!("{} has an effect with id {id} already", self.text(&owner)));
                    }
                }
                let first = indices[0];
                // The lanes on each wrapped effect, keyed by its reference
                // inside the rack: its id, or its place there.
                let mut carried = Vec::new();
                for (k, &i) in indices.iter().enumerate() {
                    let loc = [owner.clone(), vec![Step::Key("effects".into()), Step::Index(i)]].concat();
                    let eid = self.node(&loc).field("id").map(str::to_string);
                    let lanes = self.detach_lanes(&owner, &|r| index_ref(r) == Some(i) || Some(r) == eid.as_deref())?;
                    carried.push((eid.unwrap_or_else(|| k.to_string()), lanes));
                }
                let mut items = Vec::new();
                for &i in indices.iter().rev() {
                    items.push(self.take(&owner, "effects", i)?);
                }
                items.reverse();
                let mut rack = indexmap::IndexMap::new();
                rack.insert("type".to_string(), Node::Leaf(Value::str("rack")));
                if let Some(id) = id.as_deref().filter(|id| !id.is_empty()) {
                    rack.insert("id".to_string(), Node::Leaf(Value::str(id)));
                }
                if let Some(name) = name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                    rack.insert("name".to_string(), Node::Leaf(Value::str(name)));
                }
                rack.insert("effects".to_string(), Node::List(items));
                let handle = self.fresh();
                self.insert_item(&owner, "effects", first, Item { handle, node: Node::Map(rack) })?;
                out.made.push(handle);
                let wrapped = indices.clone();
                self.remap_lanes(
                    &owner,
                    |j| {
                        if wrapped.contains(&j) {
                            return None;
                        }
                        let below = wrapped.iter().filter(|w| **w < j).count();
                        Some(j - below + usize::from(j > first))
                    },
                    None,
                )?;
                let rack_loc = [owner.clone(), vec![Step::Key("effects".into()), Step::Index(first)]].concat();
                for (reference, lanes) in carried {
                    self.attach_lanes(&rack_loc, &reference, lanes)?;
                }
                out.label = format!("Wrap {} of {} in a rack", count(indices.len(), "effect"), self.text(&owner));
                out.report.insert("rack".into(), json!(self.text(&rack_loc)));
            }
            RackUnwrap { effect } => {
                let (owner, i) = self.member(effect, "effects", "an effect")?;
                let rack_loc = [owner.clone(), vec![Step::Key("effects".into()), Step::Index(i)]].concat();
                if self.node(&rack_loc).field("type") != Some("rack") {
                    return Err(format!("{} is not a rack", self.text(&rack_loc)));
                }
                let rack_name = self.text(&rack_loc);
                let bypassed = matches!(self.node(&rack_loc).get("bypass"), Some(Node::Leaf(Value::Bool(true))));
                let carried = self.detach_lanes(&rack_loc, &|_| true)?;
                let rack = self.take(&owner, "effects", i)?;
                let inner: Vec<Item> = rack.node.get("effects").map(|n| n.items().to_vec()).unwrap_or_default();
                let n = inner.len();
                let was_ids: Vec<Option<String>> = inner.iter().map(|it| it.node.field("id").map(str::to_string)).collect();
                let mut ids = self.chain_ids(&owner);
                let mut references = Vec::new();
                for (k, mut item) in inner.into_iter().enumerate() {
                    let mut id = was_ids[k].clone();
                    if let Some(had) = &id {
                        if ids.contains(had) {
                            let fresh = numbered(had, &ids);
                            self.also.push(format!("{}: effect {had} of the rack is {fresh} here, since the chain has {had}", self.text(&owner)));
                            if let Some(m) = item.node.map_mut() {
                                m.insert("id".into(), Node::Leaf(Value::str(&fresh)));
                            }
                            id = Some(fresh);
                        }
                        ids.push(id.clone().expect("an id"));
                    }
                    if bypassed {
                        if let Some(m) = item.node.map_mut() {
                            m.insert("bypass".into(), Node::Leaf(Value::Bool(true)));
                        }
                    }
                    references.push(id.unwrap_or_else(|| (i + k).to_string()));
                    out.made.push(self.insert_item(&owner, "effects", i + k, item)?);
                }
                if bypassed && n > 0 {
                    self.also.push(format!("{}: the rack was bypassed, so its effects come out bypassed", self.text(&owner)));
                }
                self.remap_lanes(
                    &owner,
                    |j| match j.cmp(&i) {
                        std::cmp::Ordering::Less => Some(j),
                        std::cmp::Ordering::Equal => None,
                        std::cmp::Ordering::Greater => Some(j + n - 1),
                    },
                    None,
                )?;
                for (item, r, rest) in carried {
                    let k = index_ref(&r).filter(|k| *k < n).or_else(|| was_ids.iter().position(|x| x.as_deref() == Some(r.as_str())));
                    match k {
                        Some(k) => self.attach_lanes(&owner, &references[k].clone(), vec![(item, r, rest)])?,
                        None => self.also.push(format!("{}: removed lane on {r}, which the rack did not have", self.text(&owner))),
                    }
                }
                out.label = format!("Unwrap rack {rack_name} on {}", self.text(&owner));
            }
            InstrumentRackSave { track, name, description, tags, replace } => {
                let loc = self.midi_track(track)?;
                let dir = self.dir.clone().ok_or("The project's folder is not known to this edit")?;
                let instrument = match self.node(&loc).get("instrument") {
                    Some(n) if !matches!(n, Node::Leaf(Value::None)) => n.value(),
                    _ => return Err(format!("{track} has no instrument to save; attach a Sampler or a Synth first")),
                };
                let effects = self.node(&loc).get("effects").map(Node::value).unwrap_or(Value::List(Vec::new()));
                let samples = self.root.get("samples").map(Node::value).unwrap_or(Value::Dict(Default::default()));
                // Written over, a rack keeps its description and tags unless new ones are given.
                let before = if *replace { crate::instruments::find(name).ok() } else { None };
                let description = match (description, &before) {
                    (Some(d), _) => d.clone(),
                    (None, Some(b)) => b.description.clone(),
                    (None, None) => String::new(),
                };
                let tags = match (tags.is_empty(), &before) {
                    (true, Some(b)) => b.tags.clone(),
                    _ => tags.clone(),
                };
                let r = crate::instruments::save(name, &description, &tags, &instrument, &effects, &samples, &dir, self.origin.as_str(), *replace)?;
                out.label = format!("Save instrument rack {} from {}", r.name, self.name(&loc));
                out.report.insert("rack".into(), json!(r.name));
                out.report.insert("file".into(), json!(r.file.clone().unwrap_or_default()));
                out.report.insert("instrument".into(), json!(r.kind()));
                out.report.insert("effects".into(), json!(r.effect_kinds()));
            }
            InstrumentRackLoad { track, rack } => {
                let loc = self.midi_track(track)?;
                let dir = self.dir.clone().ok_or("The project's folder is not known to this edit")?;
                let r = crate::instruments::find(rack)?;
                let name = self.name(&loc);
                // The samples its pads play, brought into the project
                // where the song does not have them already.
                let have: Vec<crate::instruments::Have> = self
                    .root
                    .get("samples")
                    .and_then(Node::map_mut_ref)
                    .map(|m| {
                        m.iter()
                            .map(|(id, n)| crate::instruments::Have {
                                id: id.clone(),
                                sha256: n.field("sha256").map(str::to_string),
                                path: n.field("path").unwrap_or_default().to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let brought = crate::instruments::bring_samples(&r, &dir, &have)?;
                for b in &brought {
                    if let Some(entry) = &b.entry {
                        let o = self.run(&Set { path: format!("samples.{}", b.id), value: entry.clone() })?;
                        out.also.extend(o.also);
                        self.also.push(format!("samples.{}: brought in from {}", b.id, b.from));
                    } else {
                        self.also.push(format!("samples.{}: the song has the file {} plays already", b.id, b.was));
                    }
                }
                let instrument = crate::instruments::instrument_for(&r, &brought);
                let o = self.run(&InstrumentSet { track: track.clone(), instrument })?;
                out.also.extend(o.also);
                let effects = match &r.effects {
                    Value::List(items) => items.clone(),
                    _ => Vec::new(),
                };
                if !effects.is_empty() {
                    let (effects, notes) = self.rack_effects(&loc, &effects, false)?;
                    self.also.extend(notes);
                    out.made.push(self.add_rack_device(&loc, &r.name, effects, 0)?);
                }
                out.label = format!("Load instrument rack {} into {name}", r.name);
                out.report.insert("rack".into(), json!(r.name));
                out.report.insert("instrument".into(), json!(r.kind()));
                out.report.insert("effects".into(), json!(r.effect_kinds()));
            }
            SendSet { track, to, fields } => {
                let loc = self.sender(track)?;
                let to = &self.row_id("returns", to);
                let existing = self.list(&loc, "sends")?.iter().position(|s| s.node.field("to") == Some(to.as_str()));
                match existing {
                    Some(i) => {
                        let send = [loc.clone(), vec![Step::Key("sends".into()), Step::Index(i)]].concat();
                        self.merge(&send, fields)?;
                    }
                    None => {
                        let mut f = Fields::new();
                        f.insert("to".into(), Json::String(to.clone()));
                        f.extend(fields.clone());
                        out.made.push(self.insert(&loc, "sends", None, map_node(&f)?)?);
                    }
                }
                out.label = format!("Set send {} → {to}", self.name(&loc));
            }
            SendRemove { track, to } => {
                let sender = self.sender(track)?;
                let to = &self.row_id("returns", to);
                let name = self.name(&sender);
                let loc = [sender.clone(), vec![Step::Key("sends".into())]].concat();
                let loc = self.at(&format!("{}.{to}", self.text(&loc)))?;
                self.remove_at(&loc)?;
                out.label = format!("Remove send {name} → {to}");
            }
            LaneSet { owner, param, points } => {
                let loc = self.owner(owner)?;
                let tempo = Self::is_master(&loc) && param == aaw_model::TEMPO_PARAM;
                let points = Node::new(&json_value(&if tempo { held(points) } else { points.clone() })?);
                match self.lane(&loc, param) {
                    Some(i) => {
                        let lane = [loc.clone(), vec![Step::Key("automation".into()), Step::Index(i)]].concat();
                        self.node_mut(&lane).map_mut().expect("lane").insert("points".into(), points);
                    }
                    None => {
                        let mut lane = indexmap::IndexMap::new();
                        lane.insert("param".to_string(), Node::Leaf(Value::str(param)));
                        lane.insert("points".to_string(), points);
                        out.made.push(self.insert(&loc, "automation", None, Node::Map(lane))?);
                    }
                }
                out.label = format!("Set lane {} {param}", self.text(&loc));
            }
            TempoSet { at, bpm } => {
                let at = beat_at(at)?;
                if !(20.0..=400.0).contains(bpm) {
                    return Err(format!("A tempo is 20 to 400 BPM, not {}", aaw_model::pyfmt::float_repr(*bpm)));
                }
                let mut steps: Vec<(BigRational, f64)> = self.tempo().steps().iter().map(|s| (s.beat.clone(), s.bpm)).collect();
                match steps.iter().position(|s| s.0 >= at) {
                    Some(i) if steps[i].0 == at => steps[i].1 = *bpm,
                    Some(i) => steps.insert(i, (at.clone(), *bpm)),
                    None => steps.push((at.clone(), *bpm)),
                }
                self.write_tempo(steps)?;
                out.label = format!("Set the tempo to {} at beat {}", aaw_model::pyfmt::float_repr(*bpm), beat_text(&at));
            }
            TempoRemove { at } => {
                let at = beat_at(at)?;
                let mut steps: Vec<(BigRational, f64)> = self.tempo().steps().iter().map(|s| (s.beat.clone(), s.bpm)).collect();
                let i = steps.iter().position(|s| s.0 == at).ok_or_else(|| {
                    let at_text = beat_text(&at);
                    format!("The tempo has no step at beat {at_text}; daw tempo list gives its steps")
                })?;
                if i == 0 {
                    return Err("The step at beat 0 is the song's opening tempo: daw tempo set --at 1 changes it, and daw tempo clear goes back to one tempo".into());
                }
                steps.remove(i);
                self.write_tempo(steps)?;
                out.label = format!("Remove the tempo step at beat {}", beat_text(&at));
            }
            TempoFollow { clip, pins, bpm, bar, keep_time } => {
                self.tempo_follow(clip, pins, *bpm, *bar, *keep_time, &mut out)?;
            }
            TempoClear => {
                let master = vec![Step::Key("master".into())];
                if self.root.get("master").is_some() {
                    if let Some(i) = self.lane(&master, aaw_model::TEMPO_PARAM) {
                        self.take(&master, "automation", i)?;
                    }
                }
                out.label = "Keep one tempo".into();
            }
            LaneRemove { owner, param } => {
                let loc = self.owner(owner)?;
                let i = self.lane(&loc, param).ok_or_else(|| format!("{owner} has no lane {param}"))?;
                self.take(&loc, "automation", i)?;
                out.label = format!("Remove lane {} {param}", self.text(&loc));
            }
            PointAdd { owner, param, fields } => {
                let loc = self.owner(owner)?;
                // A point of the tempo is a step: it holds unless it says otherwise.
                let mut fields = fields.clone();
                if Self::is_master(&loc) && param == aaw_model::TEMPO_PARAM {
                    fields.entry("curve").or_insert_with(|| Json::String("hold".into()));
                }
                let point = map_node(&fields)?;
                let at = exact(point.get("at"));
                match self.lane(&loc, param) {
                    Some(i) => {
                        let lane = [loc.clone(), vec![Step::Key("automation".into()), Step::Index(i)]].concat();
                        let slot = Self::point_slot(self.node(&lane).get("points").map_or(&[], Node::items), at.as_ref());
                        out.made.push(self.insert(&lane, "points", Some(slot), point)?);
                    }
                    None => {
                        let mut lane = indexmap::IndexMap::new();
                        lane.insert("param".to_string(), Node::Leaf(Value::str(param)));
                        lane.insert("points".to_string(), Node::List(Vec::new()));
                        self.insert(&loc, "automation", None, Node::Map(lane))?;
                        let i = self.lane(&loc, param).expect("lane");
                        let lane = [loc.clone(), vec![Step::Key("automation".into()), Step::Index(i)]].concat();
                        out.made.push(self.insert(&lane, "points", None, point)?);
                    }
                }
                if let Some(i) = self.lane(&loc, param) {
                    self.check_tempo_steps(&[loc.clone(), vec![Step::Key("automation".into()), Step::Index(i)]].concat())?;
                }
                out.label = format!("Add point to {} {param}", self.text(&loc));
            }
            PointSet { point, fields } => {
                let (lane, i) = self.member(point, "points", "an automation point")?;
                let loc = [lane.clone(), vec![Step::Key("points".into()), Step::Index(i)]].concat();
                self.merge(&loc, fields)?;
                if fields.contains_key("at") {
                    // Keep the lane in time order.
                    let item = self.take(&lane, "points", i)?;
                    let at = exact(item.node.get("at"));
                    let slot = Self::point_slot(self.node(&lane).get("points").map_or(&[], Node::items), at.as_ref());
                    self.list(&lane, "points")?.insert(slot, item);
                }
                self.check_tempo_steps(&lane)?;
                // Named for its lane, which a person can find, not its handle.
                let param = self.node(&lane).field("param").unwrap_or_default().to_string();
                let owner = self.text(&lane[..lane.len().saturating_sub(2)]);
                out.label = format!("Change point of {owner} {param}");
            }
            PointRemove { point } => {
                let (lane, i) = self.member(point, "points", "an automation point")?;
                if i == 0 && self.is_tempo_lane(&lane) && self.node(&lane).get("points").map_or(0, |p| p.items().len()) > 1 {
                    return Err(OPENING_STEP.into());
                }
                let param = self.node(&lane).field("param").unwrap_or_default().to_string();
                let owner = self.text(&lane[..lane.len().saturating_sub(2)]);
                let loc = [lane, vec![Step::Key("points".into()), Step::Index(i)]].concat();
                self.remove_at(&loc)?;
                out.label = format!("Remove point of {owner} {param}");
            }
            SectionAdd { id, at, length_beats } => {
                let mut f = Fields::new();
                f.insert("id".into(), Json::String(id.clone()));
                f.insert("at".into(), at.clone());
                f.insert("length_beats".into(), length_beats.clone());
                out.made.push(self.insert(&[], "sections", None, map_node(&f)?)?);
                out.label = format!("Add section {id}");
            }
            SectionMove { section, at, with_content: true } => {
                self.section_move_content(&mut out, section, &beat_at(at)?)?;
            }
            SectionMove { section, at, with_content: false } => {
                let loc = self.at(&format!("sections.{section}"))?;
                self.set_leaf(&loc, "at", json_value(at)?);
                out.label = format!("Move section {section} to {}", short(at));
            }
            SectionRemove { section, with_content: true } => {
                self.section_remove_content(&mut out, section)?;
            }
            SectionRemove { section, with_content: false } => {
                let loc = self.at(&format!("sections.{section}"))?;
                out.label = format!("Remove {}", self.remove_at(&loc)?);
            }
            SectionDuplicate { section, to, id } => {
                let to = to.as_ref().map(beat_at).transpose()?;
                self.section_duplicate(&mut out, section, to.as_ref(), id.as_deref())?;
            }
            MarkerAdd { at, text, id } => {
                let at = at.as_ref().ok_or("A marker needs a beat where no host is playing the song: daw marker add PROJECT AT")?;
                let beat = beat_at(at)?;
                let id = match id {
                    Some(id) => id.clone(),
                    None => {
                        let ids: Vec<&str> = self.markers().iter().filter_map(|m| m.node.field("id")).collect();
                        next_id(&ids, "m")
                    }
                };
                let mut f = Fields::new();
                f.insert("id".into(), json!(id));
                f.insert("at".into(), to_json(&beat_value(&beat)));
                f.insert("text".into(), json!(text));
                let slot = Self::point_slot(self.markers(), Some(&beat));
                out.made.push(self.insert(&[], "markers", Some(slot), map_node(&f)?)?);
                out.report.insert("marker".into(), json!(id));
                out.label = format!("Add marker {id} {}", self.marker_place(&beat, text));
            }
            MarkerMove { marker, at } => {
                let i = self.marker(marker)?;
                let beat = beat_at(at)?;
                let mut item = self.take(&[], "markers", i)?;
                set(&mut item.node, "at", beat_value(&beat));
                let (id, text) = (item.node.field("id").unwrap_or("?").to_string(), item.node.field("text").unwrap_or_default().to_string());
                let slot = Self::point_slot(self.markers(), Some(&beat));
                self.list(&[], "markers")?.insert(slot, item);
                out.label = format!("Move marker {id} to {}", self.marker_place(&beat, &text).trim_start_matches("in "));
            }
            MarkerText { marker, text } => {
                let i = self.marker(marker)?;
                let loc = vec![Step::Key("markers".into()), Step::Index(i)];
                let id = self.name(&loc);
                self.set_leaf(&loc, "text", Value::str(text));
                out.label = if text.is_empty() { format!("Clear marker {id}'s text") } else { format!("Marker {id}: {text}") };
            }
            MarkerRemove { markers, all } => {
                let mut places: Vec<usize> = if *all {
                    (0..self.markers().len()).collect()
                } else if markers.is_empty() {
                    return Err("Name the markers to remove, or all of them".into());
                } else {
                    markers.iter().map(|m| self.marker(m)).collect::<Result<_>>()?
                };
                places.sort_unstable();
                places.dedup();
                let mut ids = Vec::new();
                for &i in places.iter().rev() {
                    ids.push(self.take(&[], "markers", i)?.node.field("id").unwrap_or("?").to_string());
                }
                ids.reverse();
                out.label = match ids.as_slice() {
                    [id] => format!("Remove marker {id}"),
                    ids => format!("Remove {}", count(ids.len(), "marker")),
                };
                out.report.insert("removed".into(), json!(ids));
            }
            RangeCopy { start, length, to, insert, tracks } => {
                self.range_copy(&mut out, &beat_at(start)?, &beat_at(length)?, &beat_at(to)?, *insert, tracks, None)?;
            }
            RangeInsert { at, length, tracks } => {
                self.range_insert(&mut out, &beat_at(at)?, &beat_at(length)?, tracks)?;
            }
            RangeDelete { start, length, tracks } => {
                self.range_delete(&mut out, &beat_at(start)?, &beat_at(length)?, tracks)?;
            }
            RangeClear { start, length, tracks } => {
                self.range_clear(&mut out, &beat_at(start)?, &beat_at(length)?, tracks)?;
            }
            RangePaste { copied, at, track } => {
                self.range_paste(&mut out, copied, &beat_at(at)?, track.as_deref())?;
            }
            Batch { commands, label } => {
                let mut labels = Vec::new();
                let mut also = Vec::new();
                for (n, c) in commands.iter().enumerate() {
                    if c.kind() != Kind::Edit || matches!(c, Apply { .. } | VersionRestore { .. }) {
                        return Err(format!("batch command {n}: {} cannot be batched", c.op()));
                    }
                    let o = self.run(c).map_err(|e| format!("batch command {n} ({}): {e}", c.op()))?;
                    labels.push(o.label);
                    also.extend(o.also);
                    out.made.extend(o.made);
                    out.report.extend(o.report);
                }
                self.also = also;
                out.label = match (label, labels.len()) {
                    (Some(label), _) => label.clone(),
                    (None, 1) => labels.remove(0),
                    (None, n) => format!("Batch of {n}: {}", labels.join("; ")),
                };
            }
            Apply { .. } => return Err("apply replaces the whole song; the session applies it".into()),
            VersionRestore { .. } => return Err("version.restore replaces the whole song; the session restores it".into()),
            other => return Err(format!("{} is not an edit", other.op())),
        }
        // What this command noted itself, after what the commands it ran noted.
        out.also.extend(std::mem::take(&mut self.also));
        Ok(out)
    }

    /// The song's markers, in time order.
    pub(crate) fn markers(&self) -> &[Item] {
        self.root.get("markers").map_or(&[][..], Node::items)
    }

    /// The place among the markers of the one a command names: by its ID,
    /// its handle or its path.
    fn marker(&self, name: &str) -> Result<usize> {
        let path = if name.starts_with('@') || name.starts_with("markers.") { name.to_string() } else { format!("markers.{name}") };
        let known = || {
            let ids: Vec<&str> = self.markers().iter().filter_map(|m| m.node.field("id")).collect();
            if ids.is_empty() {
                format!("{name} is not a marker; the song has none")
            } else {
                format!("{name} is not a marker; the markers are {}", ids.join(", "))
            }
        };
        match self.at(&path).map_err(|_| known())?.as_slice() {
            [Step::Key(k), Step::Index(i)] if k == "markers" => Ok(*i),
            _ => Err(known()),
        }
    }

    /// Where a marker is, for a label: "in bar 9", and its text after it.
    fn marker_place(&self, beat: &BigRational, text: &str) -> String {
        let (bar, _) = self.meter().bar_beat(num_traits::ToPrimitive::to_f64(beat).unwrap_or(0.0));
        if text.is_empty() {
            format!("in bar {bar}")
        } else {
            format!("in bar {bar}: {text}")
        }
    }

    /// The ID of the track or return at `loc`, for labels.
    pub(crate) fn name(&self, loc: &[Step]) -> String {
        self.node(loc).field("id").unwrap_or("?").to_string()
    }

    /// Writes the song's tempo as steps of (beat, bpm), the first at beat 0:
    /// the master's tempo lane, a point a step, or with one step no lane and
    /// that tempo the session's.
    pub(crate) fn write_tempo(&mut self, steps: Vec<(BigRational, f64)>) -> Result<()> {
        let map = aaw_model::TempoMap::from_points(self.tempo().opening(), steps);
        let master = vec![Step::Key("master".into())];
        if self.root.get("master").is_none() {
            self.root.map_mut().expect("the song").insert("master".into(), Node::Map(indexmap::IndexMap::new()));
        }
        let existing = self.lane(&master, aaw_model::TEMPO_PARAM);
        if let Some(bpm) = map.constant_tempo() {
            if let Some(i) = existing {
                self.take(&master, "automation", i)?;
            }
            let session = self.root.get_mut("session").and_then(Node::map_mut).ok_or("The song has no session")?;
            session.insert("tempo".into(), Node::Leaf(Value::Float(bpm)));
            return Ok(());
        }
        let points: Vec<Json> = map
            .steps()
            .iter()
            .map(|s| serde_json::json!({"at": to_json(&beat_value(&s.beat)), "value": s.bpm, "curve": "hold"}))
            .collect();
        let points = Node::new(&json_value(&Json::Array(points))?);
        match existing {
            Some(i) => {
                let lane = [master.clone(), vec![Step::Key("automation".into()), Step::Index(i)]].concat();
                self.node_mut(&lane).map_mut().expect("lane").insert("points".into(), points);
            }
            None => {
                let mut lane = indexmap::IndexMap::new();
                lane.insert("param".to_string(), Node::Leaf(Value::str(aaw_model::TEMPO_PARAM)));
                lane.insert("points".to_string(), points);
                self.insert(&master, "automation", None, Node::Map(lane))?;
            }
        }
        Ok(())
    }

    /// The song's tempo map: its master's tempo lane, or its one tempo.
    pub(crate) fn tempo(&self) -> std::sync::Arc<aaw_model::TempoMap> {
        let opening = number(self.root.get("session").and_then(|s| s.get("tempo"))).unwrap_or(144.0);
        let lanes = self.root.get("master").and_then(|m| m.get("automation"));
        let lane = lanes.and_then(|l| l.items().iter().find(|i| i.node.field("param") == Some(aaw_model::TEMPO_PARAM)));
        let points = lane.and_then(|l| l.node.get("points")).map_or(Vec::new(), |p| {
            p.items().iter().filter_map(|i| Some((exact(i.node.get("at"))?, number(i.node.get("value"))?))).collect()
        });
        std::sync::Arc::new(aaw_model::TempoMap::from_points(opening, points))
    }

    /// The song's time signature, 4/4 when the song has none it reads.
    pub(crate) fn meter(&self) -> aaw_model::Meter {
        self.root
            .get("session")
            .and_then(|s| s.get("time_signature"))
            .and_then(|v| v.text())
            .and_then(|t| aaw_model::Meter::parse(t).ok())
            .unwrap_or_default()
    }

    /// Where the audio clip at `loc` is on the timeline and in its file.
    fn span(&self, loc: &[Step]) -> Result<Span> {
        self.audio_span(self.node(loc))
    }

    /// An audio clip's span, with its file's length when the edit has the
    /// project's folder and the file reads.
    pub(crate) fn audio_span(&self, clip: &Node) -> Result<Span> {
        let mut span = Span::of(clip, &self.tempo())?;
        span.file = clip.field("sample").and_then(|s| self.file_seconds(s));
        Ok(span)
    }

    /// How long a sample's file is, in seconds.
    fn file_seconds(&self, sample: &str) -> Option<f64> {
        let path = self.root.get("samples")?.get(sample)?.field("path")?;
        let dir = self.dir.as_ref()?;
        aaw_engine::sndfile::info(&dir.join(path)).ok().map(|info| info.seconds())
    }

    fn audio_name(&self, loc: &[Step]) -> String {
        let n = self.node(loc);
        format!(
            "{} at {}",
            n.field("sample").unwrap_or("?"),
            n.get("at").map_or_else(|| "?".into(), |a| short(&node_json(a)))
        )
    }

    /// The fades of a join: the entering clip starts `lead_ms` before its beat
    /// and fades in within that lead, and the leaving one fades out over `ms`
    /// from where the entering one starts.
    fn crossfade(&mut self, leaving: &[Step], entering: &[Step], ms: Option<f64>, in_ms: Option<f64>, lead_ms: Option<f64>) {
        let lead = lead_ms.unwrap_or(5.0);
        let out = ms.unwrap_or(12.0);
        let into = in_ms.unwrap_or_else(|| (lead - 1.0).max(0.0).min(out));
        self.set_leaf(entering, "lead_ms", Value::Float(lead));
        self.set_leaf(leaving, "fade_out_ms", Value::Float(out));
        self.set_leaf(entering, "fade_in_ms", Value::Float(into));
    }

    /// A note clip described by its ID, or an audio clip by its sample, and
    /// its beat, for labels.
    fn clip_name(&self, loc: &[Step]) -> String {
        let n = self.node(loc);
        format!(
            "{} at {}",
            n.field("id").or_else(|| n.field("sample")).unwrap_or("?"),
            n.get("at").map_or_else(|| "0".into(), |a| short(&node_json(a)))
        )
    }

    /// The next `clipN` no note clip of the song has, as the model gives.
    pub(crate) fn next_clip_id(&self) -> String {
        let ids: Vec<&str> = self
            .root
            .get("tracks")
            .map_or(&[][..], Node::items)
            .iter()
            .filter(|t| t.node.field("type") == Some("midi"))
            .flat_map(|t| t.node.get("clips").map_or(&[][..], Node::items))
            .filter_map(|c| c.node.field("id"))
            .collect();
        next_id(&ids, "clip")
    }

    /// One note clip of the note clips at `locs`, in the order they play:
    /// from the first's start to the last's end, with every note that played,
    /// where it played and cut where its clip or its loop cut it, a looped
    /// clip's repetitions laid out as notes. A note that did not play, before
    /// its clip or at or after its end or its loop's, is left out. The first
    /// clip's fields and note IDs are kept; a note of another clip keeps its
    /// ID where no note has it yet, and a repetition's copy is named anew.
    fn joined_notes(&mut self, locs: &[Loc]) -> Result<Node> {
        let starts: Vec<BigRational> = locs.iter().map(|l| exact(self.node(l).get("at")).unwrap_or_default()).collect();
        let lengths: Vec<BigRational> = locs.iter().map(|l| exact(self.node(l).get("length_beats")).unwrap_or_default()).collect();
        let start = starts.iter().min().cloned().unwrap_or_default();
        let end = starts.iter().zip(&lengths).map(|(s, l)| s + l).max().unwrap_or_default();
        let mut notes: Vec<(Option<u64>, Node)> = Vec::new();
        let mut ids: Vec<String> = Vec::new();
        for (k, loc) in locs.iter().enumerate() {
            let node = self.node(loc);
            let offset = &starts[k] - &start;
            let length = lengths[k].clone();
            let every = exact(node.get("loop_beats")).filter(|e| e.is_positive()).unwrap_or_else(|| length.clone());
            // Where the clip starts in its loop: a repetition plays from
            // `into` in its notes, a note sounding there from its start.
            let mut into = exact(node.get("loop_offset_beats")).filter(|_| node.get("loop_beats").is_some()).unwrap_or_default();
            let mut base = BigRational::zero();
            let mut first = true;
            while base < length {
                for n in node.get("notes").map_or(&[][..], Node::items) {
                    let written = exact(n.node.get("at")).unwrap_or_default();
                    let duration = exact(n.node.get("duration")).unwrap_or_default();
                    if written.is_negative() || written >= every {
                        continue;
                    }
                    let at = written.clone().max(into.clone());
                    if &base + &at - &into >= length {
                        continue;
                    }
                    let stop = [&written + &duration, every.clone(), &length - &base + &into].into_iter().min().unwrap_or_default();
                    if stop <= at {
                        continue;
                    }
                    let mut copy = n.node.clone();
                    set(&mut copy, "at", beat_value(&(&offset + &base + &at - &into)));
                    set(&mut copy, "duration", beat_value(&(&stop - &at)));
                    let id = n.node.field("id").map(str::to_string);
                    let keeps = first && written == at && id.as_ref().is_some_and(|id| !ids.contains(id));
                    match (keeps, id) {
                        (true, Some(id)) => ids.push(id),
                        _ => {
                            if let Some(m) = copy.map_mut() {
                                m.shift_remove("id");
                            }
                        }
                    }
                    // A note of the first clip, played once, is the note it was.
                    let handle = (k == 0 && first && written == at).then_some(n.handle);
                    notes.push((handle, copy));
                }
                base += &every - &into;
                into = BigRational::zero();
                first = false;
            }
        }
        let mut out = self.node(&locs[0]).clone();
        set(&mut out, "at", beat_value(&start));
        set(&mut out, "length_beats", beat_value(&(&end - &start)));
        if let Some(m) = out.map_mut() {
            m.shift_remove("loop_beats");
            m.shift_remove("loop_offset_beats");
        }
        let items: Vec<Item> = notes
            .into_iter()
            .map(|(handle, node)| Item {
                handle: handle.unwrap_or_else(|| self.fresh()),
                node,
            })
            .collect();
        if let Some(m) = out.map_mut() {
            m.insert("notes".into(), Node::List(items));
        }
        self.name_notes(&mut out);
        Ok(out)
    }

    /// Why two clips that meet are not one music, for a refused join.
    fn not_one_music(&self, kind: crate::range::Kind, left: &Node, right: &Node, a: &str, b: &str) -> String {
        use crate::range::Kind;
        let same = |key: &str| left.get(key).map(node_json) == right.get(key).map(node_json);
        if exact(left.get("loop_beats")).is_some() || exact(right.get("loop_beats")).is_some() {
            return format!("{a} and {b} are not two halves of one loop, the second going on from where the first leaves it; turn the loop off first (clip loop CLIP off)");
        }
        match kind {
            Kind::Audio if !same("sample") => format!("{a} and {b} play different files, so one clip cannot play what they play"),
            Kind::Audio => {
                let (l, r) = (Span::of(left, &self.tempo()), Span::of(right, &self.tempo()));
                match (l, r) {
                    (Ok(l), Ok(r)) if l.end.is_none_or(|end| (end - r.start).abs() >= 1e-9) => format!(
                        "{b} does not go on in the file from where {a} leaves, so one clip cannot play what they play; a join is of clips that were one, as audio split leaves them"
                    ),
                    _ => format!("{a} and {b} differ in gain, fade curve, tempo or stretch, so one clip cannot play what they play"),
                }
            }
            Kind::Note => format!("{a} and {b} cannot be joined"),
        }
    }

    /// Gives a note clip's notes that have no ID the next free `nN`, as the
    /// model would, so that later commands of a batch can name them.
    fn name_notes(&self, clip: &mut Node) {
        let Some(notes) = clip.get_mut("notes").and_then(Node::items_mut) else { return };
        for i in 0..notes.len() {
            if notes[i].node.field("id").is_none() {
                let ids: Vec<&str> = notes.iter().filter_map(|n| n.node.field("id")).collect();
                let id = next_id(&ids, "n");
                set(&mut notes[i].node, "id", Value::Str(id));
            }
        }
    }

    pub(crate) fn is_midi(&self, track: &[Step]) -> bool {
        self.node(track).field("type") == Some("midi")
    }

    /// How many beats a note clip lasts.
    pub(crate) fn clip_span(&self, clip: &Node) -> Option<BigRational> {
        exact(clip.get("length_beats"))
    }

    /// The first beat at or after `beat` where no clip of `track` starts:
    /// past the run of clips that follow one another from it, each starting
    /// where the last ends; and the index of the last clip of the run, if any.
    fn past_run(&self, track: &[Step], mut beat: BigRational) -> (BigRational, Option<usize>) {
        let clips = self.node(track).get("clips").map_or(&[][..], Node::items);
        let mut last = None;
        loop {
            let ends = clips
                .iter()
                .enumerate()
                .filter(|(_, c)| exact(c.node.get("at")).unwrap_or_default() == beat)
                .filter_map(|(j, c)| self.clip_span(&c.node).map(|l| (&beat + l, j)))
                .max();
            match ends {
                Some((end, j)) if end > beat => (beat, last) = (end, Some(j)),
                _ => return (beat, last),
            }
        }
    }

    fn midi_track(&self, id: &str) -> Result<Loc> {
        let loc = self.track(id)?;
        if !self.is_midi(&loc) {
            return Err(format!("{id} is not a MIDI track"));
        }
        Ok(loc)
    }

    /// The audio clip a path names, if it names one.
    pub(crate) fn audio_clip(&self, path: &str) -> Option<Loc> {
        let (owner, i) = self.member(path, "audio", "an audio clip").ok()?;
        Some([owner, vec![Step::Key("audio".into()), Step::Index(i)]].concat())
    }

    /// The notes a text writes from `at` beats after a clip's start, on a
    /// grid of `grid` beats, 1/4 unless given, with the song's bars.
    fn written(&self, text: &str, grid: Option<&Json>, at: &BigRational) -> Result<aaw_model::note_text::Parsed> {
        let grid = match grid {
            Some(g) => beat_at(g)?,
            None => BigRational::new(1.into(), 4.into()),
        };
        aaw_model::note_text::parse(text, &grid, &self.meter().bar(), at)
    }

    /// The note clip a path names.
    fn note_clip(&self, path: &str) -> Result<Loc> {
        let (owner, i) = self.member(path, "clips", "a clip")?;
        Ok([owner, vec![Step::Key("clips".into()), Step::Index(i)]].concat())
    }

    /// The notes paths name, each as its clip and its index there: a note, or
    /// a note clip for all of its notes. Each note once.
    fn notes_of(&self, paths: &[String]) -> Result<Vec<(Loc, usize)>> {
        if paths.is_empty() {
            return Err("Name a note or a note clip".into());
        }
        let mut out: Vec<(Loc, usize)> = Vec::new();
        for path in paths {
            let loc = self.at(path)?;
            match loc.as_slice() {
                [clip @ .., Step::Key(k), Step::Index(i)] if k == "notes" => out.push((clip.to_vec(), *i)),
                [owner @ .., Step::Key(k), Step::Index(_)] if k == "clips" && self.is_midi(owner) => {
                    let n = self.node(&loc).get("notes").map_or(0, |n| n.items().len());
                    out.extend((0..n).map(|i| (loc.clone(), i)));
                }
                _ => return Err(format!("{path} is not a note or a note clip")),
            }
        }
        let mut seen = Vec::new();
        out.retain(|x| {
            let new = !seen.contains(x);
            seen.push(x.clone());
            new
        });
        Ok(out)
    }

    /// A MIDI track's sampler, made empty where the track has no instrument.
    fn sampler(&mut self, track: &[Step]) -> Result<Loc> {
        let instrument = self.node(track).get("instrument");
        if matches!(instrument, None | Some(Node::Leaf(Value::None))) {
            // Pads added by name, or keys mapped, on a track with no
            // instrument make a kit: a Drum Rack.
            let empty = aaw_model::json_value(r#"{"sampler": {"drum_rack": true, "pads": {}, "map": []}}"#).map_err(|e| e.to_string())?;
            self.node_mut(track).map_mut().expect("a track").insert("instrument".into(), Node::new(&empty));
        }
        let loc = [track.to_vec(), vec![Step::Key("instrument".into()), Step::Key("sampler".into())]].concat();
        match self.node(track).get("instrument").and_then(|i| i.get("sampler")) {
            Some(Node::Map(_)) => Ok(loc),
            _ => Err(format!("{} has an instrument that is not a sampler", self.name(track))),
        }
    }

    /// A MIDI track's synth.
    fn synth(&self, track: &str) -> Result<Loc> {
        let loc = self.midi_track(track)?;
        match self.node(&loc).get("instrument").and_then(|i| i.get("synth")) {
            Some(Node::Map(_)) => Ok([loc, vec![Step::Key("instrument".into()), Step::Key("synth".into())]].concat()),
            _ => Err(format!("{track} has no synth; daw synth add attaches one")),
        }
    }

    /// Removes a track's lanes on `instrument.FIELD` whose field its
    /// instrument no longer has, after the instrument is replaced.
    fn drop_instrument_lanes(&mut self, track: &[Step]) -> Result<()> {
        // The instrument as validation fills it in, so a lane on a field at
        // its default stays.
        let instrument = self.node(track).get("instrument").and_then(|i| aaw_model::Instrument::parse(&i.value()).ok());
        let synth = instrument.as_ref().and_then(|i| i.synth().cloned());
        // An instrument of the person's own keeps the lanes on the fields its
        // manifest lets a lane move, or every field's while it is not
        // installed.
        let device = instrument.as_ref().and_then(|i| i.device()).map(|d| {
            crate::devices::find(self.dir.as_deref(), &d.name)
                .ok()
                .map(|x| x.manifest.fields.iter().filter(|f| f.lane).map(|f| f.name.clone()).collect::<Vec<_>>())
        });
        let name = self.text(track);
        let lanes = self.list(track, "automation")?;
        let mut notes = Vec::new();
        lanes.retain(|lane| {
            let Some(param) = lane.node.field("param") else { return true };
            let Some(field) = param.strip_prefix("instrument.") else { return true };
            let kept = match &device {
                Some(fields) => field.strip_prefix("fields.").is_some_and(|f| fields.as_ref().is_none_or(|names| names.iter().any(|n| n == f))),
                None => synth.as_ref().is_some_and(|s| aaw_model::rules::synth_param(s, field).is_ok()),
            };
            if !kept {
                notes.push(format!("{name}: removed lane {param}"));
            }
            kept
        });
        self.also.extend(notes);
        Ok(())
    }

    /// Where a track's pads are: its own, or its sampler's on a MIDI track,
    /// which is made if the track has no instrument.
    /// A MIDI track's sampler's pads, a Drum Rack made when it has no
    /// instrument. An audio track has none.
    fn pads(&mut self, track: &str) -> Result<Loc> {
        let loc = self.drum_track(track)?;
        let sampler = self.sampler(&loc)?;
        Ok([sampler, vec![Step::Key("pads".into())]].concat())
    }

    fn pad(&self, track: &str, pad: &str) -> Result<Loc> {
        let loc = self.drum_track(track)?;
        self.at(&format!("{}.instrument.sampler.pads.{pad}", self.text(&loc)))
    }

    /// A track that holds pads: a MIDI track. Pads on an audio track are
    /// gone with patterns (D191).
    fn drum_track(&self, track: &str) -> Result<Loc> {
        let loc = self.track(track)?;
        if !self.is_midi(&loc) {
            return Err(format!("{track} is an audio track; a pad belongs to a MIDI track's Drum Rack or Sampler (daw track add SONG ID makes a MIDI track)"));
        }
        Ok(loc)
    }
}

/// `prefix` and one more than the highest number among IDs of that form.
/// `id` with a number on it that `ids` does not have: `glue-2`, then `glue-3`.
fn numbered(id: &str, ids: &[String]) -> String {
    let mut n = 2;
    while ids.contains(&format!("{id}-{n}")) {
        n += 1;
    }
    format!("{id}-{n}")
}

fn next_id(ids: &[&str], prefix: &str) -> String {
    let n = ids
        .iter()
        .filter_map(|id| id.strip_prefix(prefix))
        .filter(|n| !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|n| n.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", n + 1)
}

/// `stem` if it is free, else the first free of `stem-2`, `stem-3`, ….
pub fn unique(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(stem) {
        return stem.to_string();
    }
    (2..).map(|n| format!("{stem}-{n}")).find(|name| !taken(name)).expect("a free name")
}

/// A name as an ID allows it: lower-case letters, digits, `-` and `_`,
/// starting with a letter, and not too long to read in a header. A name
/// with nothing of that is `fallback`.
pub fn ident(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    let out = if out.starts_with(|c: char| c.is_ascii_lowercase()) { out.to_string() } else { format!("s-{out}") };
    let out: String = out.chars().take(24).collect();
    match out.trim_matches('-') {
        "s" | "" => fallback.to_string(),
        name => name.to_string(),
    }
}

/// "1 note", "3 notes".
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A number with its sign: +12, -1/3.
fn signed(text: &str) -> String {
    if text.starts_with('-') {
        text.to_string()
    } else {
        format!("+{text}")
    }
}

/// A list item's place in its list.
fn index_of(loc: &[Step]) -> usize {
    let Some(Step::Index(i)) = loc.last() else { unreachable!("an item of a list") };
    *i
}

/// What a move of a track or a group says it did: into a group, out of
/// one, or to a place.
fn moved_label(what: &str, name: &str, was: Option<&str>, to: Option<&str>, index: Option<usize>) -> String {
    match (was, to) {
        (a, b) if a == b => match index {
            Some(i) => format!("Move {what} {name} to position {i}"),
            None => format!("Move {what} {name}"),
        },
        (_, Some(g)) => format!("Move {what} {name} into group {g}"),
        (Some(g), None) => format!("Move {what} {name} out of group {g}"),
        (None, None) => unreachable!(),
    }
}
