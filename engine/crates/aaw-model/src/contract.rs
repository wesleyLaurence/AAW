//! The authoring contract `daw describe` prints: what a song's fields mean,
//! a line for each field generated from the JSON Schema, and with `--schema`
//! the JSON Schema itself.
//!
//! `schema.json` is the schema of the whole document, in the form pydantic
//! generated it from the Python model. A test holds it to what validation
//! accepts and to the defaults the model fills in, so a change to a field must
//! change both.

use crate::rules::{band_params, effect_params, Domain};
use crate::{EFFECT_TYPES, MIDI_EFFECT_TYPES};
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// The topics described here. `batch`, listed among them by `topics`, is
/// described by `daw` from the host's commands.
pub const TOPICS: &[&str] = &["start", "recipes", "project", "sampler", "synth", "midi", "effects", "plugins", "automation", "tempo", "edit", "check", "samples", "beats", "joins", "export", "listen", "reference", "separate", "generate"];

static SCHEMA: LazyLock<Json> =
    LazyLock::new(|| serde_json::from_str(include_str!("schema.json")).expect("schema.json is JSON"));

const PROJECT: &[(&str, &str)] = &[
    ("time", "All at/duration/length_beats fields are quarter-note beats, whatever the time signature. at is zero-based. Use fraction strings for triplets. session.time_signature is N/D, 1 to 32 beats over 1, 2, 4, 8 or 16, 4/4 unless set: a bar of 3/4 is 3 beats, of 6/8 3 and of 7/8 3.5. It is one for the whole song and sets the bars, the grid, the metronome's count and the beats of an exported MIDI file; daw set PROJECT session.time_signature 3/4 changes it."),
    ("patterns", "Songs made before note clips played drums with patterns: pads on a track that is not type: midi, and pattern clips that played them. The song holds none now. A song that still has them is converted the first time the host or any command reads it from its file: each such track becomes a MIDI track of the same name whose Drum Rack holds its pads, a pad named as a General MIDI drum on that drum's key (kick C2, snare D2, closed hat F#2, open hat A#2) and the rest from C2 up, and each pattern clip a note clip of the same hits, looped over the pattern when it repeated; a hit transposed by its event plays a copy of its pad moved as far, and audio clips on such a track move to a track ID-audio beside it with the same mixer and effects. It sounds as it did, and the song as it was is kept beside it as song.before-drum-rack.yaml. Such a song given as text, to daw model or in a patch, is refused. Drums are a Drum Rack on a MIDI track playing note clips, as daw describe start builds them (daw describe sampler.drum_rack, midi.drums)."),
    ("pitch", "sample.root_note includes octave, e.g. C2. A pitched map entry plays its pad at the note's pitch. Repitch changes length. daw samples analyze measures pitch; import --root-note auto uses it; check warns when a declared root disagrees with the audio."),
    ("samples", "sample.path is a file in the project that libsndfile reads: mono or stereo WAV, AIFF or FLAC. daw samples import copies such a file in, and decodes .m4a and .mp3 once to 32-bit float WAV, with the original's hash as source_sha256; a decoded file can peak a little above full scale. Copy-protected files cannot be decoded. check warns of a sample the engine cannot read."),
    ("gate", "A gate pad's voice releases at the note's end; it never sustains beyond sample length."),
    ("choke", "Pads sharing a choke_group within a Drum Rack release on the next hit in that group: a closed hat cuts the open one off."),
    ("names", "A track's, a group's and a return's id is what the song and every command name it by: letters, digits, - and _ from a letter, as lead-vox. Its name is what the person calls it, any one line of text up to 64 characters, as \"Lead Vox\" or \"808 (sub)\", and the app shows the name in place of the ID; without one the ID is its name. daw inspect and daw map give both. Every command that takes a row's ID takes its exact name too, quoted, and so do paths: daw set PROJECT \"tracks.Lead Vox.gain_db\" -3; a name two rows share is refused there, to be told apart by ID. daw set PROJECT tracks.ID.name \"Lead Vox\" names a row and daw remove PROJECT tracks.ID.name takes the name away; daw track add PROJECT ID --name TEXT makes one named. Renaming in the app sets the name and leaves the ID, so what refers to the row does not move; daw track rename, group rename and return rename change the ID and what refers to it. Sends, groups, sidechains, inputs and lanes store IDs."),
    ("colors", "A track, a group, a return and a clip take a color, as the app draws them: color is one of red, coral, orange, amber, yellow, lime, green, teal, cyan, blue, violet, orchid, rose, pink, peach, sand, olive, mint, sky, lavender, brown, slate, silver, white. A clip without one takes its track's; a track or a group without one takes one by its place in the song; a return without one has none. A track added in a group, by track.add with group or daw track add --group, takes the color the group is drawn in as its own unless given one; the group's color changed later does not change it, and daw group color-tracks PROJECT G gives every track under G, in the groups within it too, the color G is drawn in, as one step. daw set PROJECT tracks.ID.color white colors a row and daw remove PROJECT tracks.ID.color takes it away; daw clip color PROJECT CLIP... COLOR colors clips, note clips or audio clips, as one step, and none takes their own away."),
    ("mix", "gain_db is dB. pan is -1 left to +1 right. Mono pads use equal-power pan. Stereo pads/tracks use balance. mute wins over solo."),
    ("active", "A clip with active: false, a note clip or an audio clip, is deactivated: it stays where it is and in the song's length and plays nothing, as 0 deactivates the selected clips in the app and in Ableton. daw clip deactivate SONG CLIP... and daw clip activate SONG CLIP... set it, several clips as one step. The map gives it a letter of its own, deactivated in the legend, where no clip that plays is; check and the stems leave it out."),
    ("length", "The song is as long as what is in it: session.length_beats is the next whole bar after the last clip, automation point or section, set after every edit, and nothing is refused or warned for lying past the end, since a clip placed there moves the end; a marker does not move it. A song with nothing in it is eight bars. daw set session.length_beats is refused; a song saved longer keeps its length until its next edit. The render, the export, the loop set to all and daw map read that end."),
    ("render", "The render ends at session.length_beats, tails past it cut by the end fade. PCM24 stereo mix and aligned FLOAT stems. Clipping fails export. A render goes to renders/ under the first 12 characters of its render_id, and the same song renders to the same folder; renders/ keeps the newest 3 full renders and, apart from them, the newest 3 previews of a track or a section, and removed_renders in the reply lists the folders that went. A render with --output removes nothing. Export what is to be kept."),
    ("editing", "Edit with commands: daw set PATH VALUE, clip move, effect add and the others daw --help lists. While a host runs for the song (the Mac app, daw host or daw play) each command is heard, shown and undoable. daw apply PATCH --expect SHA replaces fields from a JSON merge patch: objects merge, arrays replace, null deletes; SHA is inspect's project_sha256. Writers without a host take a project lock."),
    ("map", "daw map PROJECT prints the song as a grid of tracks by bars, a line of map each. A letter is a clip, and the same letter is the same music: a note clip's notes and length, or its notes and loop when it loops a whole number of times, however many, or an audio clip's part of its file. # is two or more clips of a track sounding at once, : a clip with nothing starting in the cell, as a held chord, and . nothing. Rows above give the bars and the sections; a legend says what each letter is and where it is, and a line a track its instrument, level, range and notes per bar. --per beat or --per 2 (bars) sizes a cell, --from and --to keep beats, --track keeps tracks, --lanes adds a row a lane with ~ where it moves. clips gives each letter's clips by reference, in the order they play."),
    ("markers", "markers[] are notes the person leaves at beats while listening: M in the app drops one where the song is playing, with a few words if they want, too busy or love this. They play nothing, are in no render and do not move the song's end: one past the end stays there, in daw marker list and the app's ruler, until something is placed or it is moved. daw marker list PROJECT reads them in time order: each with its id, at, bar and beat, the bar it is in and the beat of that bar, counted from 1, section, the section over it, its text, and playing, the clips sounding there, a track each, by reference. Read them when the person says here, this bar or my markers, and when an edit's reply carries new_markers, which a running host adds once for the markers the person left since your last command. A marker dropped while the song played is where the playhead was when the key went down, a moment after what was heard: read the bar it is in and what led into it, and ask when it could mean either. The markers are the person's: answer one by changing the music or by saying why not, and remove it with daw marker remove PROJECT ID in the same batch as the edit that answers it ({\"op\": \"marker.remove\", \"markers\": [\"m1\"]}), so that one undo brings both back; leave one that asks for nothing, such as love this, and keep what it marks. daw marker add PROJECT AT --text TEXT leaves one of your own, to point the person at a bar; without AT it lands where a running host is playing. daw marker move PROJECT ID AT and daw marker text PROJECT ID TEXT change one. daw map shows them as a row, ! in a marker's cell, with a line each; range insert and delete move them with their beats, and a marker in deleted beats goes with them."),
    ("projects", "PROJECT is a project's folder, the song.yaml in it, or the project's .aaw beside the song, named for the folder, which the Finder opens with the app and daw init writes; a command given any of the three reaches the same host. daw projects lists the projects open in the app or another host, the window in front first, with each one's title; --all adds the ones the app knows that are not open. daw move and daw copy save a project under another name, as Save As does in the app: a running host carries on there and still answers at the old path, and a command sent there is told where the project is now by project in its result and a notice on stderr."),
    ("notes", "SONG.md, beside the song in the project's folder, is to the project what AGENTS.md is to a code repository: what the song is and is for, the person's instructions for it, where it is heading and what was decided. daw init and the app write it with its four headings, and the project's own AGENTS.md imports it, so an agent that expands imports has it without looking; read it before the first edit otherwise. Vision is the idea, the feel and style, the references and what the song is for, and is the person's: suggest a change to it, never rewrite it. Instructions are the person's rules for this song alone, and an agent never edits them. Direction is where the song is heading, what is wanted next, what is unresolved and what the person liked and disliked that still holds: keep it current. Decisions are settled choices and why, and one that is replaced is rewritten where it stands. It holds no history, no list of sessions or revisions, and nothing a command prints: tracks, clips, tempo and levels come from daw inspect, daw map and daw status. It is read whole in every session, so it stays about a page; past that, propose what to cut and start no second file. Say what you changed in it at the end of a turn that changed it. A skill for this project alone is .claude/skills/NAME/SKILL.md in the project's folder."),
    ("playback", "daw play PROJECT --from BEAT plays through the system's default output, or the device --output names by part of its name; daw audio-device list prints every device the Mac has with its channels, the rates it offers and the one it runs at. The output is opened at the song's sample_rate when the device offers it, and else at the device's own rate with the song resampled to it, so a song at 44100 plays through AirPods at 48000; status.audio says which (resampled). A running host follows the Mac's default output as it changes, and daw audio-device use PROJECT --output NAME --input NAME --buffer FRAMES changes its devices with the song still playing; the app keeps the same choices in Settings › Audio. Samples sounding at the start position are picked up partway through; effects start empty there. Through a running host (the app, daw host) play rolls on past the song's end through empty bars, the metronome with it, until daw stop, and --from and daw locate may be past the end; daw play with no host running stops at the end and exits. A render always runs from the start of the song, at the song's rate."),
    ("effects", "tracks[].effects, groups[].effects, returns[].effects and master.effects are serial insert chains; see daw describe effects."),
    ("returns", "returns[] are reverb/delay buses fed by tracks[].sends and groups[].sends; see daw describe effects."),
    ("groups", "groups[] are buses between tracks and the master, as a drum bus: a track with group: G is summed into G instead of the master, through G's effects, gain_db, pan, mute, solo and sends. A group with group: P is summed into P the same way, so groups nest to any depth: drums and percussion in rhythm, rhythm in the master. The tracks under a group, its own and those of the groups in it, are next to each other in tracks[]; daw group add ID --tracks a,b --groups c,d makes one and moves them together; daw track move SONG T --group G and daw group move SONG G --group P put one in a group, beside its tracks. See daw describe effects."),
    ("automation", "tracks[].automation, groups[].automation, returns[].automation and master.automation move gain, pan, send levels and effect parameters over time; see daw describe automation."),
    ("midi", "A track with type: midi holds note clips and an instrument; see daw describe midi."),
    ("audio", "tracks[].audio lists audio clips: parts of a sample file placed on the track's timeline, for edits of finished songs; see daw describe edit."),
    ("stretch", "pad.source_bpm is the tempo of the pad's sample; the pad then follows session.tempo. An audio clip has the same two fields. pad.stretch says how: repitch (default) plays it faster or slower and its pitch moves; preserve_pitch stretches it in time at its own pitch, and a pad's transpose and a pitched note still repitch. An audio clip's transpose, in semitones with a fraction for less (0.1 is 10 cents), repitches it, shorter as it goes up, with repitch; with preserve_pitch it keeps its length, and with preserve_formants, for a voice, its formants too (daw describe edit.pitch). Stretching happens when the pad's audio is prepared, not while it plays. session.stretcher is signalsmith (built in) or rubberband (the installed rubberband program). check warns past about 8%."),
    ("synth", "A MIDI track's instrument may be the Synth, {synth: {...}}, a polyphonic synthesizer whose whole sound is that mapping; see daw describe synth."),
    ("recording", "tracks[].input is where an audio track records from: {device: NAME, channels: [1]} an input device by part of its name, ignoring case, or default for the input chosen in the audio settings, which {} means too, with one channel for a mono take or two for a stereo one, counted from 1; {track: ID}, {group: ID} or {master: true} the song's own sound, the track after its fader, the group after its chain and fader, or the mix after the master's effects, which is resampling, the same frames the stem has. daw set PROJECT tracks.T.input '{\"device\": \"Scarlett\", \"channels\": [1]}' sets it and daw remove PROJECT tracks.T.input takes it off; a MIDI track has none, and records the notes played through its instrument instead. While a host runs, daw record arm PROJECT TRACK arms a track with an input, or a MIDI track with an instrument (--off disarms), daw record start PROJECT [TRACK...] [--count-in BARS] arms the tracks named and starts: the metronome counts BARS bars in (1 unless given, 0 for none) from the start position, then the song plays and every armed track records, and daw record stop PROJECT, daw stop or the end of the loop ends the take and makes one undoable edit: for an audio track a 32-bit float WAV under samples/, named for the track and the take, added to samples and an audio clip of it on the track from the start position, pulled earlier by the devices' reported latency; for a MIDI track one note clip of the notes daw note on PROJECT TRACK PITCH [--velocity V] and daw note off PROJECT TRACK PITCH played through it meanwhile, the app's typing keyboard, each at the beat being heard, from the start position and whole bars long, a note still held ending where the recording ends. Recording and the arm are host state, not saved. daw record capture --input NAME --seconds N FILE records an input to a file with no song, for a quick capture; through a running host, the commands capture.start {file, input, channels} and capture.stop {discard} record one until told to stop, status reporting capture with its seconds and level, and the stop's captured giving the file and at_beat, the beat its first frame was heard against while the song played, which is how the app's agent panel records a sound into the conversation."),
    ("limits", "No input monitoring through the track's chain while recording, no punch in and out, no take lanes."),
];

const SYNTH: &[(&str, &str)] = &[
    ("device", "The Synth is a MIDI track's instrument, {synth: {...}}: a polyphonic synthesizer whose whole sound is the mapping, so a project is self-contained. It plays the track's note clips as a sampler does. daw synth add SONG TRACK attaches the plain saw, {synth: {oscillators: {a: {}}}}, to a MIDI track, or makes a new MIDI track with it; daw synth add SONG TRACK --patch NAME attaches a patch instead, and daw instrument set SONG TRACK JSON attaches a whole mapping. Every field has a label, unit, range and default, listed under fields, and the panel in the app draws the same fields."),
    ("patches", "A patch is the synth mapping as a YAML file, with name, description, tags, saved_by and saved_at around it, so a sound designed in one song is loaded into another and is the same sound at the same tempo. daw patch list [WORDS] lists them, the factory patches built into daw (Init, Sub Bass, Reese, Supersaw, Pluck, Soft Pad, Bright Lead, Organ, Bell, Kick, Hat, Riser) and the saved ones in the workspace library, ~/Music/AAW/library/patches/ or under AAW_WORKSPACE, each a file named by the slug of its name (soft-pad.yaml); WORDS keep those with every word in the name or a tag. daw patch show NAME prints one. daw patch save SONG TRACK NAME [--description TEXT] [--tags a,b] [--replace] writes a track's synth there, making the folder when it is the first, and names the song's patch after it; a name already saved is written over only with --replace, and a saved patch of a factory name shadows the factory one. daw patch load SONG TRACK NAME puts the patch's mapping in place of the track's whole synth, in one undo step, and the notes stay; NAME is a patch's name or a .yaml file. The patch field in the song is where the sound came from, set by load and save, and nothing reads it."),
    ("oscillators", "oscillators is a mapping of one to four, keyed by an ID the patch chooses (a, b, sub and noise are conventions), summed in the order written. wave is sine, triangle, saw, square, pulse (with pulse_width, the percent of the cycle that is high), noise or wavetable. level_db, pan, octave, semitones and detune_cents tune and place it. phase is the percent of its cycle a note starts at; left out, each note starts at a random place from seed, which thickens stacked notes. filter: false keeps it out of the filter, as a sub often is. Saw, square and pulse are bandlimited (PolyBLEP); the triangle is plain."),
    ("unison", "unison (1 to 16) plays that many copies of the oscillator at once, spread evenly from -unison_detune_cents to +unison_detune_cents around the pitch and from left to right across unison_width_percent of the stereo field either side of pan, each copy starting at its own random phase (or all at phase when given), and the sum held at the level of one: a supersaw is one saw with unison 7 and unison_detune_cents 18. unison_detune_cents is a matrix target in cents and a lane target; unison itself is structural, so a change of it swaps through the dip."),
    ("width", "width_percent places each voice across the stereo field, either side of where its oscillators' pan and unison put it: 0 (the default) leaves every note where its oscillators are, 100 reaches the edges. width_mode says where a note lands within the width: alternate (the default) puts each note of the track on the other side from the one before it, so a line swings between the sides and a chord's notes fall on both; pitch places a note by its pitch, two octaves either side of middle C reaching the edges, as a piano's keys lie; random draws a place for each note from seed. A note keeps its place for its whole length, under the oscillators' own pan and unison width. width_percent is a lane target and a matrix target in points, so a macro or an LFO can open the field; width_mode is read when a note starts."),
    ("wavetables", "wave: wavetable reads one cycle from table: organ (drawbars), bright (every harmonic to the 64th), hollow (odd harmonics, between a triangle and a square), vowel (an ah: formants at the fifth, ninth and twentieth harmonics), fold (a sine through a wavefolder) and steps (a sine in eight steps), or the ID of a sample in the project whose file is one cycle: a WAV of up to 65536 frames, summed to mono, its DC removed and its level normalized, so a cycle drawn or cut from any sound becomes a wave. Every table is read bandlimited: harmonics above half the sample rate are left out at each pitch, so a table does not alias. A patch naming a sample loads into a song that has the sample. Multi-frame tables with a sweepable position are a Later line."),
    ("effects", "effects inside the patch is a chain of the song's effect kinds (daw describe effects) run on the sum of the voices before the track's inserts, so a patch carries its chorus, saturation or reverb and sounds finished on any track; daw synth audition hears it without --track-chain. A compressor here has no sidechain. daw effect add SONG tracks.T.instrument.synth KIND [FIELDS], daw effect remove, move and bypass work on the chain as on a track's, and daw set reaches a field as tracks.T.instrument.synth.effects.REF.FIELD. Lanes reach them as instrument.effects.REF.FIELD, REF an id or index."),
    ("filter", "One filter a voice, after the oscillators routed through it: mode lowpass, highpass, bandpass or notch, slope_db_per_octave 12 or 24, cutoff_hz, resonance_percent (0 is a Q of a half; 100 rings just short of self-oscillation), drive_db into a soft clip before the filter, and keytrack_percent, 100 moving the cutoff an octave an octave from middle C. enabled: false passes the oscillators through. The default is a lowpass open at 20 kHz, which changes nothing."),
    ("envelopes", "envelopes is a mapping; amp is always there and shapes each voice's level, and others (env2, env3) do nothing until the matrix uses them. attack_ms rises linearly to full; decay_ms falls exponentially to sustain_percent, reaching it at decay_ms; release_ms falls exponentially to silence after the note-off, reaching it at release_ms. A voice ends when its amp release does."),
    ("lfos", "lfos is a mapping of up to four, bipolar, -1 to 1. shape is sine, triangle, saw (falling), square or sample_hold (a new random value a cycle). rate_hz is cycles a second; rate_beats, when given, replaces it with one cycle in so many beats at the song's tempo, so 1/2 is an eighth note and 4 a bar. retrigger: true starts the cycle at each note from phase_percent; otherwise the LFO runs from the start of the song and every voice shares its phase, so a synced LFO lands on the bar."),
    ("modulation", "modulation lists {source, target, amount}. source is an envelope or LFO by its ID, velocity, note, random or macros.NAME; target is listed under targets with the unit of amount, which is how far the target moves at full modulation: semitones for a pitch, octaves for cutoff_hz and envelope times (1 doubles, -1 halves), dB for a level, points for a percentage, and the pan's own units. Envelopes, velocity, random and macros are unipolar, 0 to 1; note and LFOs are bipolar. An entry on an envelope's field is taken when the note starts and holds for the note. Automation and the matrix add: a lane moves the field's value and the matrix moves it from there. An entry naming a source or target the patch lacks is refused."),
    ("macros", "macros is a mapping of up to eight named knobs, 0 to 100, that do nothing but through the matrix: {source: macros.tone, target: filter.cutoff_hz, amount: 3} opens the filter three octaves as tone goes from 0 to 100. They are the knobs to automate (instrument.macros.tone) and to reach for first; daw check names a macro no entry uses."),
    ("voices", "voices is 1 to 16; 1 is monophonic. Past it the oldest releasing voice is stolen, else the oldest sounding, over a 5 ms fade. glide_ms slides each new note's pitch from the pitch of the last note started: portamento with one voice. velocity_percent is how much velocity moves the level: 100 is linear, as a sampler's, 0 none. A voice is a function of the patch, the note and the frames since it started, with its random phases and random value from seed, the track and the note's place in the track, so a render is the same bytes twice and playback from the start equals it. Playback from a locate chases the notes sounding there: each starts with its envelopes and free LFOs where time would have brought them and its filter empty."),
    ("automation", "Lanes on a MIDI track reach the synth as instrument.FIELD: instrument.filter.cutoff_hz, instrument.oscillators.a.level_db, instrument.oscillators.a.unison_detune_cents, instrument.width_percent, instrument.macros.tone, instrument.envelopes.amp.release_ms, instrument.lfos.lfo1.rate_hz, and the patch's effects as instrument.effects.REF.FIELD. automatable lists every field a lane can move; frequencies and LFO rates interpolate in the log domain. A field the panel or the agent sets glides over 5 ms while the song plays; a change of wave, table, unison, filter mode, slope or routing, or of the patch's effects, swaps through a 10 ms dip."),
    ("commands", "daw synth add SONG TRACK; daw synth show SONG TRACK prints the patch as the song holds it, fields at their defaults left out; daw synth set SONG TRACK PATH VALUE [PATH VALUE ...] sets fields by their path in the patch as one undo step, a value being a number, a word or a JSON object, so oscillators.sub '{\"wave\": \"sine\", \"octave\": -1, \"filter\": false}' adds an oscillator and a null removes one; daw synth mod SONG TRACK SOURCE TARGET AMOUNT adds an entry or changes its amount, and --remove takes it out; daw synth audition SONG TRACK [--notes C2,C3] [--velocity 100] [--length-beats 2] [--track-chain] renders the notes one after another through the patch, and with --track-chain the track's effects, to a WAV under renders/auditions and replies with its path, peak, loudness and spectral centroid, so there is something to hear and daw listen can measure it. daw set SONG tracks.T.instrument.synth.PATH VALUE reaches any field too, and a labeled daw batch makes a designed sound one step."),
    ("recipes", "Each is a factory patch too, loaded with daw synth add SONG TRACK --patch NAME and read with daw patch show NAME. Sub bass: a sine, and a saw an octave up at -12 dB under a lowpass at 200 Hz; velocity to filter.cutoff_hz by 1. Pluck: a saw with unison 2, amp attack 1 decay 300 sustain 0 release 200, env2 attack 0 decay 250 sustain 0 on filter.cutoff_hz by 4 over a cutoff of 300 Hz with resonance 20, and a dotted-eighth delay mixed in low. Pad: a saw with unison 3 at 8 cents over a sub, amp attack 400 release 900, cutoff 900 opened by env2, lfo1 at 0.3 Hz on pitch by 0.08, a chorus and a reverb in the patch. Supersaw: one saw with unison 7 at 18 cents and full width, a chorus behind it. Lead: a square and a saw a fifth up at -9 dB, glide_ms 60 with one voice, lfo1 sine 5 Hz retriggered on pitch by 0.3 for vibrato, tube saturation. Organ: the organ wavetable with a sub and a slow chorus. Kick: a sine with env2 attack 0 decay 40 sustain 0 on pitch by 36, so the pitch falls three octaves onto the note, and the amp decay 300 sustain 0, plus a short noise burst with its own envelope, into soft saturation. Hat: noise with a highpass at 6 kHz, amp decay 60 sustain 0. Riser: noise and a saw through a lowpass whose cutoff an envelope opens over 4 beats, with resonance 40, into a long reverb. Every amount is in the target's unit; start from these and listen with daw synth audition."),
    ("limits", "LFO fields are not matrix targets; the triangle is not bandlimited; a wavetable is one cycle, not a sweep of frames; a sample's cycle is read at most 65536 frames long."),
];

