# Rust engine

The Cargo workspace of the native build planned in
[docs/archive/Rust-Swift-Update.md](../docs/archive/Rust-Swift-Update.md): the song model, the
engine that plays and renders, the session host and the `daw` command. It
replaced the Python engine at that plan's cutover (M7). The Python package in
`src/agent_daw` keeps the sample library, sample analysis and perception, and
reads songs through `aaw-py`.

| Crate | Responsibility |
|---|---|
| `aaw-model` | Schema types (version 1, and 2 with MIDI tracks), validation, exact beats, canonical YAML, fingerprints, the event schedule and what each track plays, the schema `daw describe` prints, the warnings `daw check` gives |
| `aaw-dsp` | Resampler (a port of `scipy.signal.resample_poly`), automation envelopes, the twelve effects and the offline device of the person's own that plays its cache, an instrument of the person's own fed the track's notes as events, the analyzer's meter and the loudness it and `daw listen` read, the lag and polarity of two signals `daw align` reads (`align.rs`), wavetables and the Synth |
| `aaw-engine` | Song compilation, routing, latency alignment, mixing, the transport, offline and real-time drivers, input capture and taps for recording, waveform peaks |
| `aaw-host` | The session host: commands, handles, undo, change log, saving, external edits, socket, recording; a project as a folder, made, moved and copied; the person's own devices, their manifests read, their code run and cached |
| `aaw-cli` | The `daw` binary |
| `aaw-ffi` | What the Mac app calls, through UniFFI: a hosted song's arrangement, markers, devices, lanes, waveforms, changes and transport, its project's Save As…, Untitled projects, and the sample library |
| `aaw-py` | The model for Python, through PyO3: the `agent_daw.aaw_py` module, with the meter's loudness of saved audio |

## Build and test