const SAMPLER: &[(&str, &str)] = &[
    ("project", "Samples and pads are parts of the song, and daw describe project says what they mean: project.samples a sample's file, project.pitch its root note, project.gate and project.choke how a pad's voice ends, project.stretch a pad's tempo and project.mix its level and pan."),
    ("device", "The app's Sampler, dragged from the browser's Instruments onto a MIDI track, is the track's sampler instrument. Empty it is {sampler: {pads: {}, map: []}}, which plays nothing. A sample dropped on it loads one pad on every note at its pitch, as it is at middle C: {sampler: {pads: {NAME: {sample: S}}, map: [{notes: [0, 127], pad: NAME, pitched: true}]}}, the same as a sample dropped on the track's header or under the tracks makes; a sample the browser measured a pitch of starts with mode gate. Its panel shows the file's waveform and sets the pad's mode, gain_db, pan, transpose, start_seconds, end_seconds, attack_ms, release_ms and reverse, which daw pad set SONG TRACK NAME sets too, and the sample's root_note, which daw set SONG samples.S.root_note NOTE sets; Measure in the panel sets it to the pitch daw samples analyze finds. A sampler of several pads is a Drum Rack (drum_rack, below) and not drawn as the Sampler."),
    ("drum_rack", "A drum kit is a Drum Rack: a MIDI track's sampler with drum_rack: true, a pad a key, each key's map entry one note and not pitched, {sampler: {drum_rack: true, pads: {kick: {sample: kick}}, map: [{notes: 36, pad: kick}]}}. The flag changes nothing that plays; it makes the app draw the sampler as Ableton's Drum Rack: a grid of 4 x 4 pads, one a key, the lowest at the bottom left, opening on C2-D#3 (36-51, kick at the bottom left, daw describe midi.drums), with an overview of the 128 keys that moves it; a list of the pads with each one's volume (gain_db), pan, mute and solo; and the selected pad's sample with every field a pad has. The piano roll of its clips shows only the keys with pads, named for them. daw pad add SONG TRACK NAME --sample S on a MIDI track with no instrument makes a Drum Rack, and daw instrument map SONG TRACK NOTE NAME gives the pad its key; daw instrument set SONG TRACK '{\"sampler\": {\"drum_rack\": true}}' makes an empty one, as the browser's Drum Rack does. A sampler of several pads without the flag is drawn as a Drum Rack too. Pads sharing a choke_group cut each other off: a closed and an open hat in one group. A pad's mute silences its notes; when any pad is soloed only soloed pads play; daw pad set SONG TRACK NAME --mute true or --solo true sets them. Drums are always a Drum Rack playing note clips, never patterns."),
];

const MIDI: &[(&str, &str)] = &[
    ("tracks", "A track with type: midi has an instrument and note clips under clips, and no audio clips; a track without type is an audio track, of audio clips and an input. Their gain, pan, effects, sends and automation are alike. daw track add SONG ID makes a MIDI track with no instrument, and --type audio an audio track."),
    ("clips", "A note clip {id, at, length_beats, loop_beats, loop_offset_beats, notes, active} owns its notes: at is the song beat it starts on, and each note's at is beats from the clip's start. A copy (daw clip duplicate) owns copies of the notes, so changing one clip changes nothing in another."),
    ("loops", "With loop_beats, the clip's first loop_beats play again and again until length_beats, as an Ableton clip with Loop on: daw clip loop SONG CLIP 8 loops the first 8 beats, daw clip resize SONG CLIP 64 plays them eight times, and daw clip loop SONG CLIP off plays it once. A note held across the loop's end is cut there; one at or after it does not play, as daw check and daw note list say. loop_offset_beats is how far into its loop a clip starts, set by a split inside a repetition or a trimmed start. Audio clips loop by the same fields (daw describe edit); the map shows a looped clip as one letter."),
    ("notes", "A note is {id, pitch, at, duration, velocity}. pitch is a MIDI number, 0 to 127. A command or the document also takes a name, which is stored as its number: C4 is 60, middle C, so C3 is 48 and C2 36. velocity is 1 to 127, 100 unless given, and scales the level linearly. duration is more than 0. Chords are notes at the same at."),
    ("timing", "Positions are exact and nothing snaps as it is written: write 1/3, 2/3 for triplets, and a decimal such as 1.975 for a note a little ahead of beat 2 (12.5 ms at 120 BPM) or 2.025 behind it. daw note quantize SONG NOTE|CLIP... [--grid 1/4] [--strength 100] moves notes onto the nearest line of a grid in beats from the clip's start (1/4 a sixteenth note), or a percentage of the way; halfway goes later, lengths stay, and the reply counts the notes moved."),
    ("text", "Note text writes pitched music a token a cell, as the drum rows do: daw note write SONG CLIP TEXT [--at 0] [--grid 1/4] [--replace], daw clip add SONG TRACK --text TEXT [--grid 1/4] for a new clip as long as the text in whole bars, with the clip's other fields (--loop-beats 3 --length-beats 32 is a three-beat figure against the bar), and note.write in a batch. Tokens are separated by spaces, each a cell of --grid beats, from --at beats after the clip's start. A pitch is a name with its octave, c2, bb1, f#3, C4 (middle C), or a MIDI number, 36; the octave is always written. . is a rest. - holds the previous cell's note or chord one cell longer, across a bar line too. c2:8 is a note 8 cells long whatever the cells after it hold, so a sustain under a melody needs no dashes. c2,eb3,g3 is a chord, one token, one cell; a length on the last pitch is the chord's, c2,g2:32, on an earlier pitch its own, c2:32,e4. [c2 d2] splits one cell evenly among its tokens, [c3 d3 e3] on a grid of 1 a beat of triplets; splits do not nest. @70 after a pitch or a chord is its velocity, 1 to 127, 100 unless written. | is a bar line, optional and checked where written: the cells since the last must be a bar of the time signature at this grid, so a miscount is refused where it is, `bar 2 has 15 cells; a bar of 4 beats on a 1/4 grid has 16`, instead of moving every bar after it; with bar lines --at is whole bars from the clip's start. A row is a voice: the lines of the text play together from --at, a held bass on one and a melody on the next; a row may stop short, and what it does not write is rest. # where a token starts begins a comment; the # of a#4 is a sharp. Am7, a capital with no octave, is refused and kept for chord symbols. Every refusal names its row, bar and cell. Positions are exact and nothing is rounded on the way in; swing and off-grid timing are note move, quantize --strength and the fields. daw note list SONG CLIP|TRACK --as text [--grid 1/4] prints each clip's notes back, a row a voice from the highest down, holds as - within a bar and :N across a bar line, trailing rests left off, with off_grid, the refs of the notes the grid could not hold, each written at its nearest cell: choose a grid that holds them. --replace first removes the clip's notes that start within the text's span, so one bar is rewritten; a text past the clip's end makes the clip long enough, and the reply says resized."),
    ("ids", "A clip written without an id is given the next free clipN, unique in the song; a note, the next free nN, unique in its clip. IDs stay through edits, saving and reopening. A note is addressed as its clip's path with notes.ID, e.g. tracks.keys.clips.clip1.notes.n3, or by @N while a host runs. A command that makes clips or notes replies with their paths."),
    ("edges", "A note sounds from its start to the end of its duration or of its clip, whichever is first. A note that starts at or after its clip's end, or its loop's, is kept and does not play, and lengthening the clip or the loop brings it back. A note may start before its clip, at a negative at, as a clip trimmed from its left (daw clip trim --start) leaves the notes it passed: kept and silent, even where it would last into the clip, until the start moves back. daw check and daw note list name notes outside their clip."),
    ("instrument", "instrument is null, and the notes play nothing and are kept, or {sampler: {pads, map}}, or {synth: {...}}, the Synth of daw describe synth, or {device: {...}} (device, below). pads are the pads of daw describe sampler, by name. map lists {notes, pad, pitched}: notes is one note or [LOW, HIGH], inclusive, and no note may be in two entries. A pitched entry plays its pad repitched from its sample's root_note to the note, or from middle C (C4, 60) when the sample has none, as Ableton's Simpler does; an entry that is not pitched plays its pad as it is, whatever the note, as a drum rack does. A note no entry maps is silent, and daw check names it. Replacing or removing the instrument leaves the notes as they are."),
    ("device", "A device of the person's own (daw describe plugins) is an instrument or a MIDI effect too. kind: instrument is {device: {name: SLUG, version, fields}} as the instrument, given the notes after the MIDI effects, by daw instrument set SONG TRACK SLUG; its fields and lanes are tracks.T.instrument.device.fields.F and instrument.fields.F; offline it sounds from the timeline only, in real time for the previews too. kind: midi is {type: device, name, version, fields} in midi_effects, by daw effect add SONG tracks.T --type SLUG: its code is given the notes in beats and returns those to play, run when they or its fields change; until then, or on failure, the notes pass through, as daw check and daw listen read them. daw plugin new NAME --instrument [--realtime] or --midi scaffolds one."),
    ("drums", "General MIDI drum notes are the usual map: 36 (C2) kick, 38 (D2) snare, 42 (F#2) closed hat, 46 (A#2) open hat, 49 (C#3) crash."),
    ("midi_effects", "tracks[].midi_effects lists devices before the instrument that change the notes as they play, in order, each {type, id, bypass, ...}: arpeggiator (rate 1/16 unless given, a note value on the song's grid from beat 0, T triplet, D dotted; order up|down|up_down|down_up|converge|diverge|played|random; octaves 1-4; gate_percent of a step; seed for random), chord (shift_1..shift_6 semitones, 0 off), scale (root, scale, transpose: the nearest note of the scale, halfway going down) and velocity (scale_percent, offset, random by seed, min, max). The schedule applies them, so playback, a render, a freeze, sounded in daw listen and daw check play what they make; the clips keep the notes as written, and the piano roll's previews, daw synth audition and daw midi export are the notes as written. An arpeggiator plays the notes held at each step one at a time, starts its pattern over when a note begins, cuts a note where the held note it came from ends, and does not hear a note shorter than a step that no step falls on: hold a chord a step or longer. daw effect add SONG tracks.T --type arpeggiator --rate 1/8 --order up_down puts one on; daw effect remove|move|bypass SONG tracks.T.midi_effects.REF and daw set SONG tracks.T.midi_effects.REF.FIELD edit it; no lane moves a MIDI effect's field. A device of the person's own is one too (device, above)."),
    ("voices", "Each note plays its own voice, overlapping notes of the same pitch included. A gate pad releases at the note-off over its release_ms; a one_shot pad plays its sample through. A voice never outlasts its sample: there is no sustain loop. Choke groups release a pad's voice on the next hit of its group."),
    ("commands", "daw clip add SONG TRACK --length-beats 4 [--at 16]; daw note add SONG CLIP --pitch C4 --duration 1 [--at 0 --velocity 96], or --notes '[{...}, ...]' for many; daw note write SONG CLIP TEXT [--at 0 --grid 1/4 --replace] writes a phrase as note text (text, above), and daw clip add SONG TRACK --text TEXT a new clip of it; daw note set SONG NOTE --velocity 80; daw note move SONG NOTE... --by -1/48; daw note transpose SONG NOTE... --by 12; daw note quantize SONG NOTE... --grid 1/4 --strength 100; daw note remove SONG NOTE...; a clip given to move, transpose, quantize or remove stands for all its notes. daw clip duplicate, move, resize, trim, loop, split, join and remove place clips; daw clip split SONG CLIP --at BEAT cuts a clip in two as a range's edge does; daw clip trim SONG CLIP --start BEAT --end BEAT moves either edge to a song beat and leaves the notes where they are in the song; daw clip loop SONG CLIP BEATS|off sets how many of its first beats repeat. daw note list SONG CLIP|TRACK [--from BEAT --to BEAT] reads notes with their names and song beats, and with --as text [--grid 1/4] as note text too. daw instrument set SONG TRACK JSON attaches or replaces the instrument, or SLUG a plugin, daw instrument remove takes it off, daw instrument map SONG TRACK NOTES PAD [--pitched] adds a map entry, and daw pad add/set/remove edit the sampler's pads. A labeled daw batch makes a phrase and its variations one undo step."),
    ("version", "schema_version is 3 with a tempo lane, else 2 with a MIDI track, else 1; an older engine refuses a newer version."),
    ("files", "daw midi import SONG FILE [--track TRACK] [--at BEAT] makes a note clip of a Standard MIDI file of one part, type 0 or 1: one file track, one channel; a file of more parts is refused, naming them. The clip goes on --track, or a new MIDI track named after the file, at --at (default 0). It starts at the file's beat 0 and lasts to its last note's end in whole bars, and the song grows to hold it. The file's tempo is not taken; the notes keep their beats and the reply gives it as file_tempo. The reply's left_out counts what the song does not hold, by kind (pedal, bends, controllers and more), and adjusted counts notes with no note-off or no length. daw midi export SONG CLIP FILE writes the clip's notes that play as a type 0 file at 960 ticks a beat with the song's tempo, on channel 1; its reply counts notes outside the clip, notes shortened to its end, notes rounded to a tick, and a note inside a longer one of its pitch, whose lengths a MIDI file cannot keep apart."),
    ("limits", "No controllers, pitch bend or pedal; recording takes the notes played now through the instrument (daw note on|off, the app's typing keyboard) and no MIDI hardware. A MIDI file is one part; a file of several parts and its tempo are not read. A MIDI effect's fields take no lane, a MIDI effect runs on the clips' notes only and not on a note played now, and there is no note-length, delay or randomizing MIDI device yet."),
];

const EFFECT: &[(&str, &str)] = &[
    ("order", "Effects run top to bottom. Track inserts come before track gain and pan. Return effects process the sum of its sends, before the return's gain and pan. master.effects follow master_gain_db and precede the end fade."),
    ("filter", "Butterworth highpass or lowpass. slope_db_per_octave 12/24/36/48 is the order times 6 dB. No resonance control."),
    ("eq", "A parametric equalizer: up to 16 RBJ biquad bands in series. bell raises or lowers gain_db at freq_hz with q as its width; low_shelf and high_shelf use q as the shelf's slope (0.71 is maximally flat); highpass and lowpass cut past freq_hz at slope_db_per_octave (12, 24, 36 or 48, Butterworth), with q the resonance at the corner (0.71 is flat, higher lifts it) and gain_db ignored. gain_db is 0 unless given; slope_db_per_octave counts only on a pass. output_db (-24 to 24, 0 unless given) is a gain after the bands, so a boost is evened out in the same device; a lane moves it as effects.REF.output_db. The app draws the bands as one curve over the playing spectrum, with the output gain in it."),
    ("compressor", "Stereo-linked sample-peak detector, soft knee of knee_db centered on threshold_db. attack_ms smooths onset; release_ms is the time for reduction to fall by a factor of e. makeup_db is gain added after reduction. detector_highpass_hz, when given, is a 12 dB per octave highpass on what the detector hears, the key or the input, so the low end drives the reduction less, on the master too; the audio itself is not filtered. mix_percent blends the compressed signal, makeup included, with the input: under 100 is parallel compression in one device. threshold_db, makeup_db and mix_percent can be automated."),
    ("sidechain", "compressor.sidechain names another track. Its key is that track after its own inserts, before its gain, pan, mute and solo, so a muted kick still ducks the bass. Cycles and self-sidechains are rejected. A group's or a return's compressor may be keyed by a track; a sidechain cannot name a group or a return. Master compressors cannot use a sidechain."),
    ("limiter", "Look-ahead brickwall: no output sample exceeds ceiling_db. lookahead_ms is compensated latency. Without true_peak it holds the samples alone, and the level between them, which a converter or a lossy encoder makes of them, passes the ceiling: a render's estimated_true_peak_dbtp reads over ceiling_db, by a few tenths of a dB on most mixes and by up to 3 dB where the top is loud. true_peak: true holds that estimate too: the limiter reads the level between the samples as the render's report, daw listen and daw export measure it, four times oversampled, and turns down for it, so estimated_true_peak_dbtp comes out at or under ceiling_db and ceiling_db: -1 is -1 dBTP, with no margin left by guess. It aims 0.01 dB under the ceiling, since a gain that moves across the samples a point is read from leaves the point a little off: on noise far over the ceiling by up to 0.001 dB with the look-ahead of 3 ms and 0.004 with 1 ms, which the 0.01 covers, and by up to 0.03 with the shortest, 0.5 ms, which it does not. It takes off a little more than without, what was over between the samples, and is 19 frames later, compensated as the look-ahead is; a signal under the ceiling still passes bit-identical. Set it on the master's last limiter, with ceiling_db the true peak wanted: -1 for a file that is to be encoded or streamed. The end fade follows the master's effects and only lowers. A section preview is cut out of the song, and a cut in the middle of a sound is a peak of its own between the samples that no limiter before it holds; so is the end of a song with end_fade_ms 0 that stops while it sounds. The estimate is not a certified meter."),
    ("clipper", "The signal driven by drive_db into a ceiling: no output sample exceeds ceiling_db, which goes from -60 to 24, since inside a chain a signal passes full scale freely and a clipper is set against the level that reaches it, not against 0 dBFS. Each channel and each sample is cut by its own level, with no look-ahead and no release, so nothing pumps: what is over the ceiling is cut off and comes back as harmonics, where a limiter turns the level down around the peak. A drum's first milliseconds lose a few dB with little sound of it; a held tone or a bass distorts. knee_db is how far under the ceiling the curve starts to bend: 0 is a hard clip, and with a knee the signal is as it came up to ceiling_db - knee_db and nears the ceiling from there (tanh), softer, and under the ceiling where a hard clip would reach it. oversample (4 unless given; 1, 2 or 4) runs the curve at that many times the song's rate, so that less of the harmonics over half the rate folds back under it: a 1 kHz tone 6 dB over the ceiling folds back 47 dB under the signal at 1 and 59 at 4, a 6 kHz tone 3 dB over it 29 dB under at 1, 43 at 2 and 50 at 4. Oversampled, it also cuts crests that pass the ceiling between the samples, and is 16 frames late, compensated as the limiter's look-ahead is; at 1 it adds no latency. Under the knee the signal passes bit-identical. ceiling_db, drive_db and knee_db can be automated. The render's report and daw listen say what it took off as they do for a limiter: max_gain_reduction_db is the most it cut off one sample, and fraction_over_1db_reduction the share of samples it cut by more than 1 dB. Put one on a drum group, with the ceiling a few dB under the peak_dbfs daw listen gives that stem, or on the master before the limiter, with the ceiling a few dB under what reaches it, which is the limiter's ceiling_db plus its max_gain_reduction_db, so the limiter after it has less to turn down. As the last device of the master its ceiling must be under 0, since a render refuses a sample at full scale. Estimated true peak can still exceed the ceiling; a limiter with true_peak after it holds that."),
    ("rack", "A rack is a device that holds a chain: {type: rack, name: Drum Glue, effects: [...]} in a track's, a group's, a return's or the master's chain, with one id and one bypass over the effects inside it, which run where the rack is as if they were laid in the chain, so its sound is theirs and its latency their sum; bypass on the rack bypasses them all. An effect inside is addressed as effects.RACK.effects.REF.FIELD, for daw set, a lane and daw effect remove|move|bypass alike, REF being its id or index within the rack, and the rack is a chain owner for daw effect add and daw rack load|save: tracks.T.effects.RACK. A rack holds no rack, and a Synth patch's chain holds none. daw rack load makes one of a saved rack, named for it, unless --flat lays the effects in; daw rack wrap EFFECT... puts effects of one chain into a new rack where the first was, and daw rack unwrap RACK lays a rack's effects out where it was, each with the rack's bypass if it was bypassed; lanes on them follow. The render's report lists a rack with its effects under it. In the app a rack is a frame around its effects' panels, each folded to a strip or opened out."),
    ("bypass", "bypass: true keeps an effect in the document without processing, for A/B renders with daw compare; on a rack it bypasses every effect inside."),
    ("stems", "Stems are post-insert, post-track and post-master gain and fade, before master effects. Track stems are dry; each group and each return has its own stem. A grouped track's stem is its sound before its group, and a grouped group's before its own group, so the stems of the ungrouped tracks, the outermost groups and the returns sum to the mix. Without master effects or groups every stem sums to the mix; report.stems_sum_to_mix says which."),
    ("previews", "render --track TRACK renders that track plus its sidechain sources and omits returns and master effects, matching its stem. render --track GROUP renders the group with everything under it, the group's stem. render --track RETURN renders the return with its senders, output wet only. Section previews include groups, returns and the master chain."),
    ("delay", "Tempo-synced feedback delay. time_beats (fractions allowed, 1 ms to 10 s at the session tempo) is the echo spacing; feedback_percent is each repeat's level relative to the previous one. Optional lowcut_hz/highcut_hz are 12 dB/octave filters inside the feedback loop, so every repeat darkens further. ping_pong sums the input to mono, starts on the left and alternates channels."),
    ("reverb", "Convolution with a seeded synthetic impulse response: same parameters and seed, same tail. decay_seconds is the RT60 up to damping_hz; above it RT60 falls in proportion to 1/f. predelay_ms delays the tail; lowcut_hz is a 12 dB/octave highpass on the tail; width_percent 0 is mono, 100 fully decorrelated. Input is summed to mono. Energy-normalized: white noise in gives wet RMS equal to the input RMS. Adds no latency. Tails past the session end are cut by the end fade."),
    ("chorus", "A stereo chorus: each channel through a delay of delay_ms moved depth_ms either side by a sine at rate_hz, the right channel a quarter cycle behind the left, so the two sides drift apart. mix_percent (50 unless given) blends it under the dry signal; 100 is the wet signal alone, a vibrato. rate_hz, depth_ms, delay_ms and mix_percent can be automated. Adds no latency; the sweep is a function of the frames processed, so a render is the same bytes twice."),
    ("device", "A device of the person's own, written to the device spec (daw describe plugins): a folder named by its slug with its manifest and its code, offline in Python or in real time as WebAssembly. In a chain it is {type: device, name: SLUG, version: V, fields: {F: value, ...}}, in a track's, a group's, a return's or the master's effects and not in a rack or a patch: daw effect add OWNER --type SLUG [--F VALUE] adds one from its manifest's defaults, daw set OWNER.effects.REF.fields.F sets a field within what the manifest allows, and a lane on effects.REF.fields.F moves a field the manifest gives a lane. An offline one plays from what its code made when what feeds it last changed, its input passing through until then; a real-time one runs on the audio thread. daw plugin new NAME [--realtime] scaffolds one to edit, daw plugin check SLUG runs it once, daw plugin status PROJECT says what each in a song is doing, and daw plugin pack and install share one. daw check warns of a device the song names that is not installed (device-missing) or installed at another version (device-version)."),
    ("saturation", "The signal driven by drive_db into a curve: soft is tanh, odd harmonics that thicken as the drive rises; hard clips at full scale; tube is asymmetric, even harmonics too, with its DC removed. output_db trims the result and mix_percent (100 unless given) blends it under the dry signal, so a little tube at 30 percent is a warmth and a hard clip at 100 is a distortion. drive_db, output_db and mix_percent can be automated. No oversampling: a hard clip high up aliases a little. For a ceiling in dB that is held, a knee and oversampling, use a clipper. For a distortion with a tone, use an overdrive."),
    ("overdrive", "A distortion: the signal driven by drive_db (24 unless given, up to 60) into a curve harder than the saturation's soft one, the cubic soft clip 1.5x - 0.5x^3 that reaches full scale where tanh is three quarters of the way and is flat from there, so a driven signal nears a square with its top rounded; odd harmonics only, no offset. tone_hz (6000 unless given, 200 to 20000) is a lowpass of 12 dB per octave after the curve, which takes the fizz the curve makes off the top: lower for a warm break-up, 20000 for all of it. The curve's top is full scale, so a driven signal comes out near output_db (-24 to 24): at it with the tone open, and up to 2 dB over it with the tone low, which leaves a square's fundamental, louder than the square; the drive is about how much is bent, not how loud it gets; mix_percent (100 unless given) blends the result under the dry signal, so a bass keeps its low end clean at 40 with the grit over it. All four can be automated. No oversampling: driven hard high up it aliases some, and the tone takes most of that off. For a ceiling that is held, use a clipper; for a warmth, the saturation."),
    ("utility", "The channel moves that need no other device, in this order: invert flips the polarity of the left, the right or both channels; mono sums the channels to their average; mono_below_hz, when given, sums only what lies below it, through a Linkwitz-Riley crossover of 24 dB per octave whose two halves meet flat, so a bass stays in the middle while the rest keeps its width; width_percent scales the side signal, 0 mono, 100 as it came, up to 400; gain_db; and pan, a balance as a track's. gain_db, pan and width_percent can be automated, so a utility is also a second fader or a width lane anywhere in a chain. At its defaults it passes the signal through bit-identical."),
    ("analyzer", "An effect that changes nothing: its output is its input, bit for bit, with no latency, so a render with one is the render without it. In the app it shows the sound passing through it, where it sits in the chain: a strip in the device panel with the levels and the spectrum, and a window of its own with each channel's peak, RMS and true peak, the momentary, short-term and integrated loudness and the loudness range (BS.1770-4, as daw listen measures a render) with the short-term loudness over the last minutes, the spectrum with its peaks held, the stereo field as a vectorscope with the correlation and the balance, and the last twenty seconds scrolling as a waveform of each channel and as a spectrogram. Put one on the master after the limiter to watch the mix, or on a drum group to watch the kit. Bypassed, it measures nothing. Not inside a Synth's patch. It has no fields beyond id and bypass, and nothing to automate."),
    ("mix", "delay, reverb, chorus and saturation take mix_percent: output = input * (1 - mix) + wet * mix. The default is 100, fully wet, for delay, reverb and saturation, and 50 for chorus; set a delay's or reverb's lower when used as a track insert."),
    ("returns", "returns[] are buses with id, gain_db, pan, mute and effects. tracks[].sends and groups[].sends list {to: RETURN, gain_db, pre_fader}. Post-fader sends (default) tap after the track's gain and pan; pre-fader after its inserts. Muted or solo-muted tracks send nothing. Returns are never solo-muted. A return compressor may sidechain a track; sidechains cannot name a return. Returns cannot send."),
    ("groups", "groups[] are buses between the tracks and the master, with id, gain_db, pan, mute, solo, group, effects, sends and automation. A track with group: G goes into G instead of the master sum: G's effects run on the sum of its tracks and of the groups in it, then its gain and pan, then to G's own group or the master and to G's sends. A group with group: P is in P, to any depth. A muted group silences everything under it and their sends; a soloed group is heard with everything under it, and a soloed track or group is heard through its groups, alone. A group's latency is waited for by every other track, so the mix stays aligned; a member runs ahead by the sum of the chain latencies down to the master. The tracks under a group are next to each other in tracks[]. daw group add ID --tracks a,b --groups c,d makes one; daw track move SONG T [INDEX] --group G puts a track in G at INDEX among the tracks, or after G's last track, and --no-group takes it to the master after the group it leaves; daw group move SONG G [INDEX] --group P does the same for a group with every track under it; daw group remove P leaves what was in P on P's own group or the master."),
    ("report", "Render reports list each effect with latency_frames; a compressor, a limiter and a clipper add max and mean gain reduction and the fraction of frames reduced over 1 dB, over the song and under sections for each section, and an effect with an id names it. Groups appear under tracks with kind: group, their tracks (every track under them) and their groups (the groups in them), returns with kind: return and their senders; a grouped track or group names its group."),
    ("automation", "Effect parameters can change over time with automation lanes; see daw describe automation. Give an effect an id to address it by name."),
    ("synth", "A Synth patch carries a chain of these kinds of its own, tracks[].instrument.synth.effects, run before the track's inserts; see daw describe synth."),
    ("racks", "A saved rack is a chain of effects as a YAML file, with name, description, tags, saved_by and saved_at around its effects list, so a chain built on one track is added to a track in any song. daw rack save SONG OWNER NAME [--description TEXT] [--tags a,b] [--replace] writes a chain there, OWNER being tracks.T, groups.G, returns.R, master, tracks.T.instrument.synth or a rack of one of them, tracks.T.effects.RACK, as effect add takes it; a rack in the chain is saved as its effects, and the song does not change. Racks live in the workspace library, ~/Music/AAW/library/racks/ or under AAW_WORKSPACE, each a file named by the slug of its name (drum-glue.yaml); there are no factory racks. daw rack list [WORDS] lists them, WORDS keeping those with every word in the name, a tag or an effect's kind, and daw rack show NAME prints one. daw rack load SONG OWNER NAME [--index N] [--flat] adds the rack to the chain at N or its end as one rack device named for it, its id the slug, with the file's effects inside, in one undo step; with --flat, or into a rack or a patch, the effects are laid in the chain, an effect whose id the chain has given a number (glue-2); either way a compressor's sidechain is kept only on a track, group or return when it names another track of the song, and dropped otherwise, said under also. daw rack wrap SONG EFFECT... [--name N] [--id ID] makes a rack of effects of one chain where the first was, and daw rack unwrap SONG RACK lays one out; daw effect move SONG EFFECT INDEX --to OWNER moves an effect into a rack of its row, out of one, or onto another row's chain; the lanes on them follow. In the app a rack is dragged from the browser's Audio Effects onto a header, the device panel or a strip, and Save Rack… in the device panel saves a chain, a rack's own Save… its effects."),
    ("instrument_racks", "An instrument rack is a MIDI track's instrument with its chain of effects as a YAML file in ~/Music/AAW/library/instruments/ (or under AAW_WORKSPACE), named by the slug of its name: instrument as the song holds it, {synth: ...} or {sampler: ...}, under samples the file each of a Sampler's pads plays by where it was with its hash, source and root note, and effects. daw instrument rack save SONG TRACK NAME [--description TEXT] [--tags a,b] [--replace] writes the track's instrument with its whole chain, a rack in it laid out; daw instrument rack load SONG TRACK NAME, in one undo step, brings each sample the pads play into the project where the song does not have the file by its hash, under samples/ and listed as samples.ID, puts the instrument in place of the track's and adds the effects as one rack named for the file first in the track's chain. daw instrument rack list [WORDS] and show NAME read them, WORDS matching the name, a tag, the instrument's kind or an effect's kind. In the app they are listed under the browser's Instruments and dropped on a MIDI track or below the tracks, and Save Instrument… in the device panel saves one."),
    ("limits", "No phaser, return-to-return sends or impulse-response samples yet; a group does not send to a group."),
];

const TEMPO: &[(&str, &str)] = &[
    ("one", "session.tempo is the song's tempo in quarter notes a minute, 20 to 400, counted as a DJ counts it: trap at 140, not 70."),
    ("steps", "A song that changes tempo has a lane on the master, param: tempo, its points steps: {at: BEAT, value: BPM, curve: hold}, each holding from its beat to the next, the first value from beat 0. A ramp (curve: linear) or a shape is refused. session.tempo is then the lane's tempo at beat 0, kept so by every edit, and daw set session.tempo alone is refused. A song with the lane is saved as schema_version: 3."),
    ("follows", "Everything placed in beats stays on its beat: notes, clips' at, sections, markers, lane points and length_beats; a step changes only how long a beat lasts. Fades, lead_ms, source_start_seconds and attack_ms keep their milliseconds. An audio clip without source_bpm plays its file as it is, its length in beats read through the steps; one with source_bpm, and a pad with it, plays tempo / source_bpm as fast where it plays, a clip across a step as a part a step crossing over in 5 ms before it. A delay's time_beats takes each step's time from its frame, crossfaded over 20 ms; a Synth LFO in beats follows each step; the metronome clicks at each step's tempo; a take recorded is placed through the steps; a MIDI file written from a clip carries them as tempo events."),
    ("devices", "An offline device of the person's own is given tempo, the tempo at beat 0, and tempo_map, each step's beat, seconds and bpm, to a function that takes a tempo_map keyword. A real-time WebAssembly device is given the tempo at beat 0 in aaw_init, as before."),
    ("commands", "daw tempo list PROJECT gives each step's at, bar and beat, seconds and bpm, and the song's length in seconds. daw tempo set PROJECT --at PLACE --bpm X sets the tempo from PLACE on, a bar (17) or BAR:BEAT (17:3) from 1, adding or changing a step; --at 1 changes the opening tempo. daw tempo remove PROJECT --at PLACE takes a step out, and daw tempo clear goes back to one tempo. A song left with one tempo has no lane. In a batch: tempo.set {at, bpm} and tempo.remove {at} in beats, and tempo.clear. A frozen track holds the tempo until it is unfrozen."),
    ("follow", "daw tempo follow PROJECT tracks.T.audio.N writes the steps from the beat map of an audio clip's file (daw samples beats, measured on the way), so that each of its downbeats is on a bar line: a song played live plays unstretched and on the click at each of its tempos. --by bar (the default) steps each bar to its own length, --by segment once a segment of the map, --by beat each beat. A step within 0.05 BPM of the tempo playing is left out where its downbeat still lands within 1 ms. The clip moves so its first downbeat is on a bar, the first its lead-in fits before at the first segment's tempo unless --bar N, and that tempo holds before it. The clip must play at its own speed: no source_bpm, no loop. A clip with source_bpm on the same timeline then follows the steps, a steady studio song over a live one with no ratio written by hand. --keep-time is for a song already built around the clip: everything else placed in beats moves to the beat that sounds at its second now, a note clip as a whole with its notes, and the tempo before the first downbeat is fitted so the clip stays where it sounds. The reply gives the steps, bar and at, largest_off_ms, each map segment on the session's bars with its tempo and drift, odd_bars, moved with --keep-time, and stretched: each clip or pad with source_bpm and the tempos it now plays at, since the command cannot tell a clip's own tempo from a ratio written to make it follow another; set those. In a batch: tempo.follow {clip, pins: [{seconds, bar, beat, beats}], bpm, bar, keep_time}, pins from a beat map."),
    ("check", "daw check warns of a step not on a bar line (tempo-step-off-bar), and of a clip or pad with source_bpm stretched more than about 8% at any tempo it plays at (stretch-audible)."),
    ("warp", "The other direction: a song moved onto the grid. An audio clip's warp is a list of markers {beat, seconds}, a second of its file pinned to a beat of the clip counted from its at, beats and seconds both rising, a marker before its start (a negative beat) kept so a trim back brings the audio back. Between two markers the clip plays at the one speed that takes each to its beat, before the first and after the last at the nearest pair's, and follows the steps as a clip with source_bpm does, a part a stretch crossing over in 5 ms before each marker. source_bpm is null with warp, source_start_seconds is the second the markers give beat 0, and a transpose needs stretch preserve_pitch or preserve_formants, which also keep the pitch at each speed; repitch plays each stretch faster or slower with its pitch. Loops repeat the warped content; split, trim, cut, join and the range verbs keep the markers. A warped song is schema_version 3."),
    ("warp_commands", "daw audio warp PROJECT CLIP --to-beats pins each downbeat of the file's beat map (daw samples beats, measured on the way), or each beat with --by beat, to the clip's bars: the file's bar N on beat 0 (the first downbeat the clip plays, or --from-bar N) and bar N+k k bars later, so a live song keeps every bar on the grid; the clip then starts on that downbeat (start_moved says so). --add BEAT [--seconds S] adds a marker, at the second playing there without --seconds; a clip without markers is first given the two its playing implies, at its start and end, its source_bpm in them. --move BEAT --seconds S pins another second to a marker, --remove BEAT takes one out, --clear unwarps the clip, which then plays its file at its own speed. The reply gives markers and stretches: count, and the furthest from the file's speed, each with beat, seconds, speed (file seconds a song second) and percent. In a batch: audio.warp {clip, markers: [{beat, seconds}], add, move, remove, clear}. daw check warns of a stretch past about 8% (warp-audible) and of markers closer than a sixteenth (warp-markers-close). The tempo does not follow a warped clip: clear it first."),
    ("points", "The lane's points are edited as any lane's: lane.set, point.add, point.set and point.remove. A point added holds unless it says otherwise. The first, the opening tempo, stays at beat 0, alone there, and goes only as the lane's last point; a lane of one tempo made so is kept until it goes."),
    ("app", "The app's ruler, playhead and clock follow the steps. Tempo in the master's lane menu shows the lane; a step is dragged up and down for its tempo and along from bar line to bar line (⌘ free), a double-click adds one on the bar line and removes one, and Delete removes the selected ones. The transport's tempo field shows the tempo at the playhead and sets the step it is in. Tempo ▸ Follow This Clip in an audio clip's menu runs daw tempo follow. An audio clip at its own speed is drawn through the steps."),
];

const AUTOMATION: &[(&str, &str)] = &[
    ("lanes", "tracks[].automation, groups[].automation, returns[].automation and master.automation list lanes {param, points}. A lane overrides the static value for the whole song. One lane per parameter."),
    ("params", "Tracks: gain_db, pan, sends.RETURN.gain_db, effects.REF.FIELD, and on a MIDI track with a synth instrument.FIELD, such as instrument.filter.cutoff_hz, instrument.macros.tone or instrument.effects.REF.FIELD for the patch's own effects (daw describe synth), or with an instrument of the person's own instrument.fields.F (daw describe midi, device). Groups: gain_db, pan, sends.RETURN.gain_db, effects.REF.FIELD. Returns: gain_db, pan, effects.REF.FIELD. Master: gain_db (replaces session.master_gain_db), tempo (the song's tempo, steps only: daw describe tempo) and effects.REF.FIELD. REF is an effect id or zero-based index; eq fields are effects.REF.bands.N.FIELD. Automatable effect fields are listed under automatable."),
    ("points", "points are {at, value, curve, shape} in time order; at is in beats like any position; a point past the song's end moves the end to it. Values use the parameter's own units and bounds."),
    ("curves", "curve shapes the segment after its point. linear (default) moves in the parameter's domain: dB, pan and percent linearly, frequencies and q in equal ratios per beat (log). hold keeps the value until the next point. shape bends a linear segment, from -1 to 1: above zero it starts slowly and finishes fast (at 0.5 progress goes as its square, at 1 as its fourth power), below zero it starts fast and finishes slowly, and 0 is straight. A sweep that should hold back and then open needs two points and a shape. Two points at the same at jump there; at most two may share a position."),
    ("outside", "Before the first point the lane holds the first value; after the last it holds the last value. A lane whose points all share one value renders exactly as that static value."),
    ("timing", "Values are evaluated on the timeline at each audio frame and move with latency compensation, so a change at beat 16 lands on beat 16. gain, pan, send, compressor, delay and reverb values change every frame. Filter and eq coefficients update every 64 frames of the song timeline."),
    ("clicks", "Nothing is smoothed. A hold step or jump on gain_db, pan or a send changes level within one frame and can click on sustained material; ramp over a few milliseconds (e.g. 1/64 beat) instead. Filter and eq sections keep their state across a coefficient jump, so a step changes tone without a burst; a highpass dropping far in one step leaves a decaying low thump that a short ramp softens."),
    ("fades", "gain_db moves linearly in dB, so a fade to -96 dB is already at -48 dB halfway and most of it is inaudible; stop at -40 to -60 dB and let the end fade finish."),
    ("sidechain", "Sidechain keys are taken after the source's inserts and before its fader, so gain_db, pan and send automation on a key track never change ducking; its effect automation does."),
    ("stems", "Track and return stems include their gain, pan and effect automation and master gain automation, like the static values."),
    ("report", "Render reports list each channel's lane params under tracks.ID.automation, master lanes under master_automation, and automated effect fields under the effect's automated key."),
    ("check", "daw check warns about lanes on bypassed effects (lane-on-bypassed-effect); see daw describe check."),
];

const CHECK: &[(&str, &str)] = &[
    ("command", "daw check PROJECT prints daw inspect's summary, each sample's root_note against the pitch measured from its audio, and warnings: what a render will play that was probably not meant. It reads the song and is cheap: run it after writing notes or placing clips, before rendering."),
    ("warnings", "warnings is a list of objects: code, listed under codes; level, warning or info for what is often deliberate; message, in words; paths, what it is about as commands name it (tracks.drums.clips.1, tracks.keys.clips.chords, samples.kick); and at, the song beat, when it has a place in time. An empty list is a clean song."),
    ("duplicate", "daw clip duplicate SONG CLIP puts the copy right after the original or, when copies already follow it there, after the last of them, so duplicating again lays the copies in a row; --times N makes N copies in a row as one step, and --at BEAT puts them from that beat."),
    ("limits", "Checks read the song, not the audio: two tracks masking each other is for daw listen. A note is counted at its written pitch; an instrument tuned an octave away, or filtered thin, is not known to register-crowded."),
];

const EDIT: &[(&str, &str)] = &[
    ("clips", "An edit keeps parts of a finished song and joins them. A part is an audio clip on a track: tracks[].audio lists {sample, at, source_start_seconds, source_end_seconds, lead_ms, gain_db, fade_in_ms, fade_out_ms, fade_curve, source_bpm, stretch, transpose, loop_beats, loop_offset_beats, length_beats, active, warp}; warp pins its file to its beats (daw describe tempo). at is the beat that source_start_seconds of the file plays on; without source_end_seconds the clip plays to the end of the file. A clip plays its file at full level, a mono file on both sides."),
    ("loops", "A clip with loop_beats plays its first loop_beats again and again from its start until length_beats, its own length on the timeline: a two-bar drum loop made sixteen bars long is one clip. daw clip loop SONG CLIP 8 loops the first 8 beats and keeps the clip's length; daw clip resize SONG CLIP 64, or daw audio trim --end, sets how long it plays; daw clip loop SONG CLIP off plays the file once again, as before. Each repetition is a copy of the clip, with its lead_ms, fade_in_ms and fade_out_ms, and leaves at the wrap from where the next starts, as two clips that meet do, so the wrap is a crossfade the clip's own fades set; the last repetition is cut off where the clip ends. The loop is loop_beats of song time: with source_bpm it is that many beats of the file at its own tempo and follows session.tempo; without, it is a fixed length in seconds. A loop of a part that is not a whole number of beats of the file drifts a little each wrap: cut loops on the file's beats, which daw samples beats gives, and give the clip source_bpm. A looped clip split by audio split or daw range inside a repetition, or trimmed at its start, keeps its loop where it was: loop_offset_beats is how far into its loop it starts, and that first repetition plays the file from there without a lead."),
    ("session", "Set session.tempo to the song's measured tempo (daw describe beats), so a beat of the song is a beat of the session. Set session.sample_rate to the song's own rate when that is 44100 or 48000, so the song is not resampled, and session.master_gain_db to 0, which is -6 in a new song."),
    ("build", "daw track add SONG TRACK, then daw audio add SONG TRACK SAMPLE --at BEAT --source-start-seconds S: one clip from the song's downbeat at S seconds, the first beat to keep, to the last. Then daw audio cut SONG TRACK --from BEAT --to BEAT for each part to remove: it takes those beats out, moves what follows earlier and crossfades the join. Beats are the session's; daw timeline SONG --seconds TIME converts a time on the edit's timeline, and daw samples beats gives times in the song."),
    ("commands", "daw audio add, move CLIP --at BEAT --track TRACK, split CLIP --at BEAT, trim CLIP --start BEAT --end BEAT, crossfade CLIP and cut TRACK --from BEAT --to BEAT. CLIP is tracks.TRACK.audio.N, or the @N reference daw inspect lists while a host runs. A move takes a clip to another beat, another track or both, with its audio; to remove one, daw remove SONG CLIP. A split, or daw clip split, makes two clips that play exactly as the one did, cut on the beat: the left keeps the clip's lead_ms and the right has none, so it starts on that beat and the left leaves there. A trim moves an edge to a beat and leaves the audio where it is. daw clip join SONG CLIP CLIP... makes one clip of audio clips of one track that meet and are the same file played on from where the one before leaves, as audio split left them, so one clip plays what they played; a join made by audio cut, with a crossfade, and clips of two files are refused with the reason."),
    ("lead", "lead_ms is how long before its beat a clip starts, so a cut sits in the quiet before a hit and the hit is whole; 5 is usual. A clip that ends where another on its track begins leaves from where that one starts, so their join is at one place before the beat whatever each clip's own lead."),
    ("fades", "fade_in_ms is over the clip's start and should be shorter than its lead. fade_out_ms follows where the clip leaves, so the next clip fades in under it: 12 out and 4 in suit a cut before a hit; use longer only under a sustained sound. fade_curve is equal_power, which keeps the level across two different parts of a song, or linear, which keeps it across audio that is the same. daw audio crossfade CLIP [--ms 12] [--in-ms 4] [--lead-ms 5] sets the join between a clip and the one before it."),
    ("counts", "Keep and remove whole bars so the count carries across a join: every part kept and every part removed is a multiple of four beats and starts on a downbeat."),
    ("ends", "Give the first clip a short fade_in_ms and the last a fade_out_ms. The song ends at the next whole bar after the last clip's sound (daw describe project, length); daw timeline SONG says where the sound ends."),
    ("one_shots", "A sound added to the edit is its own sample on its own track, as an audio clip or a pad. To end a pad's sound on a beat, daw timeline SONG --end-at BEAT --pad TRACK.PAD gives the beat it starts on."),
    ("level", "A mastered song is at full scale and a render refuses to clip. With the song's track and the master at 0 dB, put a limiter on master.effects rather than turning the song down, so the song stays as loud as the original and only what is added on top is taken down; see daw describe effects. daw export --match SAMPLE reports how the file's loudness compares with the song's."),
    ("speed", "To make an edit shorter without changing its pitch, give each clip source_bpm, the song's measured tempo, and stretch: preserve_pitch, then raise session.tempo. Everything placed in beats stays where it is, so the joins hold; sounds without source_bpm keep their own length. daw timeline SONG --tempo-for SECONDS gives the tempo that makes the song that long. A few percent is the normal range; ask before going past about 8."),
    ("pitch", "transpose moves an audio clip -48 to 48 semitones, a fraction for less: 0.5 is a quarter tone, 0.1 is 10 cents. With stretch: repitch, the default, it plays faster or slower and its length on the timeline follows, as a record sped up. With preserve_pitch it keeps its length and the stretcher moves its pitch; preserve_formants does the same and keeps a voice's formants, so a voice moved up does not sound small; neither needs source_bpm. daw set SONG tracks.T.audio.N.transpose -2. A move of more than a few semitones at the clip's length can be heard."),
    ("check", "Render, run daw joins on the render (daw describe joins), then daw export (daw describe export)."),
    ("pads", "A part can also be a pad with start_seconds and end_seconds on a MIDI track's Drum Rack, played by a note, as edits built before audio clips are once converted; daw joins checks those too. A note plays its pad at its velocity, 100 of 127 unless given 127, and a mono pad is 3 dB down."),
    ("ranges", "daw range copy SONG START LENGTH --to AT, insert SONG AT LENGTH, delete SONG START LENGTH and clear SONG START LENGTH edit a range of beats across every track at once, with the note clips, audio clips, automation and sections in it: a verse repeated, four bars put in before the drop, a breakdown. START, LENGTH and AT are beats; a bar is four. copy puts the range over what is at AT, and with --insert opens time for it; insert opens empty beats, so the song grows; delete removes the beats and closes the gap, so the song shrinks; clear empties the beats and moves nothing. --track T, repeatable, limits a command to some tracks, whose lanes go with them; T may be a group, which stands for every track under it and its own lanes; the sections and the returns' and master's lanes change only when every track does. The song's length follows its content either way. Each command is one undo step, and its reply lists what it made (paths), split, moved and removed."),
    ("edges", "A clip that crosses a range's edge is cut there, so the range holds exactly what plays in it. A note clip becomes two, a note across the cut held to it on the left and the rest starting the right clip; a copy owns its notes under IDs of its own. An audio clip is split as audio split splits it, unfaded where the halves still meet; a half moved or copied away from the other fades 4 ms in or 12 ms out at the cut, since it joins other audio there. A looped clip's halves keep the loop, the right starting as far into it as the cut is (loop_offset_beats), so they play what the clip played. A lane gains a point at each edge with the value it had there, so the curve outside the range is unchanged; a cleared range runs straight between its edges, inserted beats hold the value. A copy starts clean: tails of what came before the range are not part of it. After delete, the two clips that meet where the gap closed become one again when they are one music, so insert then delete gives the song back."),
    ("sections", "daw section duplicate SONG SECTION [--to AT] [--id ID] puts the section and what is under it again, right after it or at AT, pushing what follows later, under a free name or ID. daw section move SONG SECTION AT --with-content takes its beats with the label, over what is at AT; daw section remove SONG SECTION --with-content deletes its beats as range delete does. Without --with-content, move and remove touch the label alone."),
];