Install Rust stable with [rustup](https://rustup.rs) and libsndfile (`brew install
libsndfile`; set `SNDFILE_LIB_DIR` to use another copy), then from this directory:

```sh
cargo test
cargo build --release   # target/release/daw
```

If the checkout lives in a synced folder, exclude `target/` from syncing. For
Dropbox: `mkdir -p target && xattr -w com.dropbox.ignored 1 target`, repeated
after `cargo clean`, which deletes the directory.

`aaw-py` is a Python extension module, so plain `cargo` commands leave it out
(the workspace's `default-members`). The Python package builds it for its own
interpreter with setuptools-rust: `uv sync`, and `uv run` after a change to the
model, as [pyproject.toml](../pyproject.toml) sets up. An Intel Python on Apple
silicon needs `rustup target add x86_64-apple-darwin`. To check it alone:
`PYO3_PYTHON="$PWD/../.venv/bin/python" cargo check -p aaw-py`.

`daw` is not on the PATH. Run it as `target/release/daw`, or as `uv run daw`,
which runs that binary (or the one `AAW_DAW` names). The Mac app's bundle holds
a copy, which the app's menu links onto the PATH
([apps/mac/README.md](../apps/mac/README.md)). A command's PROJECT is the
project's folder, the song file in it, or the project's `.aaw` beside the song,
which names it ([the `.aaw` project file](../docs/features/project-file.md));
one that does not read is refused as a bad argument with the song file to use
instead. It implements:

| Command | Does |
|---|---|
| `daw init DIRECTORY [--tempo T] [--time-signature N/D]` | Creates `DIRECTORY/song.yaml`, an empty song eight bars long until something is put in it, since the length is the song's content (D130, D163), in 4/4 unless a time signature such as `3/4` or `6/8` is given, and beside it `DIRECTORY.aaw`, the project file with a new ID, `SONG.md`, the song's notes with their four headings, and an `AGENTS.md` that imports them; a file of either name already there is kept. The reply's `notes` is the path of `SONG.md` ([what every session is given](../docs/features/agent-context.md)) and `file` the `.aaw` |
| `daw projects [--all]` | The projects a host has open, with each one's title, revision and whether its window is in front in the app; `--all` adds the projects the app knows that are not open |
| `daw move PROJECT NEW_FOLDER`, `daw copy PROJECT NEW_FOLDER` | Saves the project under another name: moves its folder, or copies it and leaves the original, and names the song after the folder; the `.aaw` is named for the new folder, keeping its ID in a move and given a new one in a copy. A running host carries on there; see below |
| `daw describe [start\|recipes\|batch\|project\|sampler\|synth\|midi\|effects\|automation\|edit\|check\|samples\|beats\|joins\|export\|listen\|reference\|separate\|generate][.PART] [--schema]` | The authoring contract: without a topic, the topics, each with its line, its parts and how many bytes it prints; with one, what its fields mean and a line for each field (its path, what it takes, its default), generated from the schema, with the Synth's modulation and what lanes can move; `start` is the commands from `init` to `listen` that make a first song, with a `batch` file; `recipes` lists the recipes, `start` first, and `recipes.NAME` prints one, its `given`, its `steps` and a `batch` file if it has one, each run as written by `tests/test_recipes.py`; `batch` is every op a batch file takes, the command it is the same as and what each key takes, made from the host's `Command` enum through its JSON Schema (schemars). `TOPIC.PART` prints one part: the semantics entry its first word names, the field lines within it (or `batch`'s ops) and a list of the topic's own by that name, `effects.compressor` the compressor alone, an unknown part refused with the nearest. `--schema` adds the topic's JSON Schema, or the part's, and with no topic prints the whole song's |
| `daw fmt PROJECT` | Rewrites the song in canonical form |
| `daw apply PROJECT PATCH --expect SHA [--label TEXT]` | Replaces fields from a JSON merge patch, unless the song changed since SHA; a label names the edit in the change log and for undo |
| `daw version save PROJECT NAME [--replace] [--render DIR] [--export FILE]`, `daw version list PROJECT`, `daw version restore PROJECT NAME` | Versions: the whole song kept under a name in the project's `versions/` folder, `NAME.yaml` and its record `NAME.json` (`aaw-host/src/versions.rs`). `save` keeps the song as it is, or with `--render` that render's song, with the exported file's name and hash; `list` gives them oldest first, each with whether the song is it now; `restore` is one undo step, the song as it was saved first as "Before NAME" unless it is a version already, and a frozen track whose file was frozen again since comes back unfrozen, a render's report giving the frozen files it played as `frozen_sha256`. `daw export --save-version` saves one with a bounce. See [versions](../docs/features/versions.md) |
| `daw samples ...`, `daw reference ...`, `daw listen`, `daw look`, `daw compare`, `daw check`, `daw timeline`, `daw joins`, `daw export`, `daw separate`, `daw transcribe` | Run in Python, with the same arguments and output: the sample library, with each sample measured for what it sounds like, a search sorted and filtered by that and the samples nearest a chosen one (`daw samples search --sort punch`, `daw samples like SAMPLE`; `daw describe samples`), the references a mix is compared with (`daw compare RENDER --reference NAME`), perception, with third octaves, each stem's resonances (`daw listen RENDER --section ID` for one section's) where two stems overlap (`daw listen RENDER --overlap A B` for one pair), what the mix loses in mono and on a small speaker (`--write-translation` for the two as files), and the loudness range, how hard each track's hits land and what each compressor, limiter and clipper took off by section (`daw describe listen`), `inspect` with measured root notes and the model's warnings, the timeline in beats and seconds, the checks of an edit's joins, a named deliverable from a render (with `--stems`, a WAV of each family from the hidden `daw families SONG --output DIR [--families A,B]`, which renders the song without its master chain and each family with the other tracks muted), and a song taken apart into its parts on this Mac (`daw separate PROJECT SOURCE`, `daw separate models`, `daw separate setup`; `daw describe separate`). The binary uses the checkout's `.venv/bin/python`, or `AAW_PYTHON` |
| `daw audio add\|move\|cut\|split\|trim\|crossfade` | Audio clips on a track: parts of a sample file placed on beats and moved to another beat or track, a range removed with the gap closed, and the fades of a join |
| `daw audio warp PROJECT CLIP --to-beats [--by bar\|beat] [--from-bar N]`, `--add BEAT [--seconds S]`, `--move BEAT --seconds S`, `--remove BEAT`, `--clear` | An audio clip's warp markers, seconds of its file pinned to its beats: `--to-beats` pins the downbeats or beats of its file's beat map, measured through Python, to the clip's bars (`aaw-cli/src/warp.rs`); the rest are the host's `audio.warp` (`aaw-host/src/warp.rs`). `aaw_model::warp::Warp` turns beats into seconds and back, and the engine plays a warped clip as a part a stretch, each with the `source_bpm` it plays at (`AudioClip::warp_parts`). See [warp markers](../docs/features/warp-markers.md) |
| `daw model PATH...` | Canonical YAML and fingerprints, or validation errors |
| `daw schedule PROJECT` | Every hit's start frame, track, pad and release frame |
| `daw render PROJECT [--output DIR] [--track T] [--section S]` | Mix, stems, snapshot and `report.json`, which `daw listen` and `daw compare` read, with each compressor's, limiter's and clipper's reduction over the song and in each section; `--track` takes a track, a group or a return |
| `daw align PROJECT A B [--section S] [--max-ms MS] [--dry-run]` | Two tracks of one source lined up (`aaw-cli/src/align.rs`): both rendered in memory as the song plays (`aaw_engine::offline::stems`), how far B trails A and its polarity measured (`aaw_dsp::align`, GCC-PHAT over windowed blocks), and, as one `batch`, the earlier held back by `delay_ms` and B flipped in a utility of id `align` at the head of each one's chain; what those hold now is counted, so a second run changes nothing; refused, nothing changed, when the offset's peak is under twice any other (`clarity`). See [time alignment](../docs/features/time-alignment.md) |
| `daw host PROJECT` | Runs a session host until interrupted or `daw close` |
| `daw play PROJECT [--from BEAT] [--seconds S] [--buffer FRAMES]` | Plays through the default output; see below |
| `daw play PROJECT --benchmark` | Times the playback path in buffer-sized blocks without a device, and a compile, a recompile, building a renderer and each track's waveform peaks |
| `daw stop`, `daw locate PROJECT BEAT`, `daw loop PROJECT START LENGTH`, `daw loop PROJECT off` | Transport of a running host |
| `daw inspect`, `daw get PROJECT [PATH]`, `daw status`, `daw changes PROJECT --since REV` | Reading: summary, part of the song, host state, change log |
| `daw map PROJECT [--per bar\|beat\|BARS] [--from BEAT] [--to BEAT] [--track T,...] [--lanes]` | The song as a grid of tracks by bars: a letter where a clip plays, the same letter for the same music, `#` where two clips of a track sound at once, `:` where a clip holds and nothing starts; the bars and sections above, a row a lane with `--lanes`, a legend of each letter and a line a track. `map` is the text as a list of lines and `clips` each letter's clips by reference. See [the arrangement map](../docs/features/arrangement-map.md) |
| `daw set PROJECT PATH VALUE`, `daw toggle`, `daw remove` | Any value by path, e.g. `tracks.drums.gain_db -4.5` |
| `daw track`, `return`, `clip`, `pad`, `effect`, `send`, `lane`, `lane point`, `section` | The command catalog of the rebuild plan; `--help` lists each group's verbs. `daw effect move EFFECT INDEX --to OWNER` moves an effect into a rack of its row, out of one, or onto another row's chain |
| `daw group add PROJECT ID [--tracks a,b] [--groups c,d] [--group P] [--gain-db G]`, `daw group remove\|rename`, `daw track move PROJECT T [INDEX] [--group G\|--no-group]`, `daw group move PROJECT G [INDEX] [--group P\|--no-group]`, `daw group color-tracks PROJECT G` | A group of tracks and groups, a bus between them and its own group or the master with effects, gain, pan, mute, solo and sends of its own: made of the tracks and groups named, whose tracks are moved together to where the first of them is; removed with what was in it going to its own group or the master; renamed with their `group` following. `daw track move` puts a track at INDEX among the tracks and, with `--group`, in that group or, with `--no-group`, on the master, in one edit checked once; with a group and no INDEX it goes after the group's last track, or, leaving a group, after the group it leaves. `daw group move` does the same for a group with every track under it, to any depth. `daw group color-tracks` gives every track under a group, to any depth, the color the group is drawn in, as one step. `daw set PROJECT tracks.T.group G` still puts a track already beside a group's tracks in it; `daw send set` takes a group as it takes a track. See [groups](../docs/features/groups.md) and [groups within groups](../docs/features/nested-groups.md) |
| `daw range copy PROJECT START LENGTH --to AT [--insert] [--track T]…`, `daw range insert PROJECT AT LENGTH`, `daw range delete PROJECT START LENGTH`, `daw range clear PROJECT START LENGTH`, `daw section duplicate PROJECT SECTION [--to AT] [--id ID]`, `daw section move\|remove PROJECT SECTION … --with-content` | A range of beats across every track, or the tracks named, a group naming every track under it and its own lanes: its note clips, audio clips, lanes and sections copied over what is at AT or into time opened for it, empty beats opened, beats removed with the gap closed and the clips that meet there made one again, or the range emptied; a clip across an edge is cut there, a looped clip's right half starting into its loop; a section with what is under it duplicated after itself, moved over what is at AT, or deleted. One undo step each; the reply lists what was made, split, moved and removed. See [editing a range of bars](../docs/features/bar-ranges.md) and `daw describe edit` |
| `daw tempo list PROJECT`, `daw tempo set PROJECT --at PLACE --bpm X`, `daw tempo remove PROJECT --at PLACE`, `daw tempo clear PROJECT`, `daw tempo follow PROJECT CLIP [--by bar\|segment\|beat] [--bar N] [--keep-time]` | The song's tempo: one, or steps on the master's `tempo` lane, PLACE a bar or `BAR:BEAT` from 1. `list` gives each step's beat, bar, seconds and BPM; `set` adds or changes a step, at bar 1 the opening tempo; `remove` takes one out; `clear` goes back to one tempo; `follow` writes the steps from an unstretched audio clip's beat map, measured through Python, so each of its downbeats is on a bar line, and moves the clip onto one (`tempo.follow` in `aaw-host/src/follow.rs`, the CLI's half in `aaw-cli/src/follow.rs`), with `--keep-time` moving the rest of the song to where it sounds. One undo step each; `aaw_model::TempoMap` is the map every reader of beats as time reads. See [tempo changes](../docs/features/tempo-changes.md) and [tempo follow](../docs/features/tempo-follow.md) |
| `daw marker list PROJECT`, `daw marker add PROJECT [AT] [--text TEXT] [--id ID]`, `daw marker move PROJECT MARKER AT`, `daw marker text PROJECT MARKER TEXT`, `daw marker remove PROJECT MARKER... \| --all` | Markers: the notes a person leaves at beats while listening, with M in the app. `list` reads them in time order, each with the bar it is in and the beat of that bar, the section over it, its text and the clips sounding there, a track each; `add` leaves one at AT, or without AT where a running host is playing; `move` and `text` change one and `remove` takes away those named or all. One undo step each. `daw map` has a row of them, and the range commands move them with their beats. See [listening markers](../docs/features/listening-markers.md) |
| `daw effect add PROJECT tracks.T --type arpeggiator\|chord\|scale\|velocity [--FIELD VALUE...]`, `daw effect remove\|move\|bypass PROJECT tracks.T.midi_effects.REF`, `daw set PROJECT tracks.T.midi_effects.REF.FIELD VALUE` | MIDI effects: devices before a MIDI track's instrument that change the notes as they play, applied in the schedule so playback, a render and a freeze play what they make while the clips keep the notes as written; an arpeggiator on the song's grid, a chord of six shifts, a scale and a velocity. See [MIDI effects](../docs/features/midi-effects.md) and `daw describe midi` |
| `daw track add PROJECT ID --type midi`, `daw clip add PROJECT TRACK --length-beats L`, `daw clip resize`, `daw clip trim --start\|--end`, `daw note add\|set\|move\|transpose\|quantize\|remove\|list`, `daw note on\|off PROJECT TRACK PITCH`, `daw instrument set\|remove\|map` | MIDI tracks: note clips that own their notes, the notes read with their names and song beats, and the instrument that plays them; a note held through the instrument now and let go, through a running host, recorded while the track is armed; `daw pad` edits a MIDI track's sampler. See `daw describe midi` |
| `daw clip loop PROJECT CLIP BEATS\|off [--length BEATS]` | A note clip or an audio clip looped: its first so many beats play again and again until its end, which `clip resize` or `audio trim --end` sets, the last repetition cut off; `off` plays it once again. The schedule unrolls the loop, each audio repetition a copy with the clip's fades at the wrap; a looped clip is split anywhere, the right half starting into its loop. See [looping clips](../docs/features/looping-clips.md) |
| `daw clip split PROJECT CLIP --at BEAT` | Two clips of one at a beat inside it that play as the one did, the later half new: a note clip with the note across the beat held to it on the left and the rest starting the right clip, which gets the next free ID; an audio clip as `audio split` splits it; a looped clip anywhere, the right half starting into its loop. ⌘E in the app does it to the selected clips at the start position |
| `daw clip join PROJECT CLIP CLIP...` | One clip of two or more clips of one track that plays what they played, the first kept with its ID and reference: note clips into one note clip from the first's start to the last's end, with every note that played where it played and a loop laid out as notes; audio clips (`tracks.T.audio.N`) only where they meet and are one music, the same file played on from where the one before leaves, as `audio split` left them; else refused with the reason |
| `daw clip color PROJECT CLIP... COLOR` | Clips colored with a named color, as the app draws them, or `none` to take their own away so they take their track's: note clips and audio clips, several as one step. A row's is `daw set PROJECT tracks.T.color COLOR`; `daw describe project` lists the colors |
| `daw clip deactivate\|activate PROJECT CLIP...` | Clips deactivated, `active: false`, where they are and silent, or activated again: note clips and audio clips (`tracks.T.audio.N`), several as one step, as 0 in the app |
| `daw synth add PROJECT TRACK [--patch NAME]`, `daw synth show PROJECT TRACK`, `daw synth set PROJECT TRACK PATH VALUE...`, `daw synth mod PROJECT TRACK SOURCE TARGET AMOUNT [--remove]`, `daw synth audition PROJECT TRACK [--notes C2,C3] [--velocity V] [--length-beats B] [--track-chain] [--output FILE] [--play]` | The Synth on a MIDI track: the plain saw or a patch attached, or a new MIDI track with it; the patch read; fields set by their paths in the patch as one undo step, a null removing a part, an oscillator's `unison`, `unison_detune_cents`, `unison_width_percent` and `table` among them; a matrix entry added, changed or removed; and notes rendered through the patch and its own effects to a WAV under `renders/auditions` with its peak, loudness and spectral centroid in the reply, and with `--play` also played now, one after another, through the running host (`note.preview`). The patch's effects are edited with `daw effect add\|remove\|move\|bypass` on `tracks.T.instrument.synth`. See `daw describe synth` |
| `daw patch list [WORDS]`, `daw patch show NAME`, `daw patch save PROJECT TRACK NAME [--description TEXT] [--tags a,b] [--replace]`, `daw patch load PROJECT TRACK NAME` | Patches: a Synth's sound as a YAML file, the twelve factory patches built into `daw` and the saved ones in the workspace library, `~/Music/AAW/library/patches/` or `library/patches/` under `AAW_WORKSPACE`, each named by the slug of its name; a track's synth saved there, over a saved name only with `--replace`, naming the song's patch after it; and a patch, by name or as a `.yaml` path, put in place of a MIDI track's whole synth in one undo step, the notes staying. See `daw describe synth` |
| `daw rack list [WORDS]`, `daw rack show NAME`, `daw rack save PROJECT OWNER NAME [--description TEXT] [--tags a,b] [--replace]`, `daw rack load PROJECT OWNER NAME [--index N] [--flat]`, `daw rack wrap PROJECT EFFECT... [--name N] [--id ID]`, `daw rack unwrap PROJECT RACK` | Effect racks: `rack` is an effect kind holding a chain of its own, run where it is, its effects addressed through it as `tracks.T.effects.RACK.effects.REF`, a chain owner for `effect add`, `rack load` and `rack save`; a saved rack is a chain as a YAML file in the workspace library, `~/Music/AAW/library/racks/` or `library/racks/` under `AAW_WORKSPACE`, each named by the slug of its name; a chain saved from `tracks.T`, `groups.G`, `returns.R`, `master`, `tracks.T.instrument.synth` or a rack of one, over a saved name only with `--replace`, the song unchanged and a rack in the chain laid out; and a saved rack, by name or as a `.yaml` path, added to a chain at `--index` or its end as one rack device named for it, or with `--flat` and into a rack or a patch laid in, an `id` the chain has numbered and a compressor's sidechain kept only where the song allows it, in one undo step; effects of one chain wrapped in a new rack and a rack laid out, the lanes on them following. `WORDS` match the name, a tag or an effect's kind. See [effect racks](../docs/features/effect-racks.md) and `daw describe effects` |
| `daw instrument rack list [WORDS]`, `daw instrument rack show NAME`, `daw instrument rack save PROJECT TRACK NAME [--description TEXT] [--tags a,b] [--replace]`, `daw instrument rack load PROJECT TRACK NAME` | Instrument racks: a MIDI track's instrument with its chain as a YAML file in `library/instruments/`, a Sampler's files by their place and hash; loaded as the instrument, its samples brought into the project where the song lacks them, and one rack first in the track's chain, in one undo step |
| `daw plugin list [--project P] [WORDS]`, `daw plugin show SLUG`, `daw plugin new NAME [--project P] [--realtime \| --faust] [--instrument \| --midi]`, `daw plugin build SLUG`, `daw plugin check SLUG`, `daw plugin status PROJECT`, `daw plugin pack SLUG --to FILE.zip [--replace]`, `daw plugin install SOURCE [--project P] [--replace]`, `daw plugin remove SLUG [--project P]`, `daw effect add PROJECT OWNER --type SLUG [--FIELD VALUE...]` | Plugins, devices of the person's own: a folder named by its slug under the workspace's `devices/` (`~/Music/AAW/devices/`, or under `AAW_WORKSPACE`) or a project's own, with `device.yaml`, the manifest of its fields, and its code: offline, `device.py`, whose `process(audio, sample_rate, fields)` makes its sound over numpy; in real time, `device.wasm`, a WebAssembly module meeting the device ABI, built by `build` from `device.rs` with rustc for `wasm32-unknown-unknown`, or from `device.dsp` with the FAUST compiler (`AAW_FAUST`, else `faust`), its controls bound to the fields by label and wrapped in the ABI; `new` scaffolds a working one (`--realtime` in Rust, `--faust` an effect in FAUST, built at once when it can be), `check` reads the manifest and runs the code once on noise, a real-time one's latency and load too, `list` and `show` read what is installed, a project's shadowing the workspace's, and `status` says what each device in a song is doing (`ready`, `computing`, `waiting`, `failed`, `missing`, `off`), from the running host or the caches on disk. In a song a device is `{type: device, name: SLUG, version, fields}`, added by its slug with its manifest's defaults under the fields given, its fields set as `effects.REF.fields.F` and a lane put on one the manifest allows, each held to the manifest in words; the host runs its code on the device's input when what feeds it changes and plays the cache, `daw render` and a freeze make the caches first and refuse on code that fails. `pack` zips a plugin's folder, the same bytes for the same folder, a real-time one only as built; `install` puts one from a zip, a folder, or with `--project` the workspace's of a slug, where it goes with the same code, replacing other code only with `--replace` and saying whether its code is sandboxed; `remove` moves one to the Trash. With `kind: midi` in its manifest a plugin is a MIDI effect (`--midi` scaffolds one): `daw effect add PROJECT tracks.T --type SLUG` puts it among a MIDI track's `midi_effects`, its `device.py`'s `transform(notes, fields, tempo)` is run on the notes it is given in beats, and what it returns is cached as `.json` and played by the schedule. `daw audio-device` is the Mac's audio devices. See [devices anyone builds](../docs/features/custom-devices.md) and `daw describe plugins`, the spec |
| `daw favorite list`, `daw favorite add KIND WHAT`, `daw favorite remove KIND WHAT` | Favorites: what the person keeps at hand, one file in the workspace library, `~/Music/AAW/library/favorites.yaml` or `library/favorites.yaml` under `AAW_WORKSPACE`, in the order added; `KIND` is `sample`, `patch`, `rack`, `instrument-rack` or `device`, and `WHAT` a sample's file, a patch's, a rack's or an instrument rack's name, or a device kind (`sampler`, `synth`, an effect kind, a MIDI effect kind); adding checks the library and names the thing as it has it, one already there stays where it is, listing says each with `missing` when the library no longer has it, and removing leaves the thing itself. The app's browser lists the same under Favorites, first. See [favorites](../docs/features/favorites.md) and `daw describe samples` |
| `daw generate sound PROJECT "TEXT" [--seconds S \| --bars N] [--loop] [--influence I] [--id ID] [--estimate]`, `daw generate music PROJECT ["PROMPT" [--seconds S] [--instrumental] \| --plan FILE [--seed N]] [--model M] [--id ID] [--estimate]`, `daw generate plan "PROMPT" [--seconds S] [--model M] [--out FILE]`, `daw generate list PROJECT` | Generated audio: a sound or a loop from a description, made by ElevenLabs's sound-effects endpoint at the person's own key and imported into the project as the sample ID in one undoable edit, the bytes kept in the workspace's `library/generated/` with the recipe beside them and the folder in the sample library, the project's copy named by its hash with the recipe beside it; `--bars` from the song's tempo and meter, at most 30 s, `--loop` a sound made to repeat, `--estimate` the seconds and credits with nothing sent; the budget, the formats by tier, a 429 retried once and each refusal explained. Nothing is placed. `music` is a song of 3 s to five minutes from a prompt or a composition plan through `/v1/music/detailed` (`music_v2_5` unless `--model`), its `multipart/mixed` reply split into the plan used, the title and the audio, PCM at 48 kHz on Pro and above with its channels told by its length, stored for inpainting by its `song-id`, imported as a sound is and measured by `daw samples beats`: the reply's `beat_map` gives the tempo and every bar's start in seconds, and `sections` the plan's parts on their bars; `--estimate` the dollars by the API's price. `plan` asks `/v1/music/plan` for a plan at no cost, outside the budget; a plan's chunks, lines and lengths are checked before anything is sent. `list` is the project's recipes, newest first. See `daw describe generate` and [generated audio](../docs/features/generated-audio.md) |
| `daw keys set elevenlabs`, `daw keys status`, `daw keys remove elevenlabs`, `daw keys budget [--agent-seconds N]` | The person's ElevenLabs key, typed on the terminal unseen or piped, kept in the macOS Keychain and never printed, checked with the service once on saving; the plan's tier, credits and reset date; and the seconds of audio the agent may generate in a day without asking, 120 unless set. `AAW_GENERATE_URL` points the commands at a stand-in and, at a loopback address only, `AAW_TEST_GENERATE_KEY` is the key; the Keychain's key goes to ElevenLabs's own address only |
| `daw midi import PROJECT FILE [--track T] [--at BEAT]`, `daw midi export PROJECT CLIP FILE` | A Standard MIDI file of one part made into a note clip, on a MIDI track or a new one, with what the song cannot hold counted in the reply; a note clip's notes that play written as a type 0 file at 960 ticks a beat. The file's tempo is not taken. See `daw describe midi` |
| `daw undo`, `daw redo`, `daw batch PROJECT FILE [--label TEXT]` | History of a running host; a JSON list of commands as one step, which a label names in the change log and for undo |

The engine covers the whole song: the sampler (scheduling, choke groups, gates,
repitch, trim, reverse, downmix, pan laws), the Synth on MIDI tracks with the MIDI effects before it, the twelve effects and racks of them on tracks, groups, returns
and the master, sidechains, pre- and post-fader sends, automation lanes, track
and group gain, pan, mute and solo, master gain and the end fade. `render` writes the
mix, a stem for each track, group and return, the snapshot and `report.json` with what
each effect did; `--track` renders a track, a group or a return as its stem, with only
the tracks that key or feed it. A grouped track's stem is its sound before its
group, and a grouped return's before its group, so the ungrouped tracks, the
outermost groups and the returns to the master sum to the mix. A render
without `--output` goes to the project's `renders/` under its render ID, which keeps
the newest three full renders and the newest three previews; each render removes the
oldest of its kind beyond them and lists them as `removed_renders`.

## The engine

A song is compiled into a program (`program.rs`): each track's voices, each
channel's effect chain with the envelopes of its lanes, the routing, and the
delays that align latency. A `Renderer` (`render.rs`) plays a program as one
stream, for export and for playback alike. Output does not depend on how the
stream is cut into blocks, and processing never allocates.

- **Devices** (`aaw-dsp`) were ported from the Python engine operation for operation:
  Butterworth filters designed as `scipy.signal.butter` designs them, RBJ
  equalizer bands (a pass band the Butterworth sections of its slope with the
  band's q on the last), the state-variable filter that automation moves, the
  compressor, with its characters' detectors, curves, release and color, the
  look-ahead limiter and the tempo-synced delay. The clipper
  (`clipper.rs`) is the engine's own: a curve under a ceiling, run at up to
  four times the rate with only what it takes off lowpassed back. So is the
  de-esser (`dynamics.rs`): the compressor's detector on a band over a
  frequency, turning a moving high shelf down. So is the gate
  (`dynamics.rs`): the compressor's detector, opening at a threshold and
  closing after a hold at a constant rate in dB. So are the tremolo, the
  phaser and the flanger (`modulation.rs`): one LFO, whose place in beats is
  the song's beat at the frame, through first-order allpasses or a short
  delay fed back. So is the amp (`amp.rs`): a voicing's valve curves run at
  four or eight times the rate through the clipper's kernels, then its tone
  knobs and a cabinet as equalizer bands. So is the exciter (`exciter.rs`):
  a band made an analytic signal by Niemitalo's allpass pair, its angle
  multiplied at four times the rate through the same kernels. So is pitch
  correction (`pitch_correction.rs`): YIN heard 100 ms ahead, the note
  chosen by a median over the span, and a delay read faster or slower
  through a windowed sinc, jumping by whole periods lined up between frames.
  So is the
  limiter's `true_peak` (`truepeak.rs`): the level between the samples as a
  render's report estimates it, through the filter of `resample_poly(x, 4,
  1)` a frame at a time, with the limiter's window 19 frames longer so that
  its gain is the same across the samples a point is read from. A lane whose
  points share one value is that static value. An equalizer on a track, a
  group, a return or the master writes its output into a ring the app reads
  for the spectrum under its curve (`spectrum`), kept beside the program
  cache so that an edit leaves it where it was. A compressor, a limiter and a
  clipper there each fold the frames they process while the transport rolls
  into hops of 256 frames, the loudest in and out, the most taken off and the
  threshold or ceiling, in a ring of 1024 hops kept the same way
  (`gauge::Gauge`), which their panels draw (`aaw-ffi`'s
  `Song::gain_reduction`). An analyzer, which changes
  nothing, writes every frame of its output, both channels, into a ring of
  65 536 frames with a count of frames written (`meter::Ring`), kept the
  same way, and a `meter::Meter` fed from it off the audio thread works out
  the levels, the true peak, the BS.1770 loudness with its range and
  history, the spectrum with its peaks held, the stereo field and the
  columns of a spectrogram and a waveform at fixed hops, blank for frames
  the reader missed, that the app's analyzer window draws (`aaw-ffi`'s
  `Song::analysis`). The K-weighting the
  audition's loudness uses is the same code (`measure`).
- **The reverb** has the Python engine's impulse response except for its noise,
  which comes from a generator of its own (D40, D44), so a tail is statistically
  the same and not sample-identical. Its convolution is non-uniformly
  partitioned and adds no latency.
- **Latency.** The limiter delays its input by its look-ahead, and by 19
  frames more on a true peak, and an oversampled clipper by its filters' 16
  frames. A track keyed by a source
  with latency renders its voices that much later, tracks are delayed to the
  slowest before their faders and sends, a grouped track early by its group's
  latency so that the group's output lands with the rest, and the output
  trails the transport by the total; `daw status` reports it as
  `latency_frames`. A grouped track's sends are delayed by its group's
  latency, so that they land with the group's output. An offline render
  runs that much longer and places every stem on the timeline.
- **A compile redoes only what changed.** Each track's voices, prepared pad
  audio and reverb kernels are kept from the last compile, so after a level or
  knob edit it takes under a millisecond. Pad audio a first compile lacks is
  repitched on several threads.
- **The Synth** (`aaw-dsp/src/synth.rs`) plays a MIDI track's notes from its
  patch. A program holds the track's notes, shared across patch edits, and
  the patch compiled with the lanes on its fields; the renderer holds the
  synth's state, 16 voices and 16 ringing out, allocated when it is built.
  Oscillators and the filter run every frame, and the envelopes, LFOs, matrix
  and tuning every 16 frames of a voice's own time, so the output does not
  depend on blocks and a render is the same bytes twice. A take-over carries
  the voices and glides the patch's values from the old patch's over 5 ms; a
  change of wave, filter mode or routing changes the program's structure and
  swaps through the dip. A locate chases the notes sounding there with their
  envelopes and free LFOs where time would have brought them. A track with a
  synth has no sample voices and no peaks of its own. Unison copies are
  spread in detune and width inside the voice and summed at the level of
  one; a wavetable (`aaw-dsp/src/wavetable.rs`) is one cycle as a stack of
  bandlimited levels, built in or read from a sample through the compile's
  cache; the patch's own effects (`chorus.rs`, `saturation.rs` and the rest)
  are a chain run on the voices before the inserts, whose latency the
  inserts count as upstream, and the render report lists them under the
  track's `instrument_effects`.
- **Patches** (`aaw-host/src/patches.rs`) are the synth mapping as a YAML
  file with a name, description, tags, `saved_by` and `saved_at` around it,
  validated as a song's synth is. The factory patches are `engine/patches/`,
  built into the binary; saved ones are files in the workspace library,
  named by the slug of the name, and one of a factory name shadows it.
  `patch.load` and `synth.add` with a patch are `instrument.set` of the
  mapping led by `patch: NAME`; `patch.save` writes the file and sets the
  song's `patch`.
- **Racks** (`aaw-host/src/racks.rs`) are an `effects` list as a YAML file
  with the same words around it, in `library/racks/`, validated by the
  model's `Effect::parse_chain`, the song's list validator with its rule on
  unique IDs; there are no factory racks. `rack.load` inserts each effect
  into the owner's chain and remaps the lanes as `effect.add` does, numbering
  an `id` the chain has and dropping a sidechain the chain cannot have;
  `rack.save` writes the file and changes nothing in the song.
- **A device of the person's own** (`custom.rs`) is given the chain before
  it: the song cut before the device, compiled for its owner's stem and
  tapped before the fader, each block laid by its timeline frame, so frame
  N of the input is the device's input at timeline frame N whatever the
  latency before it; the master's device is given the mix before the end
  fade. The program takes the caches from `Cache::set_devices`, by owner
  and index, and the device's unit (`aaw-dsp`'s `Offline`) plays its cache
  by the timeline frame of its input, or passes the input through without
  one or while the transport stands still; a new cache is another
  signature, swapped in through the dip.
- **A MIDI effect of the person's own** reaches the program as
  `Made::Notes` among the same caches, by `(tracks.T.midi_effects, I)`:
  the notes the host's run made of those the device is given, with a key
  of its slug, version, fields and that input. `compile_scoped` first sets
  them on a copy of the song (`custom::attach`, `Midi::made`), and the
  schedule's `midi_effects::apply` plays them in the device's place while
  the key matches what the device is given, the notes passing through
  otherwise; so the sampler, the Synth, an instrument of the person's own
  and a device's input all play them.
- **A real-time device of the person's own** (`wasm.rs`) is a WebAssembly
  module meeting the device ABI, version 1, which the module's comment
  states. `Code::new` compiles it with wasmtime's Cranelift, once for the
  same bytes, checks that it imports nothing but the math of `MATH` from
  `env`, which a wasmtime linker gives it (FAUST's code calls them), and
  has every export, and
  runs it once on silence at the song's rate and tempo, reading its
  latency. The program takes it from `Cache::set_devices` as `Made::Code`
  (`aaw-dsp`'s `Live`), and each unit runs an instance of its own made off
  the audio thread (`Running`): a block in pieces of 128 frames, each with
  the fields at its first frame written as `f64`s in the manifest's order,
  a lane on a log field re-domained to move on a log scale
  (`Envelope::in_domain`). A call allocates nothing. A thread advances the
  engine's epoch every 50 ms and a call is stopped four ticks on; a trap, a
  stop or samples that are not numbers end the instance, which passes its
  input through delayed by the code's latency, and the code keeps the
  reason. An instance of the same code, by its signature, takes over the
  state of the one it replaces. wasmtime is built without its signal
  handlers, so it sits quietly in the app and in Python; the Python
  extension, which links `aaw-dsp` alone, does not carry it.
- **An instrument of the person's own** (`aaw-dsp`'s `instrument`) is a
  MIDI track's `{device: ...}`. The program gives it the track's notes as
  the Synth's are cached, its lanes on `instrument.fields.F` and what the
  host made of it, by `(tracks.T, custom::INSTRUMENT)`; its latency counts
  before the inserts as a patch's does. `Feed` turns the notes into the
  note-ons and note-offs of each block, an end before a start at the same
  frame: a note ends at its end or the song's, a seek ends what is held and
  starts again what sounds there, a stop ends what is held, and a preview
  starts now and ends after its frames whether or not the transport rolls.
  A real-time instrument's module also exports `aaw_note`, called before
  each piece of 128 frames for the events within it (`Running::play`); its
  buffers hold silence, and its sound is added to the track's block. An
  offline instrument's cache is added by the timeline while the transport
  rolls; it plays no preview. A live edit keeps the instance, so a note
  held through a change of a field rings on, and a change of the notes
  ends what was held where the edit lands.
- **Peaks** (`peaks.rs`) are what a track's voices sum to, before its inserts
  and fader, as the least and greatest sample of every 64 frames and of
  coarser stretches four times as long each, for a display to draw at any
  zoom. A track's program carries an identity of what its voices are made
  from, so peaks are worked out again only for the tracks an edit changed.
  `file_peaks` gives the same of a sample file as it is, read in blocks so
  that a whole song is never held, for an audio clip to draw.

## Session host

A host holds a song in memory as the authority for it, applies commands one at
a time, keeps an undo history and a change log, and plays the song with each
edit heard as it lands. `daw host PROJECT` runs one until interrupted or `daw
close PROJECT`; `daw play PROJECT` without a running host hosts the project for
as long as it plays, and stops at the song's end. A running host's play rolls
on past the end through empty bars, the metronome with it, until a stop, and
its start position may be past the end (`Control::set_roll_on`; D163). Each
change prints to the host's stderr as a JSON line.

Every other command reaches the running host of its project through a Unix
socket registered under `~/Library/Application Support/AAW/hosts` (or
`AAW_HOST_DIR`), outside the project because projects may be synced. With no
host, commands run headless: load, apply, save, exit, under the project's
`.daw.lock`. Edits behave the same either way; undo, redo, the change
log, handles and the transport need a host. A host plays through the system's
default output device, or through the output device whose name contains what
`--output` or `daw audio-device use` named, or `AAW_OUTPUT_DEVICE` when that is set
and nothing was named, which a scripted run that must not be heard points at
a virtual device; a device named this way that is not there is refused, where
one chosen in the app gives way to the default. The device is opened at the
song's rate when it offers it, and else at its own rate with the song
resampled to it; one that offers neither in stereo is refused with its name. The host follows the Mac's
default as it changes and reports `devices` and `audio` in `daw status`
([audio settings](../docs/features/audio-settings.md)).

A host records too ([recording](../docs/features/recording.md)). An audio
track's `input` names an input device's channels or the song's own sound, a
track, a group or the mix; `arm` arms such a track, or a MIDI track with an
instrument, host state like the loop;
`record.start` arms the tracks named and takes one of every armed track after
a count-in of so many bars, the player's pre-roll, in which the song stands at
the start position while the metronome clicks the bars before it whatever its
toggle; `record.stop`, `stop`, a locate, the loop's end, a change of devices
or the host closing ends the take, which runs on past the song's end. An input device is
opened by its own stream (`aaw-engine`'s `capture`), each block headed by
the instant it was captured, and the output callback publishes an anchor,
the instant its block plays against the timeline frame heard then, by which
the host lays the take on the timeline, pulled earlier by the devices'
reported latency; a stem or the mix is tapped in the player, each block
headed by its timeline frame, so a resample equals the render's stem. The
take is cut to its span, written as `samples/TRACK-take-N.wav` and added to
the song with its audio clip in one batch by the person, which one undo
takes back; the reply's `recorded` says what landed. An armed MIDI track
takes the notes `note.on` and `note.off` play through it meanwhile, at the
frame being heard, and the recording's end adds them as one note clip from
the start position, whole bars long, in the same batch
([typing keyboard](../docs/features/typing-keyboard.md)). `daw record arm`,
`daw record start`, `daw record stop` and, with no song, `daw record capture`
are the terminal's way, and `daw status` reports `armed` and `recording`.
`capture.start {file, input?, channels?}` and `capture.stop {discard?}`
record a sound from an input with no track, for the agent panel's Record
Audio: the host drains it every tick, `daw status` reports `capture` with
its seconds and level, and the stop writes it at the song's rate where
asked, the reply's `captured` giving the file, the peak and `at_beat`, the
beat its first frame was heard against while the song played
([a sound recorded into the conversation](../docs/features/agent-record-audio.md)).

A host runs the person's own devices
([devices anyone builds](../docs/features/custom-devices.md)). After every
compile it reads the song's devices in the order their inputs can be made,
tracks, groups each after the groups and returns in it, returns in groups after
the groups that send to them, the other returns, the master, loads the
caches that are there under the project's `.daw/devices/`, drops those of
devices changed or gone, and runs one device's code at a time off its
thread, through `agent_daw.device_runner` in the checkout's Python, with
the caches made so far (`devices::Work`); a run that lands is compiled in
and played, and `daw status` says what each device is doing under
`custom_devices`. An effect's cache identity is the text of what feeds it
(`custom::fed`: the song cut before the device, with only the channels
`program::channels` compiles for its owner, the samples they
play, and without the owner's fader, pan and sends or, for a stem, the
master), which tracks and groups are muted or soloed, the size and time of
the files it plays, the device's entry and lanes, the code of the devices
in what feeds it and the rate; a failure is kept by identity until
something changes. A run of a device's Python past `devices::time_limit`,
five minutes or `AAW_DEVICE_TIMEOUT` seconds, is killed and is its error. A track's instrument of the person's own
comes first among its track's devices, keyed `(tracks.T,
custom::INSTRUMENT)`; an offline one's identity is the track's notes as
they play in frames, its entry and the lanes on its fields, its code, the
song's length, tempo and rate, and its code is given the notes and no
input. `effect.add` with a type that is no
built-in kind, or `device` with a `name`, makes the entry from the manifest
(`devices::effect_node`), `instrument.set` with a slug makes a track's
instrument from one (`devices::instrument_node`), and every edit is held to
the manifests (`devices::check_song`), an instrument refused in a chain and
an effect as an instrument. A freeze and `daw render` settle the caches first
(`devices::settle`), refusing on a device whose code fails. A real-time
device has no cache: `Work` loads its module where an offline device's run
would start (`Installed::code`, keyed by the folder's hash, the rate and
the tempo) and hands it to the engine as `Made::Code` beside the caches'
`Made::Audio`; a trap the engine meets is read back from the code and said
as `failed`. Once a second the host reads the song's device folders for a
change and reads the devices again when one changed, so a build is heard
without an edit. A FAUST source is built by `devices::faust`: the FAUST
compiler's `-lang wasm` module, its JSON and its `init` and `compute` read
with wasmparser, its controls bound to the manifest's fields by label, its
text printed by wasmprinter and given the ABI's exports and a memory to
hold their buffers, and assembled by `wat`; a mono process is compiled
again as two side by side. A device is shared as its folder zipped
(`devices::share`): `pack` writes the files its code hash counts under
`SLUG/` in order at one time, so the same folder makes the same bytes, and
`install` unpacks into a hidden folder beside where it goes, refusing a
path outside it, a link or more than a device holds, gives every file one
time so a module built after its source is not taken for stale, and
renames it into place, the folder it replaces removed only once it is.

A host freezes a track ([freezing](../docs/features/freezing.md)).
`track.freeze {track}` renders what the track's instrument, effects and
their lanes make before its fader over the whole song, the tracks that key
it playing along, through the renderer's tap before the faders
(`aaw-engine`'s `freeze`), writes it as `frozen/TRACK.wav`, stereo float at
the song's rate, and sets `tracks[].frozen` to `{path}` as one edit, "Freeze
TRACK"; the track then compiles as one voice of its file with no synth, no
inserts and no lanes on them, its fader, pan, mute, solo and sends live. The
session refuses an edit of what the file was rendered from while it is
frozen, by comparing that content before and after every edit: the audio
clips, instrument, note clips, effects and the lanes on them and the samples
they name, and, while any track
is frozen, the tempo, the rate and the stretcher. `arm`, `note.preview` and
`note.on` on a frozen track are refused in the same words. `track.unfreeze {track}`
removes the field and leaves the file. `daw track freeze` and `daw track
unfreeze` are the terminal's way.

- **Commands** validate the whole resulting song before they apply and carry an
  origin, `agent` by default or `--origin user`. `--expect SHA` refuses an edit
  over an unseen change. A host saves canonical `song.yaml` before it replies.
- **Values** are JSON, or text when they do not parse as JSON: `-4.5`, `true`,
  `1/3`, `C3`, `'{"sample": "kick"}'`. Fields of objects a command adds or
  changes are `--name value` pairs, such as `daw pad set PROJECT drums kick
  --gain-db -3 --release-ms 40`.
- **Paths** are dot-separated. A list item is an index, its `id` (a send: its
  `to`), or a handle: while a host runs, clips, effects, events and points have
  handles such as `@12` that keep naming the same object as other edits land.
  `daw inspect` lists each clip's reference, in the order the clips play, and
  `daw get` puts one on every list item.
- **`daw --help` lists the commands by what they are for,** under seven
  headings from one table, `SECTIONS` in `aaw-cli`: Start, Read the song, Edit
  any value, Parts of the song, Play and record, Render and measure, and Sounds
  and libraries, with two lines above them on paths and what a host adds. A
  test fails on a command under no heading or two, and another, walking the
  whole tree, on a command with no line of its own in its parent's help.
- **Help and errors say what is accepted.** A command that takes `--FIELD VALUE`
  pairs lists them in its `--help` with each one's range and default, from the
  schema: `effect add --help` every effect type and its fields, `lane set
  --help` what a lane can move, `set --help` the commonest paths. An edit that
  names a field the song does not have is refused with the nearest one first,
  `` `bpm` is not a field; did you mean `session.tempo`? ``, then the model's
  message (`aaw_model::hint`). A word where a flag was wanted names the flag
  (`--type limiter`), and a render that would clip names the loudest stems and
  the paths to lower. Output to a pipe that closes, as `| head` does, ends with
  status 141 and nothing on stderr.
- **An agent that fell silent is hinted.** A host whose agent sent nothing for
  five minutes (`host::PACE`, counted from its last command of any kind) adds
  `hint` to the reply of the agent's next edit: work in steps the person can
  watch, a sound, part or clip a command as soon as it is decided, a batch one
  musical edit. Reads, undo and the person's edits carry none, and the hint is
  in no change. See [the feature's file](../docs/features/watchable-steps.md).
- **The person's markers reach the agent.** A `marker.add` without a beat
  lands where the song is heard, to a thousandth of a beat, or at the start
  position while the transport stands still; the host fills the beat in, so
  the change log has it. The host keeps the markers the person left or
  reworded since the agent last sent anything, by handle, and the agent's
  next edit carries them once as `new_markers`, a sentence naming each with
  its bar and text (`host::marker_news`); a `markers` read by the agent
  counts as being told. A marker the person took back, a moved one and the
  agent's own are not news. See
  [the feature's file](../docs/features/listening-markers.md).
- **A batch's ops are checked before it runs.** `daw describe batch` lists
  the ops a batch takes, the edits, from `aaw_host::command::ops()`, the
  schema the enum derives; `Kind::of` names an op's kind, and a test holds it
  to `Command::kind`. `command::batch_commands` reads a batch file's list:
  an op it does not take is refused with the nearest (`clip.note.add`:
  did you mean `note.add`?), a transport or reading op as not taken in a
  batch, and a key an op without fields does not have with the nearest key,
  where serde would have ignored it.
- **A batch builds on itself.** A track, return or clip a batch adds can be
  added to by its later commands: a pad and a clip on a new track, notes in a
  new note clip. A note clip or a note is
  given its ID when the command makes it (the next `clipN` in the song, the
  next `nN` in its clip), so a later command can name it; a command that makes
  several replies with each one's path.
- **Rows by name.** A track's, a group's or a return's `name` finds it
  wherever its ID does: in a path (`tracks.Lead Vox.gain_db`, a name with a
  dot in it too), as a command's `track`, `group`, `return` or send `to`, and
  as a `group` among `track.add`'s and `group.add`'s fields, which store the
  ID. An ID comes first; a name two rows share is refused, naming their IDs.
  `daw map`, `daw render --track` and `daw audition` find the row the same way.
- **References stay valid.** Renaming a track renames the sidechains naming it;
  renaming or removing a return updates or removes its sends and their lanes;
  renaming a group renames its tracks' `group`, and removing one frees them;
  inserting, moving or removing an effect rewrites or removes the lanes that
  address effects by index; a lane's last point takes the lane with it. Removing
  something still referenced, such as a pad a map entry names, is refused.
- **Gestures.** A request may carry a `gesture` ID, as the app's drags do.
  Edits of one gesture and origin that land one after another are one undo
  step and one change-log entry, named for the whole move, and are saved once
  they pause for 250 ms instead of after each.
- **Selection.** `daw status` lists what the person has selected in the app as
  `{"ref", "path"}` pairs, so a request about "the selected clip" can be
  answered with `daw get PATH`. The app sets it with the `select` command.
- **Saved under another name.** `daw move` and `daw copy`, and Save As… in the
  app, are commands to the host (`project.move`, `project.copy`). It saves,
  moves or copies the folder to a path where nothing is yet, names the song
  after it, registers under the new path and records one change, which is not
  an undo step. History, handles and playback carry on. The host keeps
  answering at the path it had: a command sent there lands, its result's
  `project` is the new path and a `notice` on stderr says so. After a copy the
  original cannot be reached by its path until the host closes or is asked to
  release it (`project.release`). Without a host the two commands do the same
  to the files. [The feature's file](../docs/features/new-and-untitled-projects.md)
  has the rest.
- **The window in front.** The app tells its host which project's window is
  in front, with the `front` command, and `daw status` and `daw projects`
  report it.
- **External edits**, such as a text edit or `git checkout`, load as one
  undoable `external` change. A file that does not validate
  pauses edits, with the error in `daw status`, until it is fixed; `daw fmt`
  writes the host's song over it instead.
- **Playback** recompiles the song after each edit and the audio thread swaps
  to the new program between blocks, at the same beat; a tempo change keeps the
  beat. A program with the same channels and devices takes over in place:
  devices keep their state, so tails ring on; levels, pans, sends, mutes and
  the knobs automation can move glide to their new values over 5 ms; a filter
  or equalizer crosses over to its new setting; and where a track's voices
  changed, the old ones ring out under the new. A program with another
  structure, such as an added, removed or bypassed effect, another delay time
  or reverb response, or an added or removed track, is swapped in at the bottom
  of a 5 ms fade out and back in, and the devices still there keep their state.
  Which old device a new one is, is found as a diff lines two texts up: by
  the longest run of device signatures the two chains share in order, so an
  effect added in front of another of its kind, with other effects between
  them, starts empty and the one already there goes on. Two of a kind side
  by side cannot be told apart without ids: the first goes on.
- **The transport** moves only the voices. Stop, locate and loop jumps let the
  old position ring out for 5 ms without new hits and fade in voices picked up
  mid-sample; hits at the new position play in full. Effects run on, so a
  reverb rings through a locate and after a stop; the stream rests once it has
  been silent for a second. The audio thread never allocates, locks or blocks;
  replaced programs return to the host to be freed.

The host also accepts `{"op":"note.preview","track":"lead","pitch":"C4",
"velocity":100,"length_beats":1}`: a note played now through a MIDI track's
instrument, its Synth or its Sampler, and the track's chain, from where the
stream stands, whether or not the song plays, outside the timeline and the
undo history and in no render. `{"op":"note.on","track":"lead","pitch":"C4",
"velocity":100}` holds such a note until `{"op":"note.off","track":"lead",
"pitch":"C4"}` lets go that pitch alone, the typing keyboard's keys pressed
and lifted (`Song.note_on`, `Song.note_off`), and while the track records
they are taken into its clip. The app's Synth panel sends it from its keys
and the piano roll as notes are drawn, clicked and moved (`Song.preview_note`),
and `daw synth audition --play` from the terminal. It opens the output if
nothing has played yet, and refuses a track with no instrument and a note
outside 0 to 127. A Sampler plays it as the same note in a clip would: the
host prepares the voice (`program::preview_voice`) and the player plays up to
16 such notes at once, the oldest giving its place; a pitch no map entry
plays is silent, and the reply's `sounds` is false. `"replace": true` lets
go the track's earlier previews first, as if their keys were lifted, a
Synth's through its amp release and a Sampler's through its pad's release
(or the player's fade when that is shorter), so one is heard at a time; the
piano roll sends it, and the Synth panel's keys do not. The player keeps
previewed notes apart from the song's: they survive a program swap, voices it
has finished with go back to the host to be freed, and while the transport
stands still the stream is cut by nothing, the end fade and the gate at the
song's end applying only while it rolls.

The host also accepts `{"op":"metronome","enabled":true}` (or false), sent by
`Song.set_metronome` from the app. `daw status` and transport observer updates
report `metronome`. This is per-open-project monitoring state, initially off:
it changes neither revision nor undo history. The real-time player synthesizes
the click from absolute quarter-note positions at the program's current BPM,
aligned with its output latency, after the song's master processing. The click
works with an empty song, follows stop, locate and loop, goes on past the
song's end while play rolls on, and is never rendered
into the mix or stems. There is no separate CLI metronome subcommand.

A process can embed a host instead of running `daw host`: `host::spawn` runs one
on its own thread and calls an observer with the opened song, each change with
the song after it, each revision's program once it is compiled, transport
changes, warnings and the close, while `Clock` gives the playhead straight from
the audio thread. The Mac app does this through `aaw-ffi`, whose `Song` turns
each revision into the arrangement the app draws (`view.rs`), with every
effect's fields as a control needs them and every lane's points, names the tracks, clips, returns and sections a
change touched, and turns the person's edits into commands (`edits.rs`),
working out exact beats from the song for a clip moved by so many beats or
copied after itself.
A MIDI track is in the arrangement with its instrument's kind, its sampler's
pads and map, and its note clips, each with its notes and their handles. The
person's note edits work out exact beats from the piano roll's grid as typed,
so a note added or moved on a grid of thirds is on its third; Copy takes clips
or notes as they are, so that Paste works after the originals are gone. A
sample added in the app is an audio clip or the instrument of a MIDI track, a
Sampler, never a pad (D85). A sampler that is empty
or one pad on every note is also in the arrangement as the Sampler device
(`SamplerView`): its pad's fields as controls need them, from
`aaw_model::describe::PAD`, the sample's root note, and its file's identity,
length and the seconds played; the file's peaks are sent as an audio clip's
are. The edits load a sample into it as one batch, carrying the pad's
settings over, set a field of its pad, and set or take off the sample's root
note as typed, `C4` or `60`; `library_pitch` measures a file's pitch for it
through `daw samples analyze`. Any other sampler is a Drum Rack
(`DrumRackView`): each key that plays a pad, low to high, then each pad no key
plays, with the pad as a `SamplerView` and its level, pan, mute, solo, whether
it sounds, choke group, mono, source tempo and stretch. Its edits attach an
empty one, load a sample onto a key as a pad named after it, in place of the
key's pad with that pad's settings, set any field of a pad, set its sample's
root note, and take a pad off with its keys. An audio track's audio clips are in the arrangement, each to
where it leaves and with how long it sounds after that, and so are the files
they play (`files.rs`): each file's length, and the beats of the map `daw
samples beats` left beside it, when that map is of the sample the song lists.
The person's edits of an audio clip keep its sound ending where it is drawn: an
end is trimmed to the fade out's length before the beat, and a longer fade out
starts earlier. An edit that puts any clip past the song's end moves the end to
the next whole bar after it, since the host settles `session.length_beats` to
the song's content after every edit (`Session::settle`, D130).
What a device panel shows of an effect type, or of the Sampler's pad, comes
from `aaw_model::describe`.
Such a host is reached through its socket like any other, and compiles each
revision as it lands so that play starts at once.

Waveforms follow each compile (`waveform.rs`): a thread of its own works out
the peaks of the tracks whose identity it has not seen, a few at a time, and
tells the app which audio each track has at the revision and the peaks it has
not been sent. Only the latest revision is worked on, and peaks are kept for a
while, so undo and redo find theirs. An audio clip draws its file, not its
track: each file's peaks are read once, in blocks, and sent by the file's
identity, and a track of audio clips alone has no peaks of its own to work
out.

A project as the app needs it is in `projects.rs`: a new Untitled project in
the app's data folder (`AAW_DATA_DIR`, or `~/Library/Application Support/AAW`),
the ones a crash left there, and whether one holds nothing and can be deleted
unasked: a blank song, and `SONG.md` and `AGENTS.md` as they were written. `Song` saves its project under another name and reports the new path
to its observer.

The browser's shared index is `library.sqlite` in `AAW_DATA_DIR` (otherwise
`~/Library/Application Support/AAW`), overridden by `AAW_LIBRARY` or an explicit
`samples --db PATH`. `daw samples folders` lists registered directories;
`folders add DIRECTORY` scans and registers one, `folders remove DIRECTORY`
forgets it without touching source files, and `folders refresh` rescans.
`samples scan DIRECTORY` also registers a source. `samples tree [DIRECTORY ...]` lists each folder's subfolders, with how many samples are under each, and the samples directly in it, from the index alone, for the registered folders when none is named; the browser's Folders tree reads it a folder at a time. `samples search QUERY
--folder DIRECTORY` scopes results, with `--folder` repeatable. A sample's
measurements are kept in the index's `analysis` table as the report `daw
samples analyze` prints, and a search reads the numbers of `sound` and
`measured_category` from it; `--category` also finds a sample named for no
category that measures as one, so the app's browser lists it there too. This replaces
the project-relative default index; existing indexes remain usable with an
explicit override.

The app's sample browser asks Python (`library.rs`, `aaw_host::python`):
`daw samples search` for what it lists, and `daw samples import --copy-only`
to copy a chosen file into the project, which the song then takes as one edit
with the audio clip or the Sampler, and the track if it is new, that plays it.

`crates/aaw-engine/tests/synth.rs` holds a synth's render to playback, to
every block size and to itself, hears a lane on its filter, chases a locate,
hears a previewed note while stopped, across a take-over and past the song's
end, and plays under allocation checking; `crates/aaw-dsp/src/synth.rs` measures a
sine's pitch and level, the envelope, a glide, stealing and a take-over.
`crates/aaw-host/tests/patches.rs` renders every factory patch under full
scale and holds a patch saved from one song and loaded into another to the
same audition byte for byte.
`crates/aaw-engine/tests/recording.rs` holds a tapped stem and the mix to the
render frame for frame, the count-in's clicks and anchor, and, through
BlackHole where the Mac has it, a burst played at beat 2 coming back through
the input within a millisecond of its beat.
`crates/aaw-host/tests` cover every command, handles, undo, batches, gestures,
the selection, markers with what plays at each and through the range edits,
the news of them in an agent's edit, external edits, concurrent clients, an embedded host, a project
moved and copied under a running host with its old path still answering,
Untitled projects, and a
real-time stress run: random edits compiled and
swapped in while a thread renders 128-frame blocks on schedule under allocation
checking. `tests/test_host.py` checks `inspect` and command results against
the model as Python reads it, and drives a `daw host` process from outside,
including a sample import that reaches the song through the host, and, through
BlackHole, a track recording another's stem frame for frame and a take
through the device landing on its beat after a count-in.
`tests/test_projects.py` does the same for a folder as PROJECT, `daw projects`,
`daw move` and `daw copy`.
`crates/aaw-ffi/tests` open a song as the app does and check the arrangement,
what each kind of change touches, the person's edits and their place in the
shared history, markers left, dragged, reworded and removed, the fields a device panel is drawn from, edits of effects,
equalizer bands, lanes and points, the transport shared with an agent, the
waveforms that follow each kind of edit, a sample added as a pad or a track,
and, where the checkout's Python is there, a search of a generated library and
a copy from it.

## The model

`aaw-model` is the one implementation of the document. It began as an exact port
of the Python model (pydantic and PyYAML): it accepts and rejects the same
documents, `save` writes the same bytes, and `project_sha256` and the legacy
fingerprints are the same, so existing projects, render reports and `--expect`
SHAs carried over. It reads YAML with PyYAML's YAML 1.1 rules (`010` is 8, `1e5`
is a string, `yes` is true, merge keys apply), applies pydantic's coercions, and
writes with a port of PyYAML's emitter.

The song holds no patterns (D191). `aaw_model::load` converts a song made
before note clips that still has patterns, tracks of pads or pattern clips
once, as it reads it from its file, and writes it back with the file as it
was kept as `song.before-drum-rack.yaml`; the host's `Session` does the same
when it opens a song or loads an outside edit (`aaw_model::convert`, which
reads them from the text with `aaw_model::legacy`, D190). Each such track
becomes a MIDI track of the same ID with a Drum Rack and note clips that play
the same hits; `tests/converted/` pins what the conversion writes for songs
that were rendered both ways while patterns still played. `aaw_model::parse`
converts nothing and refuses such a text with the reason, and an audio track
written with `pads: {}`, as every one was before, is read without it.

`daw model PATH...` prints each document's canonical YAML and fingerprints, or its
validation errors as `{loc, type, msg}`, which are pydantic's. Before the Python
model was deleted the two agreed on a generated corpus of 6,133 documents: valid
songs, the same songs with one field broken, and YAML edge cases. What the Python
model did with 533 of them, and with 120 generated `fmt` and `apply` edits, is
pinned in `tests/golden_model.json`, and `tests/test_model.py` holds the Rust model
to it. `AAW_UPDATE_GOLDEN=1 uv run pytest tests/test_model.py` accepts a
deliberate change. `crates/aaw-model/tests` pin the fingerprints each earlier
schema wrote, and walk a song with one of every model beside the schema `daw
describe` prints: every field, default, limit and choice in it is what validation
enforces.

Differences from the Python model, all in input no tool writes:

- An escaped UTF-16 surrogate pair in a double-quoted string, such as
  `"\ud83c\udfb5"`, is rejected. PyYAML kept it as two lone surrogates; libyaml
  and the YAML spec reject it. JSON written with `ensure_ascii` produces these.
- Beats and note octaves accept ASCII digits only; Python also accepted other
  Unicode decimal digits.
- YAML syntax errors are reported in libyaml's words rather than PyYAML's.
- Error messages quote values with an approximation of Python's `repr` for
  unprintable characters.

## What holds the engine to the Python engine's sound

The engine was ported against the Python engine and compared with it until the
cutover. The last comparison, on October 1, 2026:

- **Without effects**, renders of 60 generated songs, with generated audio in
  every format the library reads (8- to 32-bit PCM, float and double WAV, AIFF
  and FLAC at 22.05 to 96 kHz), were byte-identical: `mix.wav`, every stem and
  the snapshot, with the same schedules.
- **With effects, sends, returns and automation**, over 60 generated songs the
  largest difference in any of 257 mixes and stems was 5.8e-11, and the reports
  agreed on each effect's latency, lanes and gain reduction.
- **Reverb** tails come from another noise generator (D40), so they were
  compared on what a tail is made of: the frame it starts on, its energy and
  width, and over several seeds its decay time and the level of each octave.
- **Copies of five local songs**: one was refused by both engines for clipping,
  with the same message; one without effects was byte-identical in all 11 files;
  in the other three every stem without reverb was within 6e-8, reverb returns
  within 0.45 dB and mixes within 0.02 dB in level.

Two details keep effect-free bytes equal to the Python engine's. The repitch is a
port of `resample_poly`, including `firwin`'s Kaiser window, Cephes `i0` and
numpy's pairwise sum; it matches scipy to a few units in the last place. Decoding
uses libsndfile, but the 24-bit mix is written here: Homebrew's libsndfile rounds
24-bit PCM differently from the build that Python's `soundfile` bundles, and
the engine writes `lrint(x * 2**31) >> 8` as the latter does.

With the reference gone, tests hold the engine to its own promises. The engine's
tests prove that output does not depend on block partition, with and without
effects, that playing from the middle equals the same frames of a render from
the start, that stems sum to the mix before master effects, that a preview is
its channel's stem, that float stems keep the bytes of the first renders, and
that processing never allocates. Each device has tests of what it does
(`crates/aaw-dsp`). `crates/aaw-engine/tests/player.rs` plays through the
transport: a song with latency against its render, levels and knobs stepped
thirty times a second without a click, a tail ringing through an edit, a locate
and a stop, a change of structure fading through silence, and a stopped stream
coming to rest. The Python suite drives `daw render`: `tests/test_renders.py`
renders generated songs whole, in other block sizes, as sections and as single
channels and holds the results to each other and to the song, and the effect,
routing and automation tests run chains and songs with generated audio.