const SAMPLES: &[(&str, &str)] = &[
    ("command", "daw samples search QUERY lists the library's samples whose path has every word of QUERY, by name, 20 unless --limit; --category, --type, --key and --bpm narrow it by what a file's name says, which is a hint. A row's path or id is what daw samples import, analyze, inspect, audition and like take. The library is the folders added with daw samples folders add DIR; the files in them are never changed. These measure; they do not hear, so do not say you listened."),
    ("tree", "daw samples tree DIR lists the folder's subfolders, each with count, how many samples are under it at any depth, and the samples directly in it as search rows, from the index without reading audio; DIR is a registered folder or one inside it, several give one entry each, and none gives the registered folders. It shows how the person sorted a library: look in their folders before searching every sample."),
    ("measured", "A row's measured is what the sample's audio does, or null for a sample not measured yet: pitched, note, cents and confidence, kind (one_shot, loop or uncertain) and bpm, the seven numbers of sound, category, words and words_among, key and key_confidence (null for a sound with no key), and a loop's swing. daw samples analyze SAMPLE measures one sample and prints all of it, the seven under sound; daw samples analyze --all measures every sample of the library not measured yet, several at a time, a few minutes for some thousands of samples, saying how far it is on stderr, and a run that is stopped goes on from there. What is measured is kept until the file or the measuring changes. A search that sorts or filters by a measurement lists measured samples only: it says on stderr how many it left out, and is refused when it would leave out every match; --measure N measures the first N of them first."),
    ("sound", "Seven numbers, each of the sound from its first sample within 50 dB of the peak to its last. centroid_hz is where the middle of its power lies, from 20 Hz to 20 kHz: a kick near 100, a snare near 2500, a hat near 8000. low_fraction is the share of its power under 120 Hz, from 0 to 1. attack_ms is the time the sound takes from first reaching a tenth of its level to first reaching nine tenths: a drum under 3, a pad hundreds. decay_ms is the time from there to the last moment within 20 dB of the level: how long it rings, and its length from there for a sound that is cut before it falls that far. The level is the peak, or for noise, whose highest sample is a chance, 3 dB over the RMS of its loudest 10 ms. noisiness runs from 0 for a tone to near 1 for noise: a stretch of 40 ms is held against the stretch from 2 to 40 ms after it, and what it shares with the one most like it is taken from 1, so an 808 reads near 0.02, a bass under 0.1, a kick 0.4, a snare 0.7 and a clap or a hat 0.8, whatever band they fill. loudness_lufs is its loudest 400 ms as daw listen weighs loudness, a shorter sound ending in silence: the difference between two samples' is the gain that matches them. punch_db is what daw listen gives a hit: the peak of the first 30 ms against the RMS of the 200 ms after them, silence where the sound has ended, never past 60. A loop has many hits, so its attack_ms, decay_ms and punch_db are null."),
    ("words", "words gives centroid_hz, low_fraction, attack_ms, decay_ms and noisiness a word each: dark, warm or bright; thin, full or boomy; sharp, soft or slow; short, medium or long; tonal, mixed or noisy. A word says where the number lies among samples of the same category, named by words_among, so a long kick rings for 150 ms and a long 808 for two and a half seconds. lines lists the two lines between each field's three words, under any for every sample and under a category for the fields where its samples spread enough to tell apart: a number under the first line takes the first word, one at or over the second the third. A sample of a category with no lines of its own, or of none, is read against any. The lines are fixed: the thirds of the 1,318 samples of one library that are not loops, on October 9, 2026, rounded."),
    ("category", "category is read from a file's name and is other for a name that says nothing. measured.category is what a single sound measures as where that is clear, hat or kick, and null otherwise: a short noisy sound with nothing low is a hat, a short low one with a hard start a kick. --category C finds the samples named C and those named for nothing that measure as C, and such a sample's words are C's."),
    ("search", "--sort FIELD puts the most first: duration the longest, centroid the brightest, low the most low end, attack the slowest, decay the longest ringing, noisiness the noisiest, loudness the loudest and punch the hardest hit; --reverse turns the order around, by name too. A word as a flag keeps the samples it is true of, --short --bright, and --min-FIELD X and --max-FIELD X those whose number is between, with the same names as --sort: daw samples search kick --sort punch --limit 5; daw samples search snare --short --bright; daw samples search --category hat --max-decay 60 --sort loudness. --pitched, --unpitched, --note-range C1-B1, --measured-type and --measured-bpm filter by pitch, kind and tempo as measured, and --measured-key KEY by key (samples.key)."),
    ("like", "daw samples like SAMPLE lists the measured samples nearest a chosen one in sound, nearest first, 10 unless --limit. SAMPLE is an id, a path, or a file in a project, which is measured there and then. It is compared with the samples of its category, by its name or else as it measures, and with every sample when it has none, which among says as any; --category C chooses, and --category any is every sample. A loop is compared with loops and a single sound with single sounds. distance is in steps over the numbers both have, the root of the mean of their squares: a step is half an octave of centroid_hz, 0.15 of low_fraction, a doubling of attack_ms plus 1, a doubling of decay_ms plus 10, 0.15 of noisiness and 6 dB of punch_db. Loudness is left out, since a gain changes it, and so is pitch: transpose the pad. Under 1 is close; compared counts the samples it was held against and not_measured those left out."),
    ("favorites", "daw favorite list prints what the person keeps at hand, in the order it was added: a sample by its file's path, a patch, a rack or an instrument rack by name, or a device kind, each with whether the library still has it; the app's browser lists the same under Favorites, first among its sections. daw favorite add KIND WHAT adds one, checked against the library, KIND being sample, patch, rack, instrument-rack or device and WHAT the file, the name or the kind; daw favorite remove KIND WHAT takes it out and leaves the thing itself. The file is ~/Music/AAW/library/favorites.yaml (or under AAW_WORKSPACE). A favorite is a hint about taste: reach for them before searching."),
    ("key", "A sample's key is measured from its audio: daw samples analyze gives key, with tonal false and name null for a sound with no key, a drum, a noise or one note alone, and otherwise name (A minor), tonic, mode, confidence, relative (C major), scale_confidence, candidates (the four likeliest, with their confidence) and profile (the share of each pitch class, C first). A key and its relative have the same notes and differ only in which is heard most, the least certain part, so scale_confidence, the two together, is usually the higher; a key a fifth from the true one is the commonest mistake, and then with a high confidence, so read the candidates and the chords. daw samples search --measured-key KEY keeps the samples measured in KEY or its relative, KEY as A minor, Am, F#, Bbm; --key-within N adds those a transpose of up to N semitones puts there, nearest first, and each row's measured.to_key has the transpose, then_key and relation (same key or relative key). A song declares no key: daw key PROJECT measures one from what the song plays, each heard note by its length, a pad's or an audio clip's sample by the key its audio has moved by its transpose and repitch, for as many beats as it sounds, a sample counting as one voice and a sample with no key adding nothing; from says what it was measured from. daw key PROJECT --sample SAMPLE, a library id, a file or one of the song's samples by its id, repeated for several, gives each sample's key, the transpose from -6 to 5 that puts its notes on the song's key's (0 for a sample in the relative key), then_key and relation, and for a loop source_bpm and repitch_semitones: the transpose is for the sample at its own pitch, as --stretch preserve_pitch plays it at the song's tempo; with --source-bpm and the default repitch, add repitch_semitones' opposite. Place it with daw audio add ... --transpose N or a pad's transpose."),
    ("chords", "daw samples analyze gives a loop with a key its chords, each with at_beat from the loop's first beat, beats, chord and fit. daw samples chords FILE gives a whole song's key and its chords on its beat map (daw samples beats, whose corrections apply): each chord with its bar, beat, seconds, until_seconds, beats, chord and fit, --near TIME --window S (10) for those around a time. A chord is a major or minor triad, 7, maj7, m7, dim or sus4, with /BASS when the bass note under it is another of its notes, and N where nothing is like a chord; it changes more readily on a bar line, and is named in sharps or flats as the key is. fit is from 0 to 1, how like the chord its beats are: real songs are mostly 0.55 to 0.9. A passage of drums alone is like some chord too, with a lower fit. Modes are not named: a song in D dorian reads as C major or A minor with Dm chords."),
    ("swing", "swing is where the second note of a pair falls within the pair: 0.5 straight, 0.667 a triplet feel, 0.75 at most, the pair a beat on the 1/8 grid and half a beat on 1/16. daw samples analyze gives a loop's under rhythm.swing and daw samples beats a song's, against its beats: grid, swing and feel (straight under 0.52, triplet within 0.02 of 0.667, swung otherwise), eighths and sixteenths each with their own swing, onsets, spread and late_ms, the second note's lateness against straight; delay_beats, how far to move the second note of each pair when writing notes. A groove is on the 1/16 grid when a quarter of its off-beat onsets are on sixteenths. Null swing, with why, when too few onsets are between the beats."),
    ("limits", "Measurements of the first two minutes of a file; the centroid, the low end and noisiness are of the channels' sum. They do not say what a sound is: two samples a step apart can be a snare and a rim. A click before a slow swell has one attack, the click's or the swell's, and a sound with an echo a long decay. A fast sweep is not like itself a moment later, so a short kick that is mostly its sweep reads as noisy, and noise held to a narrow band, or a rumble under 100 Hz, as partly a tone. A loop's numbers are of the whole loop, not of its hits. The words' lines came from one library of bought sample packs and may sit elsewhere for another. Nothing is heard: audition a choice for the person with daw samples audition, or place it and let them listen."),
];

const BEATS: &[(&str, &str)] = &[
    ("command", "daw samples beats FILE measures a whole song: its tempo, every beat, the downbeats and where the arrangement changes. Where daw separate setup has installed the downbeat model it hears the beats and the bars, and the onsets place the beats; without it the onsets do both. FILE is audio the engine reads; import an .m4a or .mp3 first and measure the copy in the project. It prints a summary, --all lists every beat, and the map is kept beside the file as NAME.beats.json."),
    ("near", "--near TIME lists the beats within --window seconds (3) of a time given as seconds or m:ss, each with its bar, beat, strength and offset_seconds, and the nearest beat, downbeat and phrase start. A timecode in a request is approximate: take the nearest downbeat, and prefer one that starts a phrase."),
    ("tempo", "tempo.steady means one grid fits the song and its beats are that grid's. drift_ms is how far runs of beats stray from it. ambiguous_with lists half or double the tempo, and the onsets' own first choice where it is another; --bpm settles it. With the model, a tempo it hears under 70 BPM, or under 90 where what starts between its beats starts nearly as strongly as its beats, is doubled: trap counted at 70 is 140, a slow groove at 82 stays 82. In a song in segments, tempo.bpm is the first segment's, steady is false, drift_ms is the largest segment's and bpm_range spans them all."),
    ("segments", "tempo.segments lists where the tempo steps, one segment for a song of one tempo. Each has the bar and seconds it starts from, on the bar line nearest the beat its tempo starts on (beat_seconds), its bpm, steady, drift_ms, bpm_range and ambiguous_with as a whole song's, beats_from (onsets, model, or followed: beats followed one by one without the model, each moved to its attack) and set_by (measurement or request). A step is a change of the beat's length of more than 4% that holds for two bars; a fill, a ritardando shorter than that or a band's drift is not one, nor is a stretch at half or double the tempo: a half-time switch is the same tempo counted twice as slowly, and a segment at half or double its neighbour lists the neighbour's tempo in ambiguous_with. Beats and bars are counted on across a step, so bar 69 of the song is bar 69 of the map. With the model, the longest segment is counted as a song is and each other at half, the same or double, whichever is nearest it: a 140 trap song the model hears at 70 that switches to what it hears as 85 is 140 then 170. --segment-at TIME, given once for each, says a step starts at the beat nearest TIME; --bpm 140,170 gives a tempo for each segment in turn and settles each one's half or double time. Both are kept with the map until --refresh."),
    ("downbeat", "downbeat.set_by is model, measurement (without the model: one downbeat for the whole song, scored from what tends to happen there, with candidates for each place a bar could start) or request. confidence is the model's median odds at the bars' downbeats, or the chosen candidate's. uncertain_bars lists the bars whose downbeat the model gives under even odds: write a --click audition there for the person. --downbeat TIME makes the beat nearest TIME a downbeat and bars of the map's length run from it to the next --downbeat, whatever the model hears; give it again where the map goes wrong later. --bpm, --downbeat and --segment-at are kept with the map until --refresh."),
    ("bars", "Bars count from 1 at the first downbeat; beats before it are bar 0. beats_per_bar is the bar the model most often hears (meter_set_by model), the --meter given, or 4 without the model. odd_bars lists each bar of another length with its bar, seconds and beats: a bar of three before a chorus, an edit off the downbeat; the bars after it are counted from it. Each beat's index counts beats from the first downbeat, whatever the bars' lengths."),
    ("model", "model says whether Beat This! (CPJKU, MIT), the downbeat model daw separate setup installs, made the map: used, or a note on why not. heard_bpm is its tempo; counted is as heard, doubled, halved or at --bpm. beats_from is onsets when the onset grid at that tempo has the model's beats within 40 ms (agreement, the share that do), which places them to a fraction of a millisecond, or model when it does not: then the model's beats are each moved to the attack within 30 ms. A map made without the model is measured again once it is installed."),
    ("swing", "swing is how late the song's off-beat notes fall against its beats, where the second note of each pair falls within it, 0.5 straight; daw describe samples.swing says what each field is. daw samples chords FILE gives the song's key and its chords by bar and beat on this map."),
    ("phrases", "phrases are downbeats where the arrangement changes, with change from 0 to 1 against the song's largest. They are hints and can be a bar off."),
    ("click", "--click OUT.wav writes --seconds (20) of the song around --near, or from the first downbeat, with a click on each beat and a higher one on each downbeat. It is for a person to hear; it is not something you heard."),
    ("hits", "daw samples hits FILE --band B lists the hits sounding in one band of a song or a stem, which daw listen cannot, since its hits are the ones the song schedules. B is kick (45-90 Hz), snare (1500-4000), hats (7000-16000), all (the default) or LOW-HIGH in Hz. Each hit has seconds, where its sound starts, to within about 2 ms; bar, beat (from 1, a fraction between beats) and sixteenth (BAR.BEAT.N, N from 1 to 4) on the file's beat map, with off_grid_ms from that sixteenth; level_db against the band's loudest hit; rise_db over the 100 ms before; and gap_seconds and gap_beats to the next, so a missing hit or an extra one stands out. levels counts the hits in each 3 dB under the loudest, down to -30, and loudest_dbfs is that hit's level: one instrument's hits are usually a cluster near 0 with a gap under it, and what lies below is quieter hits, other drums leaking into the band and swells where another drum's attack falls. --min-level (-20) and --min-rise (6) say what is listed, --near TIME --window S (5) the hits around a time, and near.of how many there are in all. --picture OUT.png draws the band's level over the file's, a row of eight bars at a time, each hit marked at its level: read it before placing anything against the hits, and never check one detector with another. On a full mix the kick band holds the bass too: separate the drums (daw separate --split stems) and run it on the drums stem. A file too short for a beat map has hits in seconds only, and no_beat_map says why."),
    ("transcribe", "daw transcribe SOURCE lists the notes a part plays, heard from its audio by Spotify's Basic Pitch (Apache-2.0), which daw separate setup installs into the separation environment; it runs on the processor, a few seconds for a song, and nothing leaves the Mac. Give it one instrument: a stem from daw separate, bass, other, vocals, or guitar and piano from stems6; a full mix gives every part's notes at once. Each note has pitch (C4 is middle C) and midi, seconds and until_seconds, bar, beat, sixteenth and off_grid_ms as daw samples hits places a hit, beats from bar 1 and length_beats, velocity from the part's own level where the note starts (127 at the loudest note, 1 at 40 dB under; level_db is that level), confidence, the model's mean activation over the note from 0 to 1, and bend_cents, how far its pitch slides or wavers, in steps of 33 cents. count and sure (confidence 0.5 or more) count the notes; left_out counts what was taken out, each when it applies: outside_the_clip, joined (one pitch heard twice at once, or split where it wavered into a piece under 80 ms, made one note again; a note struck again legato is kept), not_the_line, outside_midi, outside_range and under_min_confidence. --line keeps one note at a time, for a bass line or a lead: of notes starting together the surest stays, an octave nearly as sure is octave_doubt beside it, and a weaker note an octave or a semitone from one that sounds is dropped. --range E1-G3 keeps the notes in a range; --min-confidence leaves out the less sure (none unless given; a bass's octave ghosts sat at 0.34 to 0.38 and chord tones as low as 0.35); --near TIME --window S (10) lists those around a time. A part daw separate made is placed on its source song's beat map, which it shares to the frame; --beats FILE names another file whose map to use. --text gives note text (daw describe midi.text) on --grid (1/4), bars of beats_per_bar beats, from_bar the bar its first cell is; --midi OUT.mid writes a type 0 file in the part's beats, bar 1 at bar_one_beat; --quantize GRID moves the written notes onto a grid counted from the part's bars, as daw note quantize does, while the listed notes keep their times. --project SONG adds a note clip, the one change to the song, made last, so a step that fails leaves it as it was: from an audio clip, tracks.T.audio.N, only what that clip plays, where it plays it, a beat of the part as many of the song's beats as the clip plays it in (song_beats_a_beat), the pitches moved as the clip moves them, by its transpose and a repitched source_bpm, before --range; from one of the song's samples or a file, with bar 1 at --at (0); a bar before bar 1 when notes come before it, and notes before the song's start are left out and counted in before_the_song. It goes on --track, a MIDI track, or a new track named after the part with no instrument: give it one (daw describe synth) to hear it. Notes start about 15 ms after the beat map's attacks on a bass, the model's frames being 11.6 ms. A voice comes out in pieces where it slides; a dense other stem gives the chords' top voices more surely than their inner ones; which octave a bass note is in is the commonest doubt. The notes are estimates: play them with the part, or let the person hear them, before building on them."),
    ("drums", "daw transcribe SOURCE --drums lists a drum part's kicks, snares and hats, heard from its audio on this Mac with no model: General MIDI's C2 (36), D2 (38) and F#2 (42). Give it the drums stem from daw separate. A moment is where daw samples hits finds a hit in the kick, snare or hats band; what sounds there is read from its spectrum over 90 ms, as a sum of each drum's sound learned from the part's own hits, so a kick's beater click in the snare's band is not a snare. Each hit has drum, note, midi, seconds, bar, beat, sixteenth and off_grid_ms as daw samples hits places them, beats from bar 1, level_db against that drum's loudest and velocity from it (127 at 0, 1 at 40 dB under; a drum 15 dB under its loudest is not listed). drums gives each one's count and clearest_seconds, its clearest hit; unnamed counts moments no drum explains, toms and cymbals among them. grooves are the bars that play the same hits: each groove's id (A, B, ...), bars as [from, to] runs, count, hits, and differs, each bar of it with the hits it has extra or missing as DRUM BEAT.N; a bar is of a groove when four in five of the hits either has are shared, and a groove needs four bars. fills are the runs of bars of no groove. --text gives each clip as note text, a row a drum, kick first, | between bars, on --grid (1/4). --midi OUT.mid writes every hit as played. --project SONG adds, in one batch, a MIDI track drums (or --track, a MIDI track) whose Sampler plays pads kick, snare and hat cut from the part's clearest hits, imported as samples TRACK-DRUM, and its clips: a run of one groove is one clip looped a bar and two grooves in turn one looped two bars, each note at the median velocity and timing its bars play it with; a fill is a clip of its own as played; --as-played writes one clip of every hit instead. Bar 1 lands at --at (0), or where an audio clip tracks.T.audio.N plays the first downbeat, as for notes. A part whose tempo moves is warned of: its notes go by its beats, so at one tempo they leave its audio by up to the drift given. --line, --range, --min-confidence and --quantize are for pitched parts. A hat struck with a kick or snare is the hit most often missed, and a groove's majority decides it; toms, cymbals and open hats are not written. Estimates: play the track under the stem, or let the person hear it, before building on it."),
    ("form", "daw samples form FILE gives a whole song's sections on its beat map (daw samples beats, whose corrections apply): which bars are the same music. Every bar is compared with every other by its pitch classes, beat by beat, and its level in 32 bands, each comparison as a rank among the song's pairs, so a song of one chord is told apart by its sound and one of one sound by its chords; sections start where what follows a bar line is most unlike what came before it, at least four bars apart and two from the song's ends, and where the voice comes in after two bars' rest. Each section has label, a letter, the same as an earlier section's when its chords and sound match it bar for bar, from their starts or their ends, with ′ when only its chords match (varied) or when they match moved some semitones (moved: the music again in another key); like says which section, how, the semitones and how alike its chords and sound are, as ranks from 0 to 1. A section that matches an earlier one when it starts a bar sooner or later is moved there. name says what it holds: intro and outro, verse, pre-chorus (always just before the chorus), chorus (of the music that comes back and is sung, the loudest, or what that always leads into), post-chorus (always just after it), bridge (sung once, after a chorus), instrumental, break (no drums, quiet), drop (louder than the chorus and not sung) or section; named_by says from what. Each has bars as [first, last], count, seconds and until_seconds, key with key_confidence and key_sure (plainly in it, daw samples chords' test; a section of a full mix often is not, and its likeliest key is still given), level_db, starts_by (the song's start, the voice coming in or a change) and change, how unlike its first bar line is, from 0 to 1. form is the labels in order. key_changes are where the key moves: a section that is an earlier one moved, with semitones, and a key plainly held from a section to the song's end over eight bars or more; a key that comes and goes with the chords is not one. With the parts daw separate --split stems made of the song beside it, in its project's separated folder, found by its recipe and listed in parts, a section's sung and drums are the share of its bars the voice and drums play in (within 20 dB of their loud bars); a part 30 dB under the song is in silent_parts. checks: meter and odd_bars as the map has them; beat.divides_in, 2 or 3, from where the onsets between beats fall, at a third or a half (thirds_share), and heard_as, the meter that makes, 12/8 for four beats that divide in three; beat_changes_length, runs of eight beats or more whose length is 1.3 times the usual or under, where the map may count another pulse; drums, with a drums part, cycle, the beats the kick and snare fall on in most bars, and bars_off, runs of bars whose kick and snare match that cycle better turned a whole number of beats, as if each bar started earlier or later. warnings say what to correct: a meter the beat's division disagrees with, a doubled beat that divides in three (--bpm the heard tempo counts it as heard), a pulse that changes, and bars the drums place elsewhere (daw samples beats --downbeat). With the words daw transcribe --words kept beside the voice part (daw describe beats.words; the form never runs Whisper itself), named_by starts with the words and words_file names them: the hook is the line sung most often, three times or more, with the lines that come back within two bars of it; a run of four bars or more singing it starts a section at each end where the music does not start one within four bars (starts_by the hook coming in or the hook ending); the sections half of whose bars sing it share one letter, whatever the music gave them; and the chorus is the sung music that comes back with its words: same_words, for each letter of two sections, the mean share of the shorter section's words found in order in the longer, 0.5 or more, the loudest such, where a verse comes back with new words. Each section then has words, its first eight, hook, the share of its bars that sing the hook, and same_words. Without the words, with a voice part, named_by says the command that gets them. --picture OUT.png draws the bar matrix with the sections marked: a light line off the diagonal is music that comes back. Estimates: without the words the names are guesses from where the voice and drums are; with them the chorus is the music that comes back with its words."),
    ("sound", "daw samples sound FILE reads how a song sounds, and with the parts daw separate --split stems made of it beside it (found as daw samples form finds them, listed in parts) each part, for what a producer sets when mixing it; --part NAME, repeated, reads only those, mix for the song itself. sound has each one read: tone, width, dynamics, pumping and tails. tone.third_octaves_db is its spectrum in the 31 third octaves daw listen uses, tilt_db_per_octave its slope (0 for pink noise), plays_hz the third octaves within 30 dB of its loudest, and eq the bands of an eq effect (daw describe effects.eq) that turn flat, pink noise, into it: highpass and lowpass where it ends, shelves and bells within 15 dB inside the range it plays in, each band picked from a table and then all moved together to the least error, error_db what is left, in dB over the third octaves. width: side_share, the side's share of the power (0 mono, 0.5 left and right unrelated), and correlation, whole, by band (low under 250 Hz, mid to 4 kHz, high) and by_section on the form's sections, which sections lists (none without a beat map, and no_sections says why). dynamics, over the 50 ms stretches within 30 dB of its loudest: crest_db, the median of how far each 400 ms's peak stands over its RMS; level_range_db, from the 10th to the 95th percentile of its level; near_top_share, how much of the time it is within 3 dB of its 95th; peak_dbfs; level_dbfs while it sounds; against_mix_db, a part's against the song's. No compressor setting is read from these: on a held part a compressor narrows the level range, but on drums its attack decides whether the crest rises or falls. pumping, of a part other than the drums: the part's level after each kick against the 15 to 60 ms before it, the median over the kicks it sounds at, as curve (ms from the kick, dB), depth_db its deepest dip within 200 ms at at_ms, half_a_kick_later_db the same read halfway to the next kick, and heard when the dip is 1 dB or more and 1 dB deeper than that; then release_ms (and release_beats), from the deepest point until the dip is a factor e shallower, as a compressor's release is set, and in_the_mix, whether the song itself dips over the kick's body, 300 Hz to 2 kHz, which kicks.the_mix_dips gives in full: a dip the mix shares is in the record, a sidechain or a bus compressor the kick drives; one it does not may be the separation taking the kick out of the part. kicks says how many and from where: the drums part's, as daw transcribe --drums hears them, or the song's kick band. tails: ends are where the part stops, its level 200 Hz to 6 kHz falling 6 dB within 150 ms after 300 ms of sounding and not coming back for 400 ms; at each, two lines are fitted to what follows, down to 50 dB under or the part's floor, the sound stopping and then its tail, and decay_seconds is the median time the tail takes to fall 60 dB, a reverb's decay as decay_seconds sets it, with decay_spread_seconds (the middle half), consistent (within a ratio of 1.6) and under_db, how far under the sound the tail starts; a ringing sound, a cymbal or a held piano, reads as a tail too. echoes: for each spacing from 0.1 to 2 s, the first half second of each tail is compared with the stretch that spacing before the end, how the level moves step to step, and heard is a spacing at which they are alike (0.5 or more as a correlation, 0.3 over the typical spacing's) and the tail is 3 dB quieter or more than what it repeats; spacing_seconds, spacing_beats and nearest, the nearest division with off_ms, first_repeat_db, falls_each_db, how much each repeat falls, and feedback_percent, as a delay's feedback_percent sets it; a part that plays the same figure on at the spacing is not a repeat. --against FILE, a part made in a session such as a render's stem: each eq is then the bands that turn FILE into the part read (from says which), and dynamics.against how far apart they are, positive where the part read has more. --picture OUT.png draws a row a part: its tone against flat with the eq's curve, its level around the kick with the mix's, and its width by section, titled with its tail. Each value is an estimate from decoded audio, checked on renders made with known settings (a reverb's decay to within 15%, a delay's spacing, feedback and level, a sidechain's depth and release, an eq's curve to under 1 dB); a separated part carries what the separation left in it, and a measurement is not a listen."),
    ("words", "daw transcribe SOURCE --words lists the words a voice sings, heard by OpenAI's Whisper (MIT) through mlx-whisper on the Mac's GPU, which daw separate setup installs into the separation environment with its two models (a file the Hugging Face cache already holds with the manifest's hash is linked, not downloaded); nothing leaves the Mac. Given a song daw separate took apart it reads the vocals part beside it (path, song, voice_part); given a part, the part, on its song's beat map; a file with neither is read whole, and warned of. large-v3-turbo reads the whole voice, each 30-second window on its own, seeded so the same voice gives the same words. read_again lists what was in doubt and read again by large-v3 on clips of 6 to 10 seconds, never the whole song: a stretch of 2 s or more with no words in which the voice part is loud for 1 s (within 20 dB of its 99th-percentile 50 ms frame; not looked for on a whole mix), and a line whose words' mean probability is under 0.65; each with seconds, until_seconds, bars, why, clips, kept (again where the first reading heard nothing or was less sure, else first), first and again, the two readings' words, and their probabilities. A word Whisper stretches past 2 s is taken to end there. lines: text, seconds, until_seconds, bar, beat, sixteenth and off_grid_ms by the nearest sixteenth, bars (first, last), probability, read_again when a word came from the second reading, song_beat from an audio clip tracks.T.audio.N, and words, each with the same places and its probability. A line ends where Whisper starts a segment, at a pause of 0.5 s, a sentence's end, a comma once 2.5 s long, and one over 6 s is split. repeats are lines of three words or more 0.8 alike (lower case, no apostrophes) sung twice or more, most often first, with text, count, bars and seconds; hook is the first. word_count, sure (probability 0.5 or more) and line_count count them; models gives each reading's model, version and seconds. What was heard is kept beside the voice as NAME.words.json (words_file; kept says it was used), read again when the voice or --language changes, with --again, or when the second model was missing and is here now; nothing is kept beside a library file. --language (en; '' lets Whisper tell), --lyrics OUT.txt writes the lines with time and bar, --once reads once, --near TIME --window S lists the lines around a time, --beats FILE places them on another map. Notes' flags are refused with it. warnings: Whisper writes down the lead voice, so backing vocals and ad-libs are mostly missing; a mix was read; stretches not read again for want of the second model; loud voice where no words were heard even read again, to listen at. Word times say where to look within about 150 ms. Estimates: read or listen along before building on them."),
    ("study", "daw samples study FILE runs every measure here on a song and the parts daw separate --split stems made of it, in the order each needs the last, and writes them into one folder: study/NAME in the song's project (NAME its sample ID), or --out DIR, which a file outside a project needs. The measures, each the reply of the command named: grid (daw samples beats, with its corrections, and bars, each bar's seconds), harmony (daw samples chords: key with camelot, chords, and chords_sure_share, the share of beats whose chord fits 0.5 or more), tuning (cents from equal temperament on A 440, a4_hz, concentration from 0 to 1 and spread_cents, from the loudest partials of the other part, or the song without one, from 80 Hz to 2 kHz), words (daw transcribe --words, read before the form so the form names the chorus by them; lyrics.txt), form (daw samples form; form.png), notes (daw transcribe on bass and vocals one note at a time and on other, guitar and piano, each part's notes, note text and PART.mid; a part in the form's silent_parts is not read), drums (daw transcribe --drums on the drums part; drums.mid), sound (daw samples sound; sound.png) and master (daw listen's figures for the song, each form section's loudness relative to the whole, overview.png and spectrum.png). study.json holds kind, schema_version, made, song (path, sha256, seconds, sample_rate, channels), parts (files, split, model, residual_db, recipe; null, and no_parts says how, without them), measures, each with state (measured, not measured with why, failed with error and where, or skipped), about, same_as, seconds and confidence: value, from 0 to 1 or null where one figure would mislead, and of, what it is (the downbeat's confidence, the key's odds, the tuning's concentration, the share of words and of notes heard surely, the share of drum hits a drum explains), bars, each bar from 1 with its seconds, beats, section and name, chords (? marks a fit under 0.5), groove (a groove's id or fill), words (the lines that start in it), notes (a count a part) and bass (the bass notes' names), and at_a_glance. study.md is a summary of it for a person. A measure that cannot run says why, a fault in one is kept as failed, and the rest run on; --skip MEASURE, repeated, leaves one out, and grid cannot be. Running it again replaces what it wrote there and nothing else. The reply gives the paths, measured, not_measured, failed, skipped, at_a_glance, files and seconds. Several minutes on a song with parts, most of it the words and the sound. Every figure is its command's estimate: nothing is heard."),
    ("limits", "Estimates from audio. The model can hear stray downbeats in a sparse intro, and a mix and its drum stem can disagree on where the bars start: say which you read. Tempo steps are found where they hold two bars; a ramp over several bars is followed as drift or cut into steps, and a stretch a model hears at a tempo none of half, the same or double reaches (a riff heard at 3:4) is a segment at the tempo heard: give --bpm for it. A quiet hit under a held note in the same band can be missed, and two hits closer than 50 ms are one."),
];

const LISTEN: &[(&str, &str)] = &[
    ("command", "daw listen RENDER measures a saved render. RENDER is the render's folder, its report.json, its mix.wav or renders/latest.json; any other audio file is measured too, without sections or stems. It prints a report and writes it under analysis/ in the render's folder with overview.png, the energy over a spectrogram, and spectrum.png, the mix's third octaves over its stems'; --no-images leaves the pictures out. daw compare BEFORE AFTER measures two renders and reports after minus before, as they are and with the after matched to the before's loudness. These measure; they do not hear, so do not say you listened."),
    ("measurements", "mix, each entry of sections and each stem under tracks, whole and by section, hold integrated_lufs (BS.1770-4, gated), peak_dbfs, estimated_true_peak_dbtp, rms_dbfs, crest_db, band_dbfs and band_fraction in seven bands (sub 20-60 Hz, low 60-250, low_mid 250-500, mid 500-2000, high_mid 2000-4000, high 4000-8000, air 8000-20000), stereo_correlation and side_energy_fraction, and the finer spectrum_db and tilt_db_per_octave. mix and each entry of sections also hold loudness_range_lu, max_short_term_lufs and max_momentary_lufs. null is undefined, such as the loudness of silence. timeline has the energy of each beat and the short-term loudness."),
    ("spectrum", "spectrum_db is the power in each of 31 third octaves, dBFS, at the standard centers from 20 Hz to 20 kHz, listed once as methods.third_octave_hz: where band_dbfs says a stem is heavy from 250 to 500 Hz, spectrum_db says whether that is a bump at 315 Hz or the whole octave. A band is null where the audio is too short to tell it apart. tilt_db_per_octave is the slope of a line through the bands from 50 Hz to 10 kHz: 0 for pink noise, which has the same power in every octave, +3 for white, lower for a darker sound; it does not move with the level, and is null for a sound that fills under half of those bands, such as a kick or a hat. The whole render's are printed, of the mix and of each stem; a section's are in the written report and printed by --section, and its tilt is printed. spectrum.png draws the mix's curve over the stems', the eight that come nearest the mix in any band each in a color, for seeing which stem makes a bump."),
    ("resonances", "resonances, of each stem and not of the mix, are narrow peaks that stay where they are while the notes move: a ring, a filter's peak, a sample's own partial. Each has freq_hz and note, the nearest pitch; prominence_db, how far it stands over the median level of the two octaves about it; q, its frequency over its width; present_fraction, the share of the bars where the stem sounds that it is found in; and could_be_note. Up to five are printed, those the notes do not explain first and then the most prominent, and resonances_omitted counts the rest. freq_hz, prominence_db and q are the three numbers an eq's bell takes: a bell at freq_hz with gain_db of minus the prominence and that q lowers the peak, and daw compare then shows by how much. prominence_db reads a little under the gain of a bell that made the peak, about 6 for a bell of 9 at a q of 8. q is measured 3 dB down, or halfway down a peak under 6 dB, and a peak narrower than a twelfth of an octave reads as about 16, however narrow it is. resonances is null for a stem that sounds in fewer than four bars: too few to tell what stays from what passes."),
    ("could_be_note", "could_be_note is read from the song, not the audio. true: the peak may be what the track plays, because nothing it plays moves in pitch, as a drum's hits or one held note, so nothing tells a ring from the sound's own partials; or because in half the bars a note it plays has one of its first sixteen partials within half a semitone of the peak. false: the track's notes move and none of them explains a peak that stays, which is what a resonance is. null: the song does not say, since the track plays audio clips or nothing. A group is read from its tracks and a return from the tracks that feed it. A true peak can still be a ring worth cutting; a false one is the stronger evidence."),
    ("section", "daw listen RENDER --section ID prints one section in place of the report: mix, what daw listen measures of the mix in the section with its spectrum_db, and tracks, each stem's measurements there with its spectrum_db, its resonances over the section's bars and its hits in it. third_octave_hz lists the bands, translation has what the mix loses there in mono and on a small speaker, and effects what each compressor, limiter and clipper took off in the section."),
    ("stems", "tracks holds a stem for each track, group and return, as the render wrote them: a track's sound after its effects and fader and before the master's effects, a grouped track's before its group. musical_context is read from the song: how many hits each track schedules, whole and by section; hits says how hard they land."),
    ("overlap", "overlap says where two stems put their energy in the same band at the same moments: a kick and a bass both loud under 90 Hz on the same sixteenths. pairs lists up to five pairs, the most contested of the time first, and pairs_omitted counts the rest. A render of one stem, or a file, has overlap null. Every pair of stems is read but a group against its own tracks and a return against what feeds it, whose sound is theirs; a group's pair is left out where one of its tracks' pairs names the same bands."),
    ("contested", "A cell is a band over a sixteenth note, or the next note up that lasts 100 ms (cell_beats): third octaves from 89 Hz to 20 kHz, and 20-45 and 45-89 Hz below. Two stems contest a cell when the weaker is within 6 dB of the stronger and within 9 dB of the stems' sum there, so the pair is what is heard. A cell does not count when the sum there is 40 dB under its band's loudest or 70 dB under the loudest anywhere, or is the skirt of a louder band: 12 dB under the band beside it, and 4 dB more for each band further. A stem sounds in a cell when it is within 9 dB of the sum there."),
    ("pair", "a and b are the stems. band_hz is the range of bands the pair contests most, and other_bands_hz any other ranges. fraction is the contested moments over those where either stem sounds in the range; fraction_of_a and fraction_of_b are over the moments where that stem sounds, so a kick under a held bass reads fraction 0.25 and fraction_of_a 1: contested every time it hits. contested_beats is for how long in all. level_dbfs is the level of the stems' sum in the contested cells, and level_difference_db is a minus b there. keyed is true when one has a compressor keyed by the other: the duck is already in the audio and lowers the fraction. worst is up to three sections, or runs of bars in a song without sections, where the fraction is highest, with at_beat and length_beats. A range is named when its fraction is 0.25 or more, or 0.5 of one stem's moments, for 4 beats or more."),
    ("one_pair", "daw listen RENDER --overlap A B prints one pair in place of the report: ranges, every range the pair contests, each with its fraction in every section; bands_hz, the 26 bands; whole, each band's a_dbfs and b_dbfs, the stems' levels over the render, with its fraction, fraction_of_a, fraction_of_b and level_difference_db; and sections, each with its fraction in every band, null where neither stem sounds. related is true for a pair the list leaves out, such as a group and its track. It writes overlap-A-B.png: bands up, beats across, each cell in the color of the stem that is louder there, and dark where the two contest it."),
    ("look", "daw look RENDER --bars 19-21 --track drums --track bass draws that stretch as a PNG and prints its path as picture: open it, since the rest of the reply does not say what it shows. RENDER is what daw listen takes, or any audio file. The range is one of --bars A-B, from the start of bar A to the end of bar B, counted from 1; --beats A-B, the song's beats from 0; --seconds A-B, as 80-84 or 1:20-1:24; and --section ID; the whole without one. --track names a track, group or return of the render, or mix, up to 6; the mix without it. Each is drawn under one ruler of bars with the sections' names: its clips with their fades and the notes it plays by pad or pitch, a line down the waveform where each clip starts or ends (green) and each note starts (orange), the waveform scaled to its own peak, and a spectrogram from 25 Hz to 20 kHz, 80 dB deep on one scale for every row. An audio file has bars where daw samples beats has kept a map beside it. The PNG is under analysis/look/ in the render's folder, for a file in the Mac's temporary folder, or where --picture OUT.png says."),
    ("look_for", "Look when the question is whether something is wrong and not how much: a click, a straight bright line up the spectrogram at an edit; a tail that stops at a clip's edge; a hit that starts before or after its note's line; two kicks that do not start together; a riser, a fade, a duck that does not have the shape meant. Look close: a bar or two for timing, under a beat for an edit's edge, since a picture is about 1200 columns whatever it covers. In a long stretch the bass is spread over up to 170 ms, so read timing from the waveform. Read a level, a frequency or a position from daw listen, daw joins or the song, not from the picture's pixels. Looking is not hearing: do not say you listened."),
    ("translation", "translation says what the mix loses somewhere else, as arithmetic on the render: mono, summed to one channel as a mono button does it, and small_speaker, through the band a phone's speaker plays. Every loss is in decibels at or under zero, and -60 stands for 60 dB or more: gone. observations are the largest in words: a band of the mix that loses more than 3 dB in mono, with the stem that loses it there; a stem that loses more than 3 dB in mono, with where; and a stem that loses more than 20 dB on the small speaker. A stem more than 40 dB under the mix is not named, nor a group whose track is; at most five stems are named for each of the two, and observations_omitted counts the rest. daw listen RENDER --write-translation also writes mono.wav and small-speaker.wav beside the report, with their paths under translation_audio, for the person to hear what was measured: you did not hear them. small_speaker_gain_db is how far the second was lowered so that its peaks fit, 0 when it was not."),
    ("mono", "translation.mono has loss_db, the power of the mid, (L+R)/2, against the mean power of the two channels: 0 when the channels are the same, -3 when they have nothing in common, which is as far as width alone goes, and further only as they near opposite polarity. Over all frequencies it is 10*log10(1 - side_energy_fraction). band_loss_db is the same in each of the seven bands, which says where: a pad that is wide up high and one whose low end cancels can have the same loss_db, and only the second is a fault. sections has both for each section of the mix and tracks for each stem. A band more than 60 dB under the sound's loudest is null: there is nothing there to lose. mono is null for a file of one channel. A utility with mono_below_hz on the stem that loses its low end is the usual fix, and takes those bands' loss to within a decibel of 0."),
    ("small_speaker", "translation.small_speaker is the mix and each stem through a highpass at 200 Hz and a lowpass at 8 kHz, 24 dB an octave each (band_hz, slope_db_per_octave): a stand-in for a phone's speaker, not a model of one. loss_lu is the filtered mix's integrated loudness minus the mix's, and loss_db the power it keeps; sections has both for each section. tracks has each stem's loss_db, its filtered power against its own, and share_change_db, its loss minus the mix's: under zero the stem falls back on the small speaker, over zero it comes forward. A sine bass at 50 Hz loses 48 dB and is not there; driven into saturation, which gives it harmonics over 200 Hz, it loses under 20. Energy over 200 Hz says a bass's harmonics are there, not how loud its note seems."),
    ("loudness_range", "mix and each entry of sections hold three figures that stems do not: how far the loudness ranges and where it is loudest. loudness_range_lu is the range of EBU Tech 3342: the loudness of the last 3 s is read every 100 ms, the readings under -70 LUFS and those more than 20 LU under the mean of the rest are left out, and the range runs from the 10th to the 95th percentile of what is left. It is 0 for a sound at one level and 10 for one whose halves are 10 LU apart. max_short_term_lufs is the loudest 3 s and max_momentary_lufs the loudest 400 ms, which a master is held to beside integrated_lufs. They are the app's analyzer run over the saved audio, so they are what its window shows while the song plays. A figure is null under 3 s of audio, or 400 ms for the momentary; the range of a section takes a little over 3 s."),
    ("hits", "hits, of each track, says how hard its hits land. A hit is what the song schedules on the track, a pad's trigger or a note, not an onset found in the audio, and hits that start within 50 ms of one another are one: a chord, a flam. Its punch is the peak of its first 30 ms over the RMS of the 200 ms after them, or of what there is before the next hit, in decibels. punch_db is the median over the track's hits at its stem, which is after the track's effects: about 10 for a kick with a body, 60, where it stops, for a click with nothing after it, about 3 for a held tone, and under 0 for a sound that swells or is ducked as it starts. punch_in_mix_db is the same frames read in the mix, with everything else that plays then: far under punch_db, the hit is there and something covers it. punch_in_group_db, of a grouped track, is the same at its group's stem, after the group's effects, which the track's own stem is before. count is the hits that made a sound. sections has the four for each section a hit starts in, and pads, on a track that plays more than one pad, for the hits each pad starts in, with whatever else the track plays then. A compressor's attack moves punch_db: a faster one takes the front off and lowers it, a slower one lets the front through and raises it. hits is null for a group, a return and a track of audio clips, where the song schedules nothing."),
    ("effects", "effects lists every compressor, limiter and clipper of the render, the master's under master and the rest under tracks by track, group or return, in the chain's order with a Synth patch's first. Each has path, where the device is in the song as daw effect and daw set take it; type; id if it has one; keyed_by, the track a compressor's sidechain names; and what it took off, as the engine measured while it rendered: max_gain_reduction_db, mean_gain_reduction_db and fraction_over_1db_reduction, the share of the time it took more than 1 dB, over the song and under sections in each section. So a limiter that works through the drop and rests in the verse reads as one, where the whole song's numbers say only that it took 6 dB somewhere. A bypassed device has bypass true and no numbers. A limiter reaches ahead by its look-ahead, so a peak just past a section's start shows in the max of the section before it. A clipper's numbers are of the samples it cut, each by its own level: its max is the most it took off one sample, and its fraction the share of samples it cut by more than 1 dB, so a clipper that takes 3 dB off a kick's first milliseconds reads a max of 3 and a fraction near 0. effects is null for a file that is not a render, and a render an earlier engine made has no sections in it: render the song again."),
    ("compare", "daw compare BEFORE AFTER has overlap.pairs: each pair either render's list names, over the bands it was named for, with before, after and delta, the fraction's change, keyed_before and keyed_after, and by section where the two renders line up. A cut in one of the two, a keyed compressor or a part moved off the other's hits shows as the fraction falling. The mix and each stem also have spectrum_db under actual_delta and loudness_matched_delta, the change in each third octave, and the change in tilt_db_per_octave; a section has the tilt's change alone. Each stem has resonances: every one either render lists, with before_db and after_db, its height in each, measured there whether or not that render lists it (listed_before, listed_after), and delta_db, the largest change first. A bell cut at a reported resonance shows as its delta_db falling by about the cut. translation has each loss with before, after and delta: mono's loss_db and band_loss_db and small_speaker's loss_lu and loss_db for the mix, the loss_db and loss_lu of each section where the two renders line up, and each stem both renders have, with its share_change_db, the stem whose loss changed most first. The mix and each section have the change in loudness_range_lu, max_short_term_lufs and max_momentary_lufs under actual_delta, and the two maxima under loudness_matched_delta: a gain moves them and leaves the range. Each track has hits, with count, punch_db, punch_in_mix_db and punch_in_group_db before and after, by section where the renders line up and by pad: a slower attack shows as punch_db rising, and a duck on the bass as the kick's punch_in_mix_db rising. effects has devices, each compressor, limiter and clipper both renders have, matched by its id, or by its place among its channel's devices of its type when it has none, with each reduction before and after, whole and by section, the largest change first; and added and removed, the paths of those only one render has."),
    ("reading", "Overlap is energy at close levels, not masking as an ear does it, and not a fault by itself: a kick and its click layered on purpose contest every hit. It does not say which of the two should give way, which is a choice of arrangement, an equalizer's cut, a keyed compressor or a level. A stem far under another in a band is not in the list, since it is covered and not contested: read each stem's band_dbfs for that. A resonance is a measurement too, and not a fault: a peak can be the character of the sound. A loss in translation is one as well: a sub that a phone cannot play may be meant, and width costs up to 3 dB in mono by its nature. So are punch and reduction: a kick that sits under a pad may be meant to, and how much a limiter takes is a choice. Say what was found before changing the mix."),
    ("limits", "The thresholds were chosen on generated audio and not with anyone listening. A grouped track is read before its group's effects and fader. Resonances wider than a q of about 4 are not found, since they are measured against the two octaves about them: read spectrum_db for a broad bump. A part whose partials stand apart, a melody in the middle octaves, lists its notes, with could_be_note true, and a resonance among them can be left out of the five. The small speaker's corners are round numbers and not measured from a phone, and mono's loss is read in the seven bands, not in third octaves. A hit inside an audio clip is not found, a punch's 30 and 200 ms were chosen without anyone listening, and punch_in_mix_db reads everything that plays at the hit, so it says most beside punch_db and beside other tracks'. No keys, notes or taste are judged. Each call reads and measures the audio again; a three-minute song of twelve stems takes most of a minute."),
];

const REFERENCE: &[(&str, &str)] = &[
    ("command", "daw reference add FILE --name NAME analyzes a song the person points to as what good sounds like, .m4a and .mp3 too, and keeps its measurements in the workspace library, library/references/NAME/; the file's path and hash are kept and its audio is not copied, so nothing of it leaves the Mac. daw reference list names the saved ones, daw reference show NAME prints one, daw reference remove NAME forgets one. daw compare RENDER --reference NAME then compares a render, or any audio file, with it: the whole of each, and section by section. Which song is a reference is the person's choice: add the one they name."),
    ("sections", "A reference's sections are measured from its beat map: each phrase from its start to the next, named bar-N for the bar it starts on, with at and length_beats in the reference's own beats, 0 on its first downbeat. --bpm, --downbeat and --meter on add correct the map as daw samples beats takes them. daw reference sections NAME '[{\"id\": \"verse\", \"at\": 32}, {\"id\": \"drop\", \"seconds\": \"1:02\"}]' names them by hand, each from its start, in beats or as seconds or m:ss, to the next one's start and the last to the end of the sound; it reads the person's file again, which must be where it was. --measured goes back to the phrases. A reference with no beat that can be found has no measured sections and is compared whole, or by sections given in seconds."),
    ("section", "Each section holds start_seconds and end_seconds, audio with what daw listen measures of it but the true peak, relative_lu, its integrated loudness minus the whole file's, and label: high, mid or low by where its loudness sits between the reference's quietest and loudest sections, in thirds at least 1 LU wide."),
    ("matching", "matching.sections says how the song's sections were paired with the reference's. id: the two share section IDs, and each shared ID is a pair; give the reference's sections the song's IDs to choose the pairs. loudness: no ID is shared, so each side's sections are put in order of integrated loudness and the song's loudest is compared with the reference's loudest, its quietest with the quietest and those between spread evenly. none: a side has no sections, and only whole is compared. unmatched_sections lists what was left out on each side."),
    ("fields", "Every delta is mix minus reference. whole and each entry of sections hold mix, reference and delta. integrated_lufs, crest_db, stereo_correlation, side_energy_fraction, tilt_db_per_octave and band_fraction are daw listen's; whole also has estimated_true_peak_dbtp, and a section relative_lu and the reference section's label. delta.band_fraction is the change in each band's share of the power."),
    ("band_db", "delta.band_db is the mix's tonal balance against the reference's: each band's level, mix minus reference, with the median of the seven differences taken out. A mix that is louder or quieter all over reads as 0 in every band; a mix whose sub alone is 6 dB up reads sub 6 and the rest 0, which is the gain an equalizer or a fader would take. It is null where a side holds under -70 dB of its power in the band."),
    ("spectrum_db", "whole.delta.spectrum_db is the same balance in 31 third octaves, listed as methods.third_octave_hz, with the median of their differences taken out: where band_db says the low mids are 3 dB up, it says whether that is a bump at 315 Hz or the octave from 250 to 500. It is of the whole files only, since a section's third octaves follow the notes it plays and a mix in another key differs band by band for that alone; read a single low band's difference with that in mind. delta.tilt_db_per_octave is the mix's tilt minus the reference's, whole and by section: above zero the mix is brighter. A reference added before third octaves were measured has neither: add it again with daw reference add FILE --name NAME --replace."),
    ("contour", "relative_lu is how far a section sits above or below its own file's loudness, so delta.relative_lu says whether the drop lifts as far over the song as the reference's does. contour.mix_span_lu and reference_span_lu are how far apart each side's quietest and loudest sections are."),
    ("observations", "observations are the differences past a threshold, in words, the largest first: 1 LU of loudness, 1 dB of true peak, 3 dB of a band, 0.5 dB an octave of tilt, 2 dB of crest, 5 points of side energy, 1.5 LU of a section's relative loudness and 2 LU of span. They say which way and by how much, over the whole mix and by section. Over the whole mix the balance is said in third octaves, each run of bands past 3 dB one way as one range with its mean and its largest band; by section it is said in the seven bands. They are measured, not judged: a mix can differ from its reference on purpose, so say what was found and let the person choose what to follow."),
    ("limits", "A reference has no stems, so tracks are not compared. Keys, notes and arrangement are not compared, and sections are compared whole, not bar by bar. The bands are daw listen's. The thresholds were not tuned on real songs. The report is written in the render's analysis folder, or beside a file that is not a render, as reference-NAME.json; no picture is made."),
];

const JOINS: &[(&str, &str)] = &[
    ("command", "daw joins RENDER [--limit SECONDS] checks a full render of an edit: each join between two parts of a song on a track, and the file's length. RENDER is the render's folder, its report or renders/latest.json."),
    ("join", "A join is two audio clips in a row on a track, or two hits of different pads, that play different parts of one sample, each for a beat or more, the second starting as the first ends. parts names them, as audio.N or the pad."),
    ("grid", "grid is from the sample's beat map. interval_error_ms is how far the beat slips across the join and should be under 1 ms. source_beats_skipped is how many beats of the song were removed and should be whole bars. enters_after_fade_in_ms below zero means the first beat starts inside the fade in. grid is null without a beat map: run daw samples beats on the sample."),
    ("measured", "measured asks the same of the track's stem: where the transients either side sit against session beats. Attacks differ by instrument, so up to about 3 ms can be a change of sound."),
    ("step", "step.ratio over 2 is a jump in the waveform where a part starts or stops: a possible click. A fade prevents it."),
    ("level", "level.change_db is the stem's level after the join against before it."),
    ("length", "length.seconds is the whole file. within_limit and over_by_seconds answer --limit. sound_ends_seconds is where the last sound ends, before the tail to the song's end."),
    ("flags", "flags say in words what to look at, and flagged lists the joins that have any. No flags means the measurements passed, not that the join was heard."),
    ("excerpts", "Each join's excerpt is a few seconds of the mix around it, in the render's joins folder, for the person to hear. Say where they are and what was measured."),
];

const EXPORT: &[(&str, &str)] = &[
    ("command", "daw export PROJECT [--to PATH] writes what is heard of the song's latest full render as PATH, rendering first if the song has changed. With no --to it is exports/TITLE.wav in the project, the session's title or the folder's name; a name alone, --to Edit.mp3, goes in exports/ too, and a path with a folder goes where it says. An existing file needs --replace."),
    ("heard", "The file is what plays: a muted or solo-muted track or group, and a deactivated clip, are not in the render it is cut from, though they hold the song's length. A range with nothing heard in it is refused."),
    ("range", "The whole song unless given. --start PLACE and --end PLACE, either or both, where a place is beats from the song's start (66, 16.5) or BAR:BEAT from 1 in the song's meter (17:1; the beat is the note the meter counts); --end is where the file stops, so 2:1 to 36:1 is bars 2 to 35. --bars 2-35 is whole bars, both included; --section ID is one section. The range is cut from the full render, so a reverb or a note from before its start sounds in it as it does in the song, and what rings past its end is cut there. It cannot pass the song's end. The result's range gives start and end as beats, BAR:BEAT and seconds."),
    ("format", ".wav and .aiff are 24-bit unless --bits 16 or 32 (float); .flac is 24 or 16. 16 bits are dithered by one step, triangular, the same each time. .m4a is AAC and .mp3 is MP3, with --bitrate in kb/s, at most 48000 Hz: a song above that is written at 44100 or 48000, the one its rate divides."),
    ("rate", "The song's sample rate unless --sample-rate HZ, which resamples the range by a polyphase filter before the level is measured and set. A peak resampling pushes past full scale is clipped in a 16- or 24-bit file and warned of; 32-bit float keeps it."),
    ("level", "By default the file is the render as it is. --gain DB, --peak DBTP, --lufs LUFS or --match SAMPLE apply one gain to the whole file, held under --ceiling, a sample peak of -0.1 dBFS unless given, measured over the range exported. The export does not limit: that is a master limiter in the song, which with true_peak: true holds the true peak at its ceiling_db, so that no gain is needed to leave room (daw describe effects)."),
    ("result", "level reports the policy, gain_db, held_back_db and the loudness, peak and true peak of the file and of the range as rendered. warnings say when the ceiling held a gain back, when a compressed file's true peak is above -1 dBTP, and when resampling clipped."),
    ("record", "PATH.json beside the file records its hash, format, sample rate, range, level and the render it came from, without local paths. --render DIR exports a render named outright, whole; it takes no range."),
    ("where", "Deliverables go in the project's exports folder, where a name alone puts them. renders is a cache."),
    ("app", "In the Mac app, File > Export Audio... (shift-cmd-R) opens a sheet over the song window that runs this same export: the name, the range as start and end bar, beat and sixteenth (what the selected clips sound over, an audio clip's lead included, when clips are selected, else the whole song; a place off the grid as a decimal sixteenth), the format (WAV, AIFF, FLAC, AAC, MP3), the sample rate, the bit depth or bitrate, the level and the ceiling. It writes into the project's exports folder, asking before replacing a file there; an Untitled project asks where. A banner shows the measurements and warnings. The song does not change."),
];

const SEPARATE: &[(&str, &str)] = &[
    ("command", "daw separate PROJECT SOURCE [--split vocals|stems|stems6] [--quality fast|best] [--model NAME] [--id PREFIX] [--tracks] takes a song apart on this Mac with an open-source model and writes each part into the project as a sample. SOURCE is a sample's ID in the song, an audio clip as tracks.T.audio.N, or a file by path, which is imported first as daw samples import does, .m4a and .mp3 decoded. --split vocals, the default, gives vocals and instrumental; stems gives drums, bass, vocals and other; stems6 adds guitar and piano. --quality picks the split's model, best unless given, and --model names one from daw separate models. The parts are samples named PREFIX-PART, PREFIX being the source's ID unless --id gives one. A song of four minutes takes from under a minute to four and a half (models); nothing else should be asked of the Mac meanwhile, and the song should not be playing."),
    ("parts", "Each part is 32-bit float WAV at 44.1 kHz under separated/ in the project, with the source's length to the frame, so a part placed where the source was plays in time with it and a beat map of the source is a beat map of each part. The reply lists each part with its sample_id, path, frames, peak_dbfs and integrated_lufs, and residual_db, the parts summed against the source in dB under it: a low residual, under -30, says the parts add up to the song; it does not say a part is clean, and a model whose instrumental is the song minus its vocals adds up by construction. These measure; nobody heard the parts. Place one and let the person listen, or say what was measured."),
    ("tracks", "The parts are placed only with --tracks: a track a part, PREFIX-PART, right after the source's track and in its group, each with an audio clip at the source clip's place with the clip's fields, and the source clip falls silent, its track muted when the clip is alone there or else its gain_db at -96, so the song plays the same until a part is changed. From a sample with no clip, each part plays whole from beat 0 and the song grows to the end of the bar it ends in. The samples and the tracks land as one edit, undone as one; undo takes them out of the song and leaves the files."),
    ("recipe", "separated/HASH-MODEL.separated.json, HASH the first twelve characters of the source file's sha256, holds the source, the split, the model with its author and license, the hashes of its weights, the runtime's versions and device, the parameters, the residual, the seconds and memory it took, each part's hash and measurements, and the date. The same source through the same model is found there and returned at once, with reused true and nothing run; a part changed or missing is made again."),
    ("models", "daw separate models [--split S] lists each model with its split, quality, parts, size in MB, author, license, SDR scores in dB (compare within a column), whether it is here and the command that gets it, and the runtime's state. vocals: fast is UVR-MDX-NET Inst HQ 4 (59 MB, MIT by UVR's README, which asks for credit), best Kimberley Jensen's Mel-Band RoFormer (913 MB, MIT), the better vocal by a wide margin and the slower by far; stems: fast htdemucs (84 MB), best htdemucs_ft (336 MB, a bag of four, about four times as slow); stems6: htdemucs_6s (55 MB), whose piano its README calls full of bleed. All by Alexandre Défossez under MIT but the first. On an M2 with 16 GB, four minutes of audio took 92 s through Inst HQ 4, 199 s through the RoFormer, 51 s through htdemucs, 269 s through htdemucs_ft and 81 s through htdemucs_6s, on the GPU. No weight is in the repository or rehosted by this project: the manifest names each file's address, size, hash, author and license."),
    ("setup", "daw separate setup makes the runtime once, a Python environment of about 1 GB (audio-separator, torch, onnxruntime) under ~/Library/Application Support/AAW/separation (or AAW_DATA_DIR), made by uv with an Apple silicon Python, and downloads the default models, 1.4 GB, and Beat This!, the 81 MB downbeat model daw samples beats runs, from where their authors put them, with Basic Pitch, the note model daw transcribe runs, whose weights come in its package from PyPI, and with mlx-whisper and Whisper large-v3-turbo (1.6 GB) and large-v3 (3.1 GB), the word models daw transcribe --words runs, each checked against the manifest's hash (a mirror is tried when an author's address fails, and only the same hash is kept; a file the Hugging Face cache already holds with that hash is linked instead); an environment made before the downbeat model, Basic Pitch or mlx-whisper is given their packages; --models NAME... picks models, --all takes every one, --runtime-only makes the environment alone. It says on stderr what it downloads and how large before it does. A command that needs the runtime or a model it lacks says what is missing, how large it is and the command that gets it, and downloads nothing by itself. Only the downloads leave the Mac; no audio does, and there is no service and no key."),
    ("rights", "Stems of a recording are copies of it: taking a song apart for practice, study or a private remix is what people use these models for, and publishing or selling the parts or a remix needs the rights to the song. The person answers for the audio they separate; the first reply says so once, and each recipe names its source."),
    ("limits", "An Apple silicon Mac on macOS 14 or later; torch ships nothing new enough for an Intel Mac. A 48 kHz source is resampled to 44.1 kHz once, by the runner, and its parts stay at 44.1 kHz, which the engine resamples as it plays; its residual is read at 44.1 kHz too. The model takes the GPU and every core while it runs. Lead from backing vocals, a drum kit by its pieces, reverb taken off a vocal and other community models, Separate in the app and a reference's stems are not built; daw separate models lists everything that is."),
];

fn texts(items: &[(&str, &str)]) -> Json {
    Json::Object(items.iter().map(|(k, v)| (k.to_string(), json!(v))).collect())
}

/// The models a schema refers to, directly or through those.
fn references(schema: &Json, node: &Json, found: &mut BTreeSet<String>) {
    match node {
        Json::Object(map) => {
            let name = map.get("$ref").and_then(Json::as_str).and_then(|r| r.strip_prefix("#/$defs/"));
            if let Some(name) = name.filter(|n| found.insert(n.to_string())) {
                references(schema, &schema["$defs"][name], found);
            }
            map.values().for_each(|v| references(schema, v, found));
        }
        Json::Array(items) => items.iter().for_each(|v| references(schema, v, found)),
        _ => {}
    }
}

/// One model's schema on its own, with the models it refers to under `$defs`.
pub fn model(name: &str) -> Json {
    standalone(&SCHEMA["$defs"][name])
}

/// A node of the schema on its own, with the models it refers to under `$defs`.
fn standalone(own: &Json) -> Json {
    if let Some(name) = ref_name(own) {
        return model(name);
    }
    let schema = &*SCHEMA;
    let mut needed = BTreeSet::new();
    references(schema, own, &mut needed);
    let mut out = Map::new();
    if !needed.is_empty() {
        let defs: Map<String, Json> = needed.iter().map(|n| (n.clone(), schema["$defs"][n].clone())).collect();
        out.insert("$defs".into(), Json::Object(defs));
    }
    out.extend(own.as_object().expect("a schema node is an object").clone());
    Json::Object(out)
}

/// The model of a MIDI effect kind, by name.
fn kind_model(kind: &str) -> &'static str {
    match kind {
        "arpeggiator" => "Arpeggiator",
        "chord" => "Chord",
        "scale" => "Scale",
        _ => "Velocity",
    }
}

fn title(kind: &str) -> String {
    let mut name = kind.to_string();
    name[..1].make_ascii_uppercase();
    name
}

/// Each part of the Synth's fields: label, unit, range, default, choices,
/// and whether a lane can move the field or a change swaps through a dip.
fn synth_fields() -> Json {
    use crate::describe::{Initial, Kind, SYNTH_PARTS};
    let initial = |i: Initial| match i {
        Initial::Number(x) => json!(x),
        Initial::Text(s) => json!(s),
        Initial::Flag(b) => json!(b),
        Initial::Required => json!("required"),
        Initial::Absent => Json::Null,
    };
    Json::Object(
        SYNTH_PARTS
            .iter()
            .map(|(part, fields)| {
                let rows: Vec<Json> = fields
                    .iter()
                    .map(|f| {
                        let mut row = Map::new();
                        row.insert("name".into(), json!(f.name));
                        row.insert("label".into(), json!(f.label));
                        row.insert(
                            "kind".into(),
                            json!(match f.kind {
                                Kind::Number => "number",
                                Kind::Integer => "integer",
                                Kind::Choice => "choice",
                                Kind::Flag => "flag",
                                Kind::Beats => "beats",
                                Kind::Track => "track",
                            }),
                        );
                        if !f.unit.is_empty() {
                            row.insert("unit".into(), json!(f.unit));
                        }
                        if f.choices.is_empty() && matches!(f.kind, Kind::Number | Kind::Integer | Kind::Beats) {
                            row.insert("min".into(), json!(f.min));
                            row.insert("max".into(), json!(f.max));
                        }
                        if !f.choices.is_empty() {
                            row.insert("choices".into(), json!(f.choices));
                        }
                        row.insert("default".into(), initial(f.default));
                        if f.default == Initial::Absent {
                            row.insert("absent".into(), json!(if f.name == "phase" { "random" } else { "off" }));
                        }
                        row.insert("automatable".into(), json!(f.kind == Kind::Number && !f.structural));
                        row.insert("structural".into(), json!(f.structural));
                        Json::Object(row)
                    })
                    .collect();
                (part.to_string(), Json::Array(rows))
            })
            .chain(std::iter::once((
                "macros".to_string(),
                json!([{"name": "NAME", "label": "a macro", "kind": "number", "min": 0, "max": 100, "default": 0, "automatable": true, "structural": false}]),
            )))
            .collect(),
    )
}

/// The Synth's automatable fields by part, with their interpolation domains.
fn synth_automatable() -> Json {
    use crate::describe::{Kind, SYNTH_PARTS};
    Json::Object(
        SYNTH_PARTS
            .iter()
            .map(|(part, fields)| {
                let own: Vec<(&str, Domain)> = fields
                    .iter()
                    .filter(|f| f.kind == Kind::Number && !f.structural)
                    .map(|f| (f.name, if f.log { Domain::Log } else { Domain::Linear }))
                    .collect();
                (part.to_string(), domains(&own))
            })
            .chain(std::iter::once(("macros".to_string(), json!({"NAME": "linear"}))))
            .collect(),
    )
}

fn domains(params: &[(&str, Domain)]) -> Json {
    let name = |d: &Domain| if *d == Domain::Log { "log" } else { "linear" };
    Json::Object(params.iter().map(|(field, d)| (field.to_string(), json!(name(d)))).collect())
}

/// The schema of the whole song.
pub fn schema() -> &'static Json {
    &SCHEMA
}

/// What each topic is about, as `daw describe` lists them.
const ABOUT: &[(&str, &str)] = &[
    ("start", "The commands that make a first song, from init to listen. Read this first."),
    ("recipes", "The commands for a job, in order, with what each reply says: a drum bus, a phrase and its variation, a mix pass, the person's markers answered, an edit of a finished song. Each is run by a test as written."),
    ("batch", "daw batch: every op a batch file takes, the command it is the same as and what each key takes."),
    ("project", "The song: session, samples, tracks, groups, returns, sections and the person's markers; editing, rendering and playback."),
    ("sampler", "Pads and samples: pitch, gate, choke, stretch, the app's Sampler and the Drum Rack."),
    ("synth", "The Synth: oscillators, filter, envelopes, LFOs, the modulation matrix, macros, patches and recipes."),
    ("midi", "MIDI tracks: note clips, notes, instruments, drum maps and MIDI files."),
    ("effects", "Insert effects and what each takes, sends, returns, groups and racks."),
    ("plugins", "The device spec, version 1: a device of the person's own as a folder, its manifest and fields, the code of an effect, an instrument and a MIDI effect offline in Python and in real time as WebAssembly, the ABI, and how one is shared and installed."),
    ("automation", "Lanes and points: what a lane can move and how values move between points."),
    ("tempo", "The song's tempo: one for the whole song, or steps on the master's tempo lane, what follows them and daw tempo."),
    ("edit", "Editing a finished song from audio clips: cuts, joins, crossfades, speed; and ranges of beats across the tracks: copy, insert, delete, clear, a section with what is under it."),
    ("check", "daw check: warnings about the song, each with a code: stacked clips, notes struck twice, crowded low registers."),
    ("samples", "daw samples search, analyze and like: the library's sounds found by name and by what they measure as, brightness, low end, attack, decay, noisiness, loudness and punch, with a word for each, their key, a loop's chords and swing, and the samples nearest a chosen one; daw key, a song's key and the transpose that puts a sample in it."),
    ("beats", "daw samples beats: a song's tempo, beats, downbeats, phrases and swing; daw samples chords, its key and chords; daw samples hits, its hits in a band, a kick's or a snare's, by bar and beat; daw samples form, its sections, which bars are the same music, the key changes and checks of the meter and the bars; daw samples sound, how it and each of its parts sound: tone as an eq, width by section, pumping with the kick, reverb and delay tails, and dynamics; daw samples study, every one of these at once in one analysis file with each one's confidence; daw transcribe, the notes a part plays, with --drums its kicks, snares, hats and grooves, and with --words the words a voice sings by bar."),
    ("joins", "daw joins: checking a render's joins and length."),
    ("export", "daw export: what is heard of the song, whole or a range, as a named WAV, AIFF, FLAC, AAC or MP3 file at a stated rate, depth and level, in exports/."),
    ("listen", "daw listen and daw compare: a render measured, whole, by section and by stem, in third octaves, with each stem's resonances, where two stems overlap, what the mix loses in mono and on a small speaker, how hard each track's hits land and what each compressor, limiter and clipper took off; and daw look, a stretch of it as a picture."),
    ("reference", "daw reference and daw compare --reference: a song kept as what good sounds like, and a mix measured against it section by section."),
    ("separate", "daw separate: a song taken apart on this Mac into vocals and instrumental, or drums, bass, vocals and the rest, each a sample in the project; the models, their licenses and the runtime."),
    ("generate", "daw generate: a sound, a loop or a song from a description or a composition plan, made by ElevenLabs at the person's own key and imported into the project as a sample, a song with its beat map; the key, the costs, the agent's daily budget and the terms."),
];

/// The topic that describes each model, for a field list that meets a
/// model another topic lists.
fn home(model: &str) -> &'static str {
    match model {
        "Pad" | "Sample" => "sampler",
        "Input" | "Frozen" => "project",
        "AudioClip" => "edit",
        "MidiTrack" | "NoteClip" | "Note" | "Instrument" | "Sampler" | "NoteMap" | "Arpeggiator" | "Chord" | "Scale" | "Velocity" => "midi",
        "Synth" | "Oscillator" | "SynthFilter" | "SynthEnvelope" | "Lfo" | "Modulation" => "synth",
        "Lane" | "Point" => "automation",
        "Send" | "Group" | "Return" | "EqBand" => "effects",
        m if EFFECT_TYPES.iter().any(|k| title(k) == m) => "effects",
        _ => "project",
    }
}

fn ref_name(node: &Json) -> Option<&str> {
    node.get("$ref")?.as_str()?.strip_prefix("#/$defs/")
}

/// A number's range in a few characters: `-96..24`, `>0..2`, `>=1`.
fn range(node: &Json) -> String {
    let low = match (node.get("minimum"), node.get("exclusiveMinimum")) {
        (Some(m), _) => Some(m.to_string()),
        (None, Some(m)) => Some(format!(">{m}")),
        _ => None,
    };
    let high = node.get("maximum").or_else(|| node.get("exclusiveMaximum")).map(Json::to_string);
    match (low, high) {
        (Some(l), Some(h)) => format!(" {l}..{h}"),
        (Some(l), None) if l.starts_with('>') => format!(" {l}"),
        (Some(l), None) => format!(" >={l}"),
        (None, Some(h)) => format!(" <={h}"),
        (None, None) => String::new(),
    }
}

/// What a value of a field may be, in a few words.
fn kind(node: &Json) -> String {
    if let Some(model) = ref_name(node) {
        return format!("{model} (daw describe {})", home(model));
    }
    if let Some(d) = node.get("discriminator") {
        let midi = d["mapping"].as_object().is_some_and(|m| m.contains_key("arpeggiator"));
        return if midi { "MIDI effect: arpeggiator, chord, scale or velocity (daw describe midi)".into() } else { "effect (daw describe effects)".into() };
    }
    if let Some(alternatives) = node.get("anyOf").and_then(Json::as_array) {
        let null = alternatives.iter().any(|a| a["type"] == "null");
        let rest: Vec<&Json> = alternatives.iter().filter(|a| a["type"] != "null").collect();
        let types: Vec<&str> = rest.iter().filter_map(|a| a["type"].as_str()).collect();
        let mut text = if types == ["integer", "number", "string"] && rest.len() == 3 {
            // A position or length: a number, or a fraction such as "1/3".
            "beats".to_string()
        } else {
            rest.iter().map(|a| kind(a)).collect::<Vec<_>>().join(" or ")
        };
        if null {
            text.push_str(" or null");
        }
        return text;
    }
    if let Some(choices) = node.get("enum").and_then(Json::as_array) {
        return choices.iter().map(plain).collect::<Vec<_>>().join("|");
    }
    if let Some(only) = node.get("const") {
        return plain(only);
    }
    match node["type"].as_str() {
        Some(t @ ("number" | "integer")) => format!("{t}{}", range(node)),
        Some("boolean") => "true|false".into(),
        Some("string") => match node["pattern"].as_str() {
            Some(p) if p == crate::schema::ID => "id".into(),
            Some(p) if p == crate::meter::PATTERN => "N/D such as 4/4, 3/4 or 6/8".into(),
            Some(_) => "sha256".into(),
            None => "text".into(),
        },
        Some("array") => {
            let mut text = format!("list of {}", kind(&node["items"]));
            if let Some(n) = node.get("maxItems") {
                text.push_str(&format!(", at most {n}"));
            }
            text
        }
        Some("object") => format!("map of names to {}", kind(&node["additionalProperties"])),
        _ => "any".into(),
    }
}

/// A JSON value as text: a string without its quotes.
fn plain(v: &Json) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

/// One field on one line: what it may be, its default, and whether it is
/// required. `null` defaults are said, since null usually means "off".
pub fn field_line(node: &Json, required: bool) -> String {
    let mut line = kind(node);
    if let Some(d) = node.get("default") {
        line.push_str(&format!(", default {}", plain(d)));
    }
    if required {
        line.push_str(", required");
    }
    line
}

/// A model's own fields, each with its line, in the schema's order.
pub fn model_fields(model: &str) -> Vec<(String, String)> {
    let own = &SCHEMA["$defs"][model];
    let required = |name: &str| own["required"].as_array().is_some_and(|r| r.iter().any(|x| x == name));
    own["properties"]
        .as_object()
        .map(|props| props.iter().map(|(name, node)| (name.clone(), field_line(node, required(name)))).collect())
        .unwrap_or_default()
}

/// The fields of a topic's models by their path in the song, each on one
/// line. Models the topic describes are listed field by field; any other
/// is named with the topic that describes it.
struct Listing<'a> {
    expand: &'a [&'a str],
    lines: Map<String, Json>,
    open: Vec<String>,
}

impl Listing<'_> {
    fn model(&mut self, prefix: &str, model: &Json) {
        let required = |name: &str| model["required"].as_array().is_some_and(|r| r.iter().any(|x| x == name));
        for (name, node) in model["properties"].as_object().into_iter().flatten() {
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}.{name}") };
            self.field(&path, node, required(name));
        }
    }

    /// The models a node refers to, and whether it may be null.
    fn refs(node: &Json) -> (Vec<&str>, bool) {
        if let Some(model) = ref_name(node) {
            return (vec![model], false);
        }
        let alternatives = node.get("anyOf").and_then(Json::as_array);
        let refs: Vec<&str> = alternatives.into_iter().flatten().filter_map(ref_name).collect();
        let null = alternatives.into_iter().flatten().any(|a| a["type"] == "null");
        (refs, null)
    }

    fn listed(&self, model: &str) -> bool {
        self.expand.contains(&model) && !self.open.iter().any(|m| m == model)
    }

    fn descend(&mut self, path: &str, model: &str) {
        self.open.push(model.to_string());
        self.model(path, &SCHEMA["$defs"][model]);
        self.open.pop();
    }

    fn line(&mut self, path: &str, text: String) {
        match self.lines.get_mut(path) {
            Some(Json::String(have)) => {
                have.push_str("; ");
                have.push_str(&text);
            }
            _ => {
                self.lines.insert(path.to_string(), json!(text));
            }
        }
    }

    fn field(&mut self, path: &str, node: &Json, required: bool) {
        let (refs, null) = Self::refs(node);
        if !refs.is_empty() {
            for model in refs {
                if self.listed(model) {
                    if null {
                        self.line(path, format!("null or the fields below, default {}", plain(&node["default"])));
                    }
                    self.descend(path, model);
                } else {
                    self.line(path, field_line(node, required));
                }
            }
            return;
        }
        let items = &node["items"];
        let (item_refs, _) = Self::refs(items);
        if node["type"] == "array" && !item_refs.is_empty() {
            let each = format!("{path}[]");
            for model in item_refs {
                if self.listed(model) {
                    self.descend(&each, model);
                } else {
                    self.line(&each, kind(&json!({"$ref": format!("#/$defs/{model}")})));
                }
            }
            return;
        }
        if let Some(model) = node.get("additionalProperties").and_then(ref_name) {
            if self.listed(model) {
                self.descend(&format!("{path}.ID"), model);
                return;
            }
        }
        self.line(path, field_line(node, required));
    }
}

/// The field lines of a topic: each root model at its path in the song,
/// listing the `expand` models field by field.
fn listing(roots: &[(String, String)], expand: &[String]) -> Json {
    let expand: Vec<&str> = expand.iter().map(String::as_str).collect();
    let mut listing = Listing {
        expand: &expand,
        lines: Map::new(),
        open: Vec::new(),
    };
    for (path, model) in roots {
        if model == "Project" {
            listing.model(path, &SCHEMA);
        } else {
            listing.descend(path, model);
        }
    }
    Json::Object(listing.lines)
}

/// The models a topic lists: each root model at its path in the song, and
/// the models listed field by field. None for a topic of commands alone.
fn layout(topic: &str) -> Option<(Vec<(String, String)>, Vec<String>)> {
    let owned = |items: &[(&str, &str)]| items.iter().map(|(p, m)| (p.to_string(), m.to_string())).collect::<Vec<_>>();
    let names = |items: &[&str]| items.iter().map(|m| m.to_string()).collect::<Vec<_>>();
    Some(match topic {
        "project" => (
            owned(&[("", "Project")]),
            names(&["Session", "Sample", "Track", "Input", "Frozen", "Section", "Marker", "Master", "Group", "Return", "Send"]),
        ),
        "sampler" => (
            owned(&[("samples.ID", "Sample"), ("tracks[].instrument.sampler.pads.ID", "Pad")]),
            names(&["Sample", "Pad"]),
        ),
        // By their paths in the patch, as daw synth set, lanes and the matrix
        // take them; the patch is tracks.T.instrument.synth.
        "synth" => (owned(&[("", "Synth")]), names(&["Synth", "Oscillator", "SynthFilter", "SynthEnvelope", "Lfo", "Modulation"])),
        "midi" => {
            let mut roots = owned(&[("tracks[]", "MidiTrack")]);
            roots.extend(MIDI_EFFECT_TYPES.iter().map(|k| (k.to_string(), kind_model(k).to_string())));
            (roots, names(&["MidiTrack", "NoteClip", "Note", "Instrument", "Sampler", "NoteMap", "Arpeggiator", "Chord", "Scale", "Velocity"]))
        }
        "effects" => {
            let mut roots: Vec<(String, String)> = EFFECT_TYPES.iter().map(|k| (k.to_string(), title(k))).collect();
            roots.extend(owned(&[("tracks[].sends[]", "Send"), ("groups[]", "Group"), ("returns[]", "Return")]));
            let mut expand: Vec<String> = EFFECT_TYPES.iter().map(|k| title(k)).collect();
            expand.extend(names(&["EqBand", "Send", "Group", "Return"]));
            (roots, expand)
        }
        "automation" => (owned(&[("tracks[].automation[]", "Lane")]), names(&["Lane", "Point"])),
        "edit" => (owned(&[("tracks[].audio[]", "AudioClip")]), names(&["AudioClip"])),
        _ => return None,
    })
}

/// The fields of a topic, or None for a topic of commands alone.
fn fields(topic: &str) -> Option<Json> {
    layout(topic).map(|(roots, expand)| listing(&roots, &expand))
}

/// The device spec, version 1: what a device of the person's own is
/// written to, by the agent or anyone.
const PLUGINS: &[(&str, &str)] = &[
    ("spec", "The device spec, version 1: how a device of the person's own is written so that AAW plays it in a chain, as a MIDI track's instrument or among its MIDI effects, from the panel and from daw alike. A device is a folder (folder) with a manifest (manifest, fields) and its code, offline in Python (offline, instrument, midi) or in real time as WebAssembly (realtime, abi, build), built from Rust or FAUST (faust). This topic is the whole contract: a device written to it plays in this AAW and every later one (versions), and is shared as its folder zipped (sharing, trust). daw plugin new NAME scaffolds one that works, to edit, and daw describe plugins --schema prints the manifest's JSON Schema."),
    ("folder", "A device is a folder named by its slug, lowercase letters, digits and dashes (tilt-eq), the name the song uses. It holds device.yaml, the manifest; its entry, the code; a real-time device's source; and any file its code reads, such as a table or an impulse response: an offline device reads them beside its own file (Path(__file__).parent) and may import a module beside it, and a real-time one carries what it needs inside its module. Hidden files and __pycache__ are not part of it; every other file is part of its code, so a change to any is a change of the device, heard within a second by a host playing it and made again where something was made with it. It is installed under a project's devices/, for that song alone, or the workspace's (~/Music/AAW/devices/, or devices/ under AAW_WORKSPACE), and a project's shadows the workspace's of the same slug."),
    ("manifest", "device.yaml is a YAML mapping of these keys and no others, each listed under manifest: format, required; kind, effect unless said; name, required; description; version; author; license; run, offline unless said; entry; source; fields. A key it does not know, a value of the wrong kind, a folder that is not a slug, or an entry that is not there (a real-time device whose source is there is read, so that it can be built) is refused in words that name the part, by daw plugin check and wherever the device is read."),
    ("fields", "fields maps each field's name, lowercase letters, digits and underscores starting with a letter, to its spec, at most 64, in the order the real-time ABI hands them over. type is db, hz, percent, ms, beats or number, which take min, max and default, a scale (linear, or log, which hz is unless said and which needs a min above 0) and lane (whether a lane may move the field, true unless said; a MIDI effect's fields take none); switch, with a default of true or false; or choice, with two or more choices and a default among them. label is the name the panel shows and unit what it shows after a number. Offline, the code is given a number as a float, a switch as a bool and a choice as its word; in real time each as an f64, a switch 1 or 0 and a choice the index of its word. The panel in the app is made from them: a bar for each number with its range and unit, a menu for a choice, a switch, and a diamond where a lane may move it."),
    ("song", "An effect is {type: device, name: SLUG, version: V, fields: {F: value}} with an id and a bypass in a track's, a group's, a return's or the master's effects, not in a rack or a Synth patch; a MIDI effect the same among a MIDI track's midi_effects; an instrument {device: {name: SLUG, version: V, fields: {F: value}}} as a MIDI track's instrument. daw effect add PROJECT OWNER --type SLUG [--F VALUE] puts an effect or a MIDI effect where its kind goes, and daw instrument set PROJECT TRACK SLUG an instrument, from the manifest's defaults with the installed version; daw set sets a field at effects.REF.fields.F, midi_effects.REF.fields.F or instrument.device.fields.F, and a lane moves one at effects.REF.fields.F or instrument.fields.F. The song checks the shape alone, so a song whose device is not installed loads and plays it dry, and daw check warns of it (device-missing); a host holds each value to the manifest after every edit and refuses one out of range, a choice it lacks or a field it has not, in words."),
    ("offline", "run: offline. The entry, device.py, is run by the host in the checkout's Python (AAW_PYTHON, or the .venv), with numpy and scipy, which are all a device may count on, whenever what it is given changes, off the audio thread and one device at a time. What it returns is cached under the project's .daw/devices/ by an identity of everything it was made from, the code's hash among it, and played in playback and in a render alike, bit for bit. An effect's identity holds only the channels its input is rendered from (the owner, the tracks and groups that feed it and those that key their sidechains), not the owner's fader, pan and sends, so an edit elsewhere runs nothing; which tracks and groups are muted or soloed counts wherever it is. A run that goes past five minutes, or AAW_DEVICE_TIMEOUT seconds, is stopped and is the device's error. Until it is made, while it fails and while it is bypassed, an effect passes its input through, an instrument is silent and a MIDI effect passes the notes as written; daw render and a freeze make it first and refuse on code that fails, so an export is never silently dry. What it raises is its error, which daw plugin status says. An effect's device.py defines process(audio, sample_rate, fields): audio a float64 array of (frames, channels), the device's input over the whole song as the chain before it makes it, before the owner's fader, frame N at the song's frame N, the master's the mix before the end fade; fields each name to its value, or where a lane moves the field a float64 array of (frames, 1), a value a frame, which broadcasts against audio. It returns an array of (frames, channels), (frames, 1) or (frames,), longer than its input for a tail."),
    ("instrument", "kind: instrument, a MIDI track's instrument, given the track's notes as they play after its MIDI effects; its effects are given its sound. Offline, device.py defines play(notes, frames, sample_rate, fields): notes a numpy structured array of start and end, in frames of the song, pitch and velocity (1 to 127), a row a note in the order they start; frames the song's length; fields as an effect's. It returns the sound over the whole song as process does, and sounds from the timeline only, not for the piano roll's previews. In real time the module also exports aaw_note (abi) and sounds for the previews too."),
    ("midi", "kind: midi, offline only, among a MIDI track's midi_effects before its instrument. device.py defines transform(notes, fields, tempo): notes a numpy structured array of start and end in beats from the song's start (float64), pitch and velocity, a row a note in the order they start, as the clips play them through the MIDI effects before it; fields each name to a float, a bool or a word; tempo in beats a minute. It returns the notes to play in any order, a structured array of those fields or rows of (start, end, pitch, velocity), each with a start at 0 or after, an end after it, a whole pitch 0 to 127 and a whole velocity 1 to 127, at most 200,000 notes, kept to 1/960 of a beat. The instrument and the MIDI effects after it play what it returned; a note played now passes through it, as through every MIDI effect."),
    ("realtime", "run: realtime. The entry, device.wasm, is a WebAssembly module meeting the ABI (abi), run by the engine on the audio thread through wasmtime, an instance to each place the device is, so a field, a lane and the transport are heard at once and a tail rings on after a stop. It is sandboxed: it imports nothing but the engine's math functions (abi), so it reaches no file, no network and no clock; its memory is at most 256 MB; and a call that traps, runs past its deadline of 150 to 200 ms or gives a sample that is not a number ends it, its input passing through delayed by its latency from then on, said as failed until its folder changes. The engine gives it at most 128 frames a call with the fields as they are at the first, a lane on a log field moving on a log scale, so the code glides what would click; it must not allocate, wait or take long in aaw_process, and makes what it needs in aaw_init. An instance replacing another of the same code after an edit takes its state. Any language that builds a module to the ABI may make one; daw plugin build compiles a source in Rust (build) or FAUST (faust)."),
    ("build", "daw plugin build SLUG compiles the manifest's source, Rust in one file with the standard library and no Cargo project, with rustc (AAW_RUSTC, else rustup's under ~/.cargo/bin, else the path's) as --edition 2024 --crate-type cdylib --target wasm32-unknown-unknown -C opt-level=3 -C panic=abort -C strip=symbols, then checks it; rustup target add wasm32-unknown-unknown adds the target once. daw plugin new NAME --realtime writes a device.rs whose Device is to edit, with the ABI's glue under a line that says to leave it, and builds it when it can. daw plugin check says stale when the source changed after the module was built."),
    ("faust", "source: device.dsp makes a real-time effect in FAUST, the language of signal processing, with its standard library (stdfaust.lib) imported as import(\"stdfaust.lib\"). daw plugin build SLUG runs the FAUST compiler (AAW_FAUST, else faust on the path: brew install faust, or faust.grame.fr) as -lang wasm -ftz 2 with the folder to import from, binds each control to the field its label names, the label in lowercase with every run of other characters an underscore (\"Cutoff Hz\" is cutoff_hz), wraps the module in the ABI and checks it. A slider or a number box is a number's field, or a choice's, which it is given as the index of its choice; a checkbox or a button is a switch's; a bargraph is the code's own and has none. Every control has a field and every field a control, each numeric field's range within its control's, or the build is refused in words with the line to add. process takes one channel or two and gives one or two: a mono process is compiled again as two of it side by side sharing their controls, one channel given the two's mean, one given out to both. The engine sets the controls every 128 frames, so smooth what would click (si.smoo). daw plugin new NAME --faust writes a device.dsp of the scaffold's gain, tone, warmth, mode and invert, and builds it when it can. An instrument's source is Rust, and FAUST has no latency to declare."),
    ("terminal", "daw plugin new NAME [--project P] [--realtime | --faust] [--instrument | --midi] scaffolds a working device, an effect of a gain, a tone and a warmth, an instrument of a wave, an envelope and a tone, or a MIDI effect that transposes and echoes; daw plugin check SLUG reads the manifest and runs the code once at the defaults, on noise, a chord or notes, and replies what came back, with a real-time one's latency and its load, the share of real time one instance takes; daw plugin list [WORDS] and daw plugin show SLUG read what is installed; daw plugin status PROJECT and daw status's custom_devices say what each device in a song is doing: ready, computing, waiting, failed or missing with the reason, or off when bypassed or on a frozen track. A host reads the song's device folders once a second, so a build, an edit of the code or an install is heard without an edit of the song. The group is plugin because daw audio-device is the Mac's audio devices."),
    ("sharing", "A device is shared as its folder zipped. daw plugin pack SLUG --to FILE.zip [--project P] [--replace] writes SLUG/ and the files under it that its code counts, the same bytes for the same folder, and replies the file, its size and sha256, the files and the code's hash, with a warning where the manifest names no author or no license. A real-time device is packed with its built device.wasm, so it plays where no compiler is, and is refused when it has none or its source changed after it was built. daw plugin install SOURCE [--project P] [--replace] installs a .zip a pack made, or the Finder's Compress of the folder, or a device's folder, into the workspace's devices/, or the project's with --project; with --project, SOURCE may be the slug of a workspace's device, copied so the song carries it and plays the same when the workspace's changes or the project goes to another Mac. What is installed has the code it was packed with, its hash the same, so what was made with it is still good. A device already there with the same code is left as it is (unchanged); with other code it is refused unless --replace, which replies the version and the code it replaced. A zip with a path outside its folder, a link, more than one folder, or more than 4096 files or 256 MB is refused. daw plugin remove SLUG [--project P] moves the workspace's device, or the project's own, to the Trash; a song that names it plays it dry, or plays the workspace's where the project's own was removed (now)."),
    ("trust", "Installing a device is running its author's code. An offline device's device.py runs as the person does, in this Mac's Python, whenever a song plays it, and may read and write their files; a real-time device's module runs in the engine's sandbox (realtime). daw plugin install says which as sandboxed and trust: read an offline device's code, or know its author, before a song plays it."),
    ("versions", "format: 1 in the manifest and aaw_abi returning 1 are this spec, and a device written to them plays the same in every later AAW. What a later spec adds that an AAW reading 1 would misread comes with a new format or a new ABI, and an AAW refuses a format or an ABI it does not read, naming the one it does, rather than play it wrongly; within ABI 1 an export is added only as an optional one, as aaw_latency is, aaw_note is asked of an instrument alone, and an import only as one the engine gives, as the math functions are. version is the device's own, the author's text: daw effect add and daw instrument set write the installed one into the song, and daw check warns when the one installed is another (device-version), as after an install with --replace; daw set PROJECT tracks.T.effects.REF.version '\"0.2\"' records the new one once it is heard to be right. A song keeps the device it was made with by having it in the project's devices/ (sharing)."),
    ("limits", "An offline device's change is heard when its run lands, a second or more on a long song, and a run is stopped at its time limit; while one runs, the song's other offline devices wait. Neither tier has a sidechain or reads the arrangement, and an offline effect has no latency. A device is not offered in a rack or a Synth patch, and has no drawing of its own beyond the panel its fields make. Rust and FAUST are built for the person, FAUST for an effect alone."),
];

/// Each key of the manifest, as the field lines of a song are.
const PLUGIN_MANIFEST: &[(&str, &str)] = &[
    ("format", "1, required"),
    ("kind", "effect|instrument|midi, default effect"),
    ("name", "text, required: the title the panel and the browser show"),
    ("description", "text, default empty"),
    ("version", "text, default 0: the device's own"),
    ("author", "text, default empty"),
    ("license", "text, default empty, such as MIT"),
    ("run", "offline|realtime, default offline; a MIDI effect's is offline"),
    ("entry", "a file in the folder, default device.py offline and device.wasm in real time"),
    ("source", "a .rs or a .dsp file in the folder, a real-time device's, which daw plugin build compiles to entry; a .dsp is FAUST, an effect's"),
    ("fields", "a mapping of names to fields, at most 64, in the order the ABI hands them over"),
    ("fields.F.type", "db|hz|percent|ms|beats|number|switch|choice, required"),
    ("fields.F.min", "number, required of a numeric type; above 0 on a log scale"),
    ("fields.F.max", "number above min, required of a numeric type"),
    ("fields.F.default", "required: a number from min to max, true|false for a switch, one of choices for a choice"),
    ("fields.F.scale", "linear|log, default linear, log for hz"),
    ("fields.F.lane", "true|false, default true: whether a lane may move a numeric field; a MIDI effect's take none"),
    ("fields.F.choices", "two or more words, required of a choice"),
    ("fields.F.label", "text, default the field's name in words"),
    ("fields.F.unit", "text, default dB, Hz, %, ms or beats by its type"),
];

/// The real-time ABI, version 1: what a module imports and exports.
const PLUGIN_ABI: &[(&str, &str)] = &[
    ("imports", "none but these math functions from env, single precision, which the engine gives: _acosf, _acoshf, _asinf, _asinhf, _atanf, _atanhf, _cosf, _coshf, _expf, _logf, _log10f, _roundf, _sinf, _sinhf, _tanf, _tanhf (f32) -> f32; _atan2f, _copysignf, _fmodf, _powf, _remainderf (f32, f32) -> f32; _isinff, _isnanf (f32) -> i32. A module that imports anything else is refused; FAUST's code calls them"),
    ("memory", "the module's memory, exported; at most 256 MB"),
    ("aaw_abi", "() -> i32: returns 1"),
    ("aaw_init", "(sample_rate: f64, tempo: f64): once, before any audio, where the device makes what it needs"),
    ("aaw_latency", "() -> i32, optional: the frames the device delays its input by, up to ten seconds, read after aaw_init; the chain compensates it"),
    ("aaw_fields", "() -> i32: the address of an f64 a field in the manifest's order, a number as itself, a switch 1 or 0, a choice its index, which the engine writes before each aaw_process"),
    ("aaw_left", "() -> i32: the address of 128 f32, the left channel, which the engine writes before aaw_process and reads after"),
    ("aaw_right", "() -> i32: the same of the right channel"),
    ("aaw_note", "(at: i32, key: i32, velocity: i32), required of an instrument: called before aaw_process for each note starting or ending within its frames, in order, at the frame among them, key the MIDI note, velocity 1 to 127 for a start and 0 for an end; the buffers then hold silence and it writes its sound there"),
    ("aaw_process", "(frames: i32, frame: i64, rolling: i32): processes frames, 1 to 128, in place; frame is the timeline frame of the first, and rolling is 0 while the transport stands still and a tail rings out"),
];

static DEVICE_MANIFEST: LazyLock<Json> =
    LazyLock::new(|| serde_json::from_str(include_str!("device_manifest.json")).expect("device_manifest.json is JSON"));

/// The JSON Schema of a device's manifest, `device.yaml`, format 1.
pub fn device_manifest_schema() -> &'static Json {
    &DEVICE_MANIFEST
}

const GENERATE: &[(&str, &str)] = &[
    ("command", "daw generate sound PROJECT \"TEXT\" [--seconds S | --bars N] [--loop] [--influence 0.3] [--id ID] [--estimate] asks ElevenLabs for a sound effect or a short musical loop from the description and imports what comes back into the project as the sample ID (the first words of TEXT unless given), with its recipe beside it, as one undoable edit labelled Generate ID. A sound is 0.5 to 30 seconds; with neither --seconds nor --bars the model picks a length, usually a few seconds. --loop asks for a sound with no audible start or end, made to repeat; --bars N sets the length from the song's tempo and meter, writes \"at T BPM\" into the text and records the tempo in the recipe, and a length past 30 seconds is refused before anything is sent. --influence, 0 to 1 and 0.3 by default, is how literally the text is followed. A whole song is daw generate music; its plan is daw generate plan."),
    ("music", "daw generate music PROJECT \"PROMPT\" [--seconds S] [--instrumental] [--id ID] [--estimate], or daw generate music PROJECT --plan FILE [--seed N], asks ElevenLabs for a song of 3 seconds to five minutes through /v1/music/detailed and imports it as the sample ID (the song's title as a slug unless given), labelled Generate ID, with the plan the service used, its title, genres and the stored song's song_id in the recipe. Give a prompt or a plan, not both: --seconds and --instrumental go with a prompt, --seed with a plan, whose chunks give the length. --model is music_v2_5 unless given (the newest; music_v2, or music_v1, whose plans have sections in place of chunks). Say in the prompt the tempo, the key, the instruments, the sections and the character; a prompt may name no artist, song or label. The song is stored on the service for regenerating a section later by its song_id, which is not built here yet."),
    ("plan", "daw generate plan \"PROMPT\" [--seconds S] [--model music_v2_5] [--out FILE] asks /v1/music/plan for a composition plan, at no cost and outside the budget, and needs the key and no project. A plan for the v2 models is {chunks: [...]}, at most 30, each either a chunk to generate, {text, duration_ms 3000 to 120000, positive_styles, negative_styles, context_adherence low|medium|high, conditioning_ref, condition_strength}, whose text starts with a [Section] name followed by lyric lines (at most 30, of at most 200 characters) and {directions} in braces, or a chunk of a stored song, {song_id, range: {start_ms, end_ms}}. The first chunk's styles set the song's genre and tone. The reply gives the plan, its seconds, its sections in order with where each starts, and a problem when daw generate music would refuse it as it is; --out writes the plan alone. Edit it, a section's length in bars at the song's tempo, its lyrics, its styles, then pass it with --plan: the plan is checked before anything is sent."),
    ("good_for", "What the library lacks: a riser or an impact for a drop, a texture under a breakdown, vinyl crackle, rain, a crowd, a foley hit, a drum loop in a style at the song's tempo (\"two-bar breakbeat, dusty, 92 BPM\" with --bars 2 --loop), brass stabs or a pad in a key; and a song to sample from, a passage, a progression or a texture longer than a loop, cut into audio clips on its bars and chopped, layered and rearranged. The models take musical prompts; say the tempo, the key, the instrument, the character and the recording quality rather than a genre name alone. It is a source of material and never the product: what comes back is sliced, placed, layered and mixed like any other sample, and a prompt that returns a finished song is not what this app is for."),
    ("result", "A sound's reply gives sample_id, path (samples/HASH_DATE-TIME-ID.wav), seconds, sample_rate (44100), channels, format, bpm and bars when --bars set them, recipe (samples/..generated.json), generated_file (the copy in the generated folder), request_id, cost_credits as the service said it, tier, origin and budget. A song's adds model_id, title, genres, is_explicit, song_id, sections (the plan's parts in order, each with its name, start_seconds, seconds and styles, and the bar nearest its start) and beat_map, measured by daw samples beats on the project's copy: tempo, meter, first_downbeat_seconds, downbeat_confidence, phrases and bars, every bar's start in seconds, bar N at bars[N-1]. Nothing is placed: daw pad add PROJECT TRACK PAD --sample ID plays it from a pad of a MIDI track's Drum Rack, daw audio add puts it on a track as an audio clip from a beat, a song's section cut with --source-start-seconds and --source-end-seconds on its bars and fitted to the song's tempo with --source-bpm and --stretch, and daw samples analyze measures it. The command measures and files; nobody heard it. Audition it for the person before building on it, or say it was not heard."),
    ("files", "The bytes as they came back go to the workspace's generated folder, ~/Music/AAW/library/generated/ (or library/generated under AAW_WORKSPACE), as DATE-TIME-ID.wav (PCM given a WAV header) or .mp3, with the recipe beside them as DATE-TIME-ID.generated.json; the folder is scanned into the sample library after each sound or song, so daw samples search and the browser find everything generated in later songs, analyzed like any other sample. The project gets a copy under samples/ named by its hash, an MP3 decoded to WAV by samples import, with the recipe copied beside it. The project then plays and renders with the network off; nothing is generated again at a render. Undo takes the sample out of the song; the files stay."),
    ("recipe", "ID.generated.json holds the service, the endpoint and the model, the prompt and the text sent, every parameter, the request_id, the credits it cost, the plan's tier when it was made, the length, rate and channels, the date and the origin that asked; a song's also the plan sent and the plan the service used, its title, description, genres and languages, and the song_id it is stored under. It records how the audio was made and cannot remake it: the same request returns different audio. daw generate list PROJECT reads the project's recipes, newest first, each with the sample that plays it; daw inspect does not show them."),
    ("key", "The person's own ElevenLabs key turns it on. daw keys set elevenlabs asks for it on the terminal without showing it (or reads the first line of a pipe) and keeps it in the macOS Keychain, service AAW, account elevenlabs; daw keys status says whether one is there and, from the service, the plan's tier, the credits used and allowed and when they reset; daw keys remove elevenlabs forgets it. No command prints the key, it is never a flag, an environment variable, a file or a line in an error, and a program other than daw that asks the Keychain for it gets a macOS prompt the person answers. In the Mac app the person enters it in Settings › ElevenLabs, which keeps it the same way, and makes sounds and songs in the browser's Generate as their own requests. Without a key, the command says so and sends nothing: tell the person, who enters one there or with daw keys set; do not look for the key elsewhere. Music needs a paid plan."),
    ("budget", "Each second costs credits and an agent can loop, so the agent's requests count against a daily budget of seconds of audio, sounds and songs alike: 120 unless the person set it with daw keys budget --agent-seconds N, 0 to require asking every time; a request from the person (--origin user, as the app sends it) does not count, and a plan costs nothing and is not counted. The length asked for is held before anything is sent: a sound's, or 30 seconds when the model picks it; a song's --seconds or its plan's length, or five minutes when the model picks it, so give a song a length. Requests at once each count what the others hold, and what was generated is counted after, nothing when nothing came back. When it is spent the command refuses with what was spent today and how the person raises it; tell the person and do not work around it. --estimate sends nothing and replies with the seconds, a sound's credits by the documented rate (40 a second) or a song's dollars by the API's price ($0.15 a minute), and what is left today. The service's own limits still apply: a key can be given a credit quota on the ElevenLabs side, which is the hard limit."),
    ("formats", "daw keys status reads the plan's tier and keeps it in generate.json in the data folder, which never holds the key. A sound is asked for as PCM at 44.1 kHz on Pro and above, MP3 at 192 kb/s on Creator and MP3 at 128 kb/s otherwise; a song as PCM at 48 kHz on Pro and above and MP3 at 48 kHz and 192 kb/s otherwise, the service's own default for its v2 models. A format the plan refuses is asked for again one format lower, once, and the tier is corrected. PCM has no header, so a song's channels are whichever makes it as long as the plan the service used; a note says when neither was near. A 429 is retried once after the wait the service gives; nothing else is retried, so a request is paid for at most once."),
    ("errors", "Each refusal says what happened and what to do: no key (enter one with daw keys set elevenlabs); 401, the key is wrong or expired; 402, no credits are left, and daw keys status says when they reset; 403, the plan does not include this or the key is limited and not allowed this endpoint; 429, too many requests, and how many the plan allows at once; bad_prompt or bad_composition_plan, the prompt or the plan named an artist, a song, a label or a song's lyrics, with the prompt or plan the service suggests, which is text to offer the person and never to send unasked; a plan that breaks a limit, which chunk and why, with nothing sent; the budget spent, with what was spent today; the service unreachable, with nothing spent. A sound or song generated and saved but not imported says where the file is."),
    ("terms", "From ElevenLabs's music terms as read on October 10, 2026: Starter and above may use what they generate commercially; releasing it to streaming services needs Creator; film, TV, radio and large games need an Enterprise licence; Free requires attribution; output keeps the terms of the plan in effect when it was made, which is why the recipe records the tier; a self-serve plan may not use it in a music library offered to others, so a generated sound or song is the person's own working material and goes in nothing packaged for other people. A prompt or a plan may not name an artist, a song or a label, or use a song's lyrics. The prompt, the plan and their parameters are what leaves the machine, and only after the person has entered a key; no audio and no project text is sent."),
    ("limits", "Sounds and loops through POST /v1/sound-generation, songs through /v1/music/detailed and plans through /v1/music/plan; regenerating one section of a stored song, a song continued from the person's audio, stems from the service and spoken or sung phrases are later lines in the backlog. A sound comes back mono at 44.1 kHz. A song is at most five minutes, though the reference allows ten, until a request shows more holds. The Keychain needs a Mac, and its key is sent to api.elevenlabs.io and nowhere else; a stand-in for tests is AAW_GENERATE_URL at a loopback address with the key in AAW_TEST_GENERATE_KEY, and any other address is refused. The budget's day turns at midnight UTC. Nothing here has been heard or costed against a real account yet: the costs and formats are as documented."),
];

/// `daw describe` with no topic: the topics, a line each, with each one's
/// parts and size. `batch`, which `daw` describes, has its line alone;
/// `index` gives the rest.
pub fn topics() -> Json {
    let listed = ABOUT.iter().map(|(topic, about)| {
        let mut entry = json!({"about": about});
        if let Some(described) = describe(topic) {
            merge(&mut entry, index(topic, &described));
        }
        (topic.to_string(), entry)
    });
    json!({
        "topics": Json::Object(listed.collect()),
        "usage": "daw describe TOPIC prints what the topic's fields mean and, for each field, its path, what it takes and its default; --schema prints the JSON Schema as well. daw describe TOPIC.PART prints one of the parts listed beside a topic, which is shorter than its bytes: effects.compressor the compressor's paragraph and fields, synth.filter.cutoff_hz one field's line. A command's --help lists the fields it takes.",
    })
}

/// What `daw describe TOPIC` prints: what the topic's fields mean and a line
/// for each field, or None for an unknown topic.
pub fn describe(topic: &str) -> Option<Json> {
    match topic {
        "start" => return crate::recipes::recipe("start"),
        "recipes" => return Some(crate::recipes::listing()),
        _ => {}
    }
    let mut full = describe_with_schema(topic)?;
    let full = full.as_object_mut().expect("a topic is an object");
    let mut out = Map::new();
    out.insert("semantics".into(), full.remove("semantics").expect("a topic has semantics"));
    if let Some(lines) = fields(topic) {
        out.insert("fields".into(), lines);
    }
    // What the schema cannot say: the matrix, what lanes can move, what
    // check's codes mean and the lines between a sample's words.
    for key in ["modulation", "automatable", "codes", "lines", "manifest", "abi"] {
        if let Some(v) = full.remove(key) {
            out.insert(key.into(), v);
        }
    }
    Some(Json::Object(out))
}

/// What `daw describe TOPIC --schema` prints: the JSON Schema of the topic's
/// models with what their fields mean, or None for an unknown topic.
pub fn describe_with_schema(topic: &str) -> Option<Json> {
    Some(match topic {
        "start" => return crate::recipes::recipe("start"),
        "recipes" => crate::recipes::listing(),
        "project" => json!({"schema": schema(), "semantics": texts(PROJECT)}),
        "sampler" => json!({
            "schema": {"pad": model("Pad"), "sample": model("Sample")},
            "semantics": texts(SAMPLER),
        }),
        "synth" => json!({
            "schema": {"synth": model("Synth")},
            "fields": synth_fields(),
            "modulation": {
                "sources": texts(crate::rules::MOD_SOURCES),
                "targets": texts(crate::rules::MOD_TARGETS),
            },
            "automatable": {
                "paths": "instrument.FIELD on the MIDI track, FIELD being a path in the patch: a field of the synth, oscillators.ID.FIELD, filter.FIELD, envelopes.ID.FIELD, lfos.ID.FIELD, macros.NAME or effects.REF.FIELD (effects.REF.bands.N.FIELD for an equalizer), with the effect fields of daw describe automation",
                "fields": synth_automatable(),
            },
            "wavetables": crate::schema::WAVETABLES,
            "semantics": texts(SYNTH),
        }),
        "midi" => json!({
            "schema": {
                "track": model("MidiTrack"), "clip": model("NoteClip"), "instrument": model("Instrument"),
                "midi_effects": Json::Object(MIDI_EFFECT_TYPES.iter().map(|k| (k.to_string(), model(kind_model(k)))).collect()),
            },
            "semantics": texts(MIDI),
        }),
        "effects" => json!({
            "schema": Json::Object(EFFECT_TYPES.iter().map(|k| (k.to_string(), model(&title(k)))).collect()),
            "routing": {"send": model("Send"), "group": model("Group"), "return": model("Return")},
            "semantics": texts(EFFECT),
        }),
        "automation" => json!({
            "schema": {"lane": model("Lane")},
            "automatable": {
                "channel": {"gain_db": "linear", "pan": "linear"},
                "effects": Json::Object(
                    EFFECT_TYPES
                        .iter()
                        .filter(|k| !effect_params(k).is_empty())
                        .map(|k| {
                            let mut fields = domains(effect_params(k));
                            // An equalizer's bands' fields, by the band's place.
                            if *k == "eq" {
                                let bands = band_params().iter().map(|(f, d)| (format!("bands.N.{f}"), *d)).collect::<Vec<_>>();
                                let bands: Vec<(&str, Domain)> = bands.iter().map(|(f, d)| (f.as_str(), *d)).collect();
                                fields.as_object_mut().expect("an object").extend(domains(&bands).as_object().expect("an object").clone());
                            }
                            (k.to_string(), fields)
                        })
                        .collect(),
                ),
            },
            "semantics": texts(AUTOMATION),
        }),
        "edit" => json!({"schema": {"audio_clip": model("AudioClip")}, "semantics": texts(EDIT)}),
        "check" => json!({"semantics": texts(CHECK), "codes": texts(crate::check::CODES)}),
        "samples" => {
            let said: Json = serde_json::from_str(include_str!("../../../../src/agent_daw/sample_words.json"))
                .expect("sample_words.json is JSON");
            json!({"semantics": texts(SAMPLES), "lines": said["lines"]})
        }
        "beats" => json!({"semantics": texts(BEATS)}),
        "joins" => json!({"semantics": texts(JOINS)}),
        "tempo" => json!({"semantics": texts(TEMPO)}),
        "export" => json!({"semantics": texts(EXPORT)}),
        "listen" => json!({"semantics": texts(LISTEN)}),
        "reference" => json!({"semantics": texts(REFERENCE)}),
        "separate" => json!({"semantics": texts(SEPARATE)}),
        "generate" => json!({"semantics": texts(GENERATE)}),
        "plugins" => json!({
            "schema": {"manifest": device_manifest_schema()},
            "manifest": texts(PLUGIN_MANIFEST),
            "abi": texts(PLUGIN_ABI),
            "semantics": texts(PLUGINS),
        }),
        _ => return None,
    })
}

/// A path or a part with its `[]` left out, as a part names it:
/// `tracks[].sends[].to` is `tracks.sends.to`.
fn plain_path(path: &str) -> String {
    path.replace("[]", "")
}

/// Whether a path is the part or within it: `compressor.attack_ms` is
/// within `compressor`, `compressor_x` is not.
fn within(path: &str, part: &str) -> bool {
    let (path, part) = (plain_path(path), plain_path(part));
    path.strip_prefix(&part).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The first word of a path, which names its part.
fn root(path: &str) -> String {
    plain_path(path).split('.').next().unwrap_or_default().to_string()
}

/// The keys of a described topic that list paths, a line each.
const LISTS: [&str; 2] = ["fields", "ops"];

/// A topic's parts, in the order it says them: its semantics entries, the
/// first word of each field (or each op of `batch`), and the lists it has
/// besides, such as the Synth's modulation.
pub fn parts(described: &Json) -> Vec<String> {
    let mut parts: Vec<String> = described["semantics"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect();
    for list in LISTS {
        parts.extend(described[list].as_object().into_iter().flatten().map(|(path, _)| root(path)));
    }
    let others = described.as_object().into_iter().flatten().map(|(k, _)| k);
    parts.extend(others.filter(|k| *k != "semantics" && !LISTS.contains(&k.as_str())).cloned());
    let mut seen = BTreeSet::new();
    parts.retain(|p| seen.insert(p.clone()));
    parts
}

/// What `daw describe` lists beside a topic: its parts and how many bytes
/// `daw describe TOPIC` prints. `start` is read whole and has no parts;
/// the parts of `recipes` are the recipes.
pub fn index(topic: &str, described: &Json) -> Json {
    let bytes = serde_json::to_string_pretty(described).map_or(0, |t| t.len() + 1);
    match topic {
        "start" => return json!({"bytes": bytes}),
        "recipes" => return json!({"parts": crate::recipes::names().join(", "), "bytes": bytes}),
        _ => {}
    }
    json!({"parts": parts(described).join(", "), "bytes": bytes})
}

fn merge(into: &mut Json, from: Json) {
    if let (Some(into), Json::Object(from)) = (into.as_object_mut(), from) {
        into.extend(from);
    }
}

/// One part of a described topic: the semantics entry its first word
/// names, the field lines (or `batch`'s ops) within it, and a list of the
/// topic's own by that name; with a schema, the part of it. A part that
/// names nothing is refused with the nearest and the topic's parts.
pub fn part(topic: &str, described: &Json, part: &str) -> Result<Json, String> {
    if topic == "start" {
        return Err("start has no parts: daw describe start prints it whole".into());
    }
    if topic == "recipes" {
        return recipe_part(part);
    }
    let first = root(part);
    let mut out = Map::new();
    if let Some(text) = described["semantics"].get(&first) {
        out.insert("semantics".into(), json!({first.clone(): text}));
    }
    for list in LISTS {
        let lines: Map<String, Json> = described[list]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(path, _)| within(path, part))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !lines.is_empty() {
            out.insert(list.into(), Json::Object(lines));
        }
    }
    let others = described.as_object().into_iter().flatten();
    for (key, value) in others.filter(|(k, _)| **k == first && !LISTS.contains(&k.as_str())) {
        out.insert(key.clone(), value.clone());
    }
    if out.is_empty() {
        let parts = parts(described);
        let names: Vec<&str> = parts.iter().map(String::as_str).collect();
        let near = crate::hint::nearest(&first, &names).map_or_else(String::new, |p| format!(" Did you mean `{topic}.{p}`?"));
        return Err(format!("`{part}` is not a part of {topic}.{near} Its parts: {}.", parts.join(", ")));
    }
    if let Some(schema) = described.get("schema") {
        // A schema keyed by the part's name, as the plugins' manifest is.
        let named = || schema.get(&first).filter(|_| first == plain_path(part)).cloned();
        if let Some(schema) = part_schema(topic, part).or_else(|| ops_schema(schema, part)).or_else(named) {
            out.insert("schema".into(), schema);
        }
    }
    Ok(Json::Object(out))
}

/// A recipe, read whole: `recipes.mix-pass`.
fn recipe_part(part: &str) -> Result<Json, String> {
    let names = crate::recipes::names();
    let (name, rest) = part.split_once('.').map_or((part, None), |(n, r)| (n, Some(r)));
    match crate::recipes::recipe(name) {
        Some(_) if rest.is_some() => Err(format!("A recipe is read whole: daw describe recipes.{name}")),
        Some(recipe) => Ok(recipe),
        None => {
            let near = crate::hint::nearest(name, &names).map_or_else(String::new, |p| format!(" Did you mean `recipes.{p}`?"));
            Err(format!("`{name}` is not a recipe.{near} The recipes: {}.", names.join(", ")))
        }
    }
}

/// What `daw describe TOPIC.PART` prints, with `--schema` the part of the
/// topic's schema as well, or an error naming the topic's parts.
pub fn describe_part(topic: &str, name: &str, with_schema: bool) -> Option<Result<Json, String>> {
    let mut described = describe(topic)?;
    if with_schema {
        let full = describe_with_schema(topic)?;
        // A list only the schema's form has, such as the Synth's wavetables,
        // is a part too; the Synth's fields by part are not.
        for (key, value) in full.as_object().into_iter().flatten() {
            if described.get(key).is_none() && key != "fields" {
                described[key] = value.clone();
            }
        }
    }
    Some(part(topic, &described, name))
}

/// The schema of a part: each of the topic's root models within it, by its
/// path in the song, or the node the part names inside a root model.
fn part_schema(topic: &str, part: &str) -> Option<Json> {
    let (roots, _) = layout(topic)?;
    let mut out = Map::new();
    let wanted = plain_path(part);
    for (path, model) in &roots {
        let node = if model == "Project" { &*SCHEMA } else { &SCHEMA["$defs"][model.as_str()] };
        if !path.is_empty() && within(path, part) {
            out.insert(path.clone(), standalone(node));
            continue;
        }
        let at = plain_path(path);
        let rest = if at.is_empty() { Some(wanted.as_str()) } else { wanted.strip_prefix(&at).and_then(|r| r.strip_prefix('.')) };
        if let Some(found) = rest.and_then(|rest| rest.split('.').try_fold(node, step)) {
            out.insert(part.to_string(), standalone(found));
        }
    }
    (!out.is_empty()).then_some(Json::Object(out))
}

/// The node a word of a path names inside a schema node: a field, an
/// array's item's field, or with `ID` a mapping's value.
fn step<'a>(node: &'a Json, word: &str) -> Option<&'a Json> {
    if let Some(model) = ref_name(node) {
        return step(&SCHEMA["$defs"][model], word);
    }
    if let Some(alternatives) = node.get("anyOf").and_then(Json::as_array) {
        return alternatives.iter().find_map(|a| step(a, word));
    }
    if let Some(items) = node.get("items").filter(|i| i.is_object()) {
        return step(items, word);
    }
    if word == "ID" {
        if let Some(value) = node.get("additionalProperties").filter(|v| v.is_object()) {
            return Some(value);
        }
    }
    node.get("properties")?.get(word)
}

/// The part of `batch`'s schema: the ops within the part, with the
/// definitions they share.
fn ops_schema(schema: &Json, part: &str) -> Option<Json> {
    let alternatives = schema.get("oneOf")?.as_array()?;
    let kept: Vec<Json> = alternatives
        .iter()
        .filter(|a| a["properties"]["op"]["const"].as_str().is_some_and(|op| within(op, part)))
        .cloned()
        .collect();
    if kept.is_empty() {
        return None;
    }
    let mut out = schema.clone();
    out["oneOf"] = json!(kept);
    Some(out)
}
