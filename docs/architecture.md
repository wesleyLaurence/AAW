# Architecture: how AAW is built

This describes what exists, in the present tense, and is changed in the same pull
request as the code. What the app should become is in [concept.md](concept.md);
what is not built yet is in [backlog.md](backlog.md). Three things beside the code
are more exact than this page and are where the detail lives:

| For | Read |
|---|---|
| The song's schema, every field's bounds and defaults, and how to author a song | `daw describe` and its topics, printed from the code |
| The engine, the session host and every command | [../engine/README.md](../engine/README.md) |
| The Mac app: its window, its input, its bundle and its limits | [../apps/mac/README.md](../apps/mac/README.md) |
| One feature | Its file in [features/](features/) |

## The parts

A Rust core with a JSON-first CLI, a Mac app over the same core, and Python tools
for the sample library and perception. The agent is the composer/operator; the
engine provides deterministic editing, sample retrieval, sequencing, playback,
rendering and technical inspection. There is no embedded autonomous composer.

```
  Mac app (Swift, SwiftUI + AppKit)            agent: Claude Code, in the app's
  arrangement, mixer, device view,             panel or in a terminal
  transport, space bar, drag edits             daw set / move / add / play
         │ in-process calls (UniFFI)                   │ local socket
         ▼                                             ▼
  ┌──────────────────── session host (Rust) ─────────────────────┐
  │ in-memory song · commands · undo/redo · change log           │
  │ revision + project_sha256 · saves each edit · external edits │
  └───────────┬───────────────────────────────┬─────────────────┘
              │ compiled program              │ canonical YAML
              ▼                               ▼
  ┌──────── engine (Rust) ─────────┐     song.yaml, samples/, renders/
  │ scheduler · sampler · devices  │
  │ automation · routing · mixer   │     Python: samples scan/search/
  │ real-time driver (CoreAudio)   │     analyze/beats/import, reference,
  │ offline driver (WAV, stems)    │     listen, compare, check,
  └────────────────────────────────┘     timeline, joins, export, separate
```

With no app or `daw host` running for a project, `daw` applies a command to the
file itself and exits, under the project's `.daw.lock`. A running host registers
its project and socket under `~/Library/Application Support/AAW/hosts`.

The agent is the person's own Claude Code. In the app each project's window
has a panel that runs it as a process in the project's folder, one a running
conversation, with the checkout attached as the workspace: messages go in and
events come out as lines of JSON, its `daw` commands on the project are
allowed by the app and anything else is a card the person answers, the
skills it names in its handshake are listed under `/` in the field and run
by name, the song's tracks, clips, samples, sections and markers, the
library's references and the project's files are listed under `@` and go
with the message by the reference `daw` takes, a file dropped on the panel
goes with the next message, an image as a picture it sees and the rest by
path, a selected clip by its reference, a sound recorded in the panel
through the host's input goes under `.daw/attachments/` with the song's
tempo and the beat it began at, the person's words spoken into the field
are recognized on the Mac and sent as text, and the project's conversations
are kept in `.daw/threads.json` beside the song. The height the person
drags each row to is the app's, kept in `.daw/rows.json` by the row's path,
not in the song. A
terminal started in the project's folder has the same by location. See
[agent-panel.md](features/agent-panel.md).

A project is a folder with `song.yaml`, its samples, its renders and the
versions of the song saved under names in `versions/`
([versions.md](features/versions.md)), and a
command takes the folder or the file, or the `.aaw` named for the folder
beside the song, the app's own file type, which names the format, the
project's ID and the song file and which the Finder opens with the app
([project-file.md](features/project-file.md)). Beside the song is `SONG.md`, what the
song is for, where it is heading and what was decided, and an `AGENTS.md`
that imports it; `daw init` and the app write both, and nothing reads them
but the test of whether an Untitled project holds nothing: they are for the
agent, as the person's instructions, taste and skills under the root's
`.claude/` are. See [agent-context.md](features/agent-context.md).

The app opens on an Untitled project, a folder in its data folder (`~/Library/Application Support/AAW`, or
`AAW_DATA_DIR`). Save As… is a command to the host, which moves an Untitled
project's folder or copies a named one's, carries on there with its history and
what is playing, and keeps answering at the path it had. The app keeps an index
of the projects it knows, `projects.json` in the data folder, which Open Recent
shows and `daw projects --all` reads. See
[new-and-untitled-projects.md](features/new-and-untitled-projects.md).

The first build was in Python and rendered offline only. The Rust rebuild ported
the model, the sampler, the effects and automation against that engine as the
reference and then retired it; the document format, the fingerprints and the
render artifacts did not change
([archive/Rust-Swift-Update.md](archive/Rust-Swift-Update.md)).

Rust, in `engine/crates` (see [../engine/README.md](../engine/README.md)):

- `aaw-model`: the strict schema (version 1, 2 with MIDI tracks, and 3 with a tempo lane or a warped clip), exact musical time and the song's tempo map (`tempo.rs`: steps of the master's tempo lane, or one tempo, turning beats into frames and seconds for every reader; see [tempo-changes.md](features/tempo-changes.md)), stable YAML, validation,
  hashes, the event schedule, the schema `daw describe` prints, and the
  warnings `daw check` gives of a valid song, each with a code (`check`); see
  [musical-checks.md](features/musical-checks.md).
- `aaw-dsp`: bandlimited repitch, lane envelopes, the filter, EQ,
  compressor/sidechain, de-esser, gate, limiter, clipper, delay, reverb, chorus,
  tremolo, phaser and flanger (`modulation`, one LFO locked to the song's beats
  or free in Hz), saturation, overdrive, amp (gain stages oversampled through
  the clipper's kernels, and a cabinet), exciter (a band's harmonics from its
  analytic signal, oversampled the same way), pitch correction (YIN heard
  100 ms ahead, a delay read faster or slower that jumps by whole periods)
  and utility devices with explicit block state, the lag and polarity of two
  signals of one source (`align`, GCC-PHAT over windowed blocks, for `daw align`; see [time-alignment.md](features/time-alignment.md)), the level between the
  samples that a limiter on a true peak and the analyzer's meter read
  (`truepeak`), the spectrum tap an
  equalizer's panel
  draws from, the gauge of hops a compressor's, a limiter's, a clipper's, a de-esser's or a gate's
  panel draws its levels and reduction from (`gauge`), the analyzer's ring
  and the meter that reads it for its
  levels, loudness, spectrum, stereo field, spectrogram and waveform (`meter`),
  the loudness the meter and `daw listen` both read, gated, its range and its
  loudest 3 s and 400 ms (`loudness`),
  wavetables, and the Synth, a polyphonic
  synthesizer played from a patch; see
  [effects.md](features/effects.md), [automation.md](features/automation.md),
  [analyzer.md](features/analyzer.md) and [synth.md](features/synth.md).
- `aaw-engine`: compiles a song into a program of voices, chains, groups,
  routing and latency-aligning delays, and runs it as one stream for real-time
  playback and for WAV/stem export; opens an input device and taps a stem or
  the mix in the player for a take, each block headed by when it is
  (`capture`); see [recording.md](features/recording.md); renders a track
  before its fader for a freeze, and plays a frozen track as its file
  (`freeze`); see [freezing.md](features/freezing.md); renders what a device
  of the person's own is given, the chain before it tapped before the fader,
  and plays the device's cache in its place (`custom`), and runs a
  real-time device's WebAssembly module on the audio thread, compiled by
  wasmtime, given the math FAUST's code imports and stopped at a deadline
  (`wasm`); a MIDI track's instrument
  of the person's own is given the track's notes as note-ons and note-offs
  a block, through its module, or plays the host's offline output by the
  timeline (`aaw-dsp`'s `instrument`); what a MIDI effect of the person's
  own made of a track's notes is set on the song a compile plays
  (`custom::attach`); see [custom-devices.md](features/custom-devices.md).
- `aaw-host`: the session host. It holds an open song, applies edits as commands
  with origins, handles and undo, saves after each, and plays the song as edits land.
  It arms tracks and records them, each take laid on the timeline, written
  under `samples/` and added with its clip as one edit, and a MIDI track's
  notes played through `note.on` and `note.off` taken into a note clip in
  the same edit (`record`), and
  captures a sound from an input with no track for the agent panel, written
  where it was asked for with the beat it began at (`capture`), and freezes
  a track to a file of what its devices make, holding what the file was
  rendered from until the track is unfrozen (`track.freeze`).
  It also makes a blank project, moves or copies a project's folder,
  reads and writes Standard MIDI files of one part (`midi_file`), draws the
  song as a grid of tracks by bars for `daw map` (`map`), tells an agent's
  next edit of the markers the person left since its last command, asks
  ElevenLabs for a sound at the person's own key and files it with its recipe
  (`generate`), the key in the macOS Keychain (`keys`); see
  [generated-audio.md](features/generated-audio.md). It reads the manifests
  of the person's own devices, effects and instruments, holds a song's
  devices to them, runs each offline device's code in Python off its thread
  when what feeds it changed, an instrument's on the track's notes and a
  MIDI effect's on the notes it is given, and plays the cache, makes a
  real-time device's module ready for
  the engine, builds one from its Rust with rustc, or from its FAUST with
  the FAUST compiler, wrapped in the device ABI (`devices::faust`), and
  hears a device's
  folder change within a second (`devices`); packs a device's folder to a
  zip and installs one from a zip, a folder or the workspace into a project
  (`devices::share`); see
  [custom-devices.md](features/custom-devices.md).
- `aaw-cli`: the `daw` binary, a thin command shell with machine-readable results
  and errors.
- `aaw-ffi` and `apps/mac`: the Mac app, which embeds the host; see
  [../apps/mac/README.md](../apps/mac/README.md).
- `aaw-py`: the song model for Python, built into the package as `agent_daw.aaw_py`,
  with the meter's loudness of saved audio.

Python, in `src/agent_daw`:

- `model.py`: reads, validates and saves songs through `aaw_py`. A song is plain
  data, the full dump of the validated document.
- `analysis.py`: audio-derived pitch, onsets, tempo, loop/one-shot kind, key,
  a loop's chords and swing; see
  [sample-analysis.md](features/sample-analysis.md). Cached in the index by `library.py`.
- `descriptors.py`: what a sample sounds like, as part of its analysis: the
  centroid, the share of low end, attack, decay, noisiness, the loudest 400 ms
  by the analyzer's meter and the punch `daw listen` gives a hit; a word for
  five of them against the lines in `sample_words.json`, which the Rust model
  reads too for `daw describe samples`; the category a sound measures as, a
  hat or a kick; and the distance between two sounds. `library.py` sorts and
  filters a search by them, lists the samples nearest one (`daw samples like`)
  and measures the library several files at a time; see
  [sound-descriptors.md](features/sound-descriptors.md).
- `beats.py`: the beat and downbeat map of a whole song, its phrase changes,
  its swing and a click audition; see [beat-map.md](features/beat-map.md). Kept
  beside the audio by `library.py`.
- `downbeats.py`: the beat map led by Beat This!, a downbeat model run in the
  separation environment by `downbeat_runner.py`: the tempo it counts, its
  beats or the onsets', and bars of the length it hears with the odd ones
  listed; see [downbeat-model.md](features/downbeat-model.md).
- `segments.py`: where a song's tempo steps, from the model's beats or, without
  it, the onset envelope's tempo in windows and beats followed by dynamic
  programming; each segment measured as a song of one tempo is, and the beats
  joined across the steps; see [beat-map.md](features/beat-map.md#tempo-segments).
- `hits.py`: a song's or a stem's hits in one band, from its filtered level,
  each timed from the file's own attack and placed on the beat map, with the
  counts of their levels and a picture (`daw samples hits`); see
  [song-hits.md](features/song-hits.md).
- `transcription.py`: `daw transcribe`, the notes a part plays, heard by Basic
  Pitch in the separation environment through `transcribe_runner.py`, then
  joined, made one line when asked, given velocities from the part's level and
  placed on the beat map (a separated part's source's). The clip, the MIDI file
  and the note text are made by the Rust `daw` from one MIDI file of them; see
  [transcribe.md](features/transcribe.md).
- `drums.py`: `daw transcribe --drums`, a drum part's kicks, snares and hats:
  the moments `hits.py` finds in three bands, each read as a sum of the drums'
  sounds learned from the part (non-negative least squares and matrix
  factorization over 24 bands), placed on the beat map, grouped into grooves
  and fills, and written by one `daw batch` as a MIDI track whose Sampler plays
  the part's own clearest hits; see [drum-groove.md](features/drum-groove.md).
- `form.py`: `daw samples form`, a song's sections: a matrix of every bar
  against every other on its pitch classes and band levels, each as a rank,
  section starts at its checkerboard peaks and where the voice comes in,
  letters by bar-for-bar matches, the same, varied or moved some semitones,
  names from the voice and drums parts `daw separate` made, each section's
  key and the key changes, and checks of the beat's division, the map's pulse
  and the bars by the drums (with `drums.py`); with the words kept beside the
  voice part, the hook's sections found and joined and the chorus named by its
  words; see [form.md](features/form.md).
- `words.py`: `daw transcribe --words`, the words a voice sings: Whisper
  large-v3-turbo over the voice part in the separation environment through
  `words_runner.py` (mlx-whisper, seeded), the loud stretches with no words
  and the unsure lines read again on 6–10 s clips by large-v3, the surer
  reading kept, lines, the lines that come back, all placed on the beat map;
  what was heard kept beside the voice as `NAME.words.json`; see
  [words.md](features/words.md). `separation.py` links a model file the
  Hugging Face cache holds with the manifest's hash instead of downloading it.
- `sound.py`: `daw samples sound`, how a song and each part `daw separate`
  made of it sound: the tone's third octaves fitted with the engine's `eq`
  biquads (a table of bands, then least squares), the width by band and by the
  form's sections, the level around the kick for a sidechain's dip and
  release, against the mix's over the kick's body, the tails where a part stops
  for a reverb's decay and a delay's repeats, and the dynamics; see
  [sound.md](features/sound.md).
- `study.py`: `daw samples study`, every measure above run on a song and its
  parts in the order each needs the last (beats, chords, tuning, words, form,
  notes, drums, sound, the master's `daw listen` figures), each kept in one
  `study.json` with its state and confidence, a table of the bars side by
  side, and a markdown summary, in `study/NAME/` of the song's project; a
  measure that cannot run or fails is kept as such and the rest run on; see
  [study.md](features/study.md).
- `harmony.py`: a chromagram less its overtones, the key a sound's pitch
  classes are most like with its candidates, and the chords over a sound's
  beats, and the tuning, the circular mean of the loudest partials' distance
  from equal temperament on A 440; `swing.py`: where the second note of each pair of eighths or
  sixteenths falls, against a sound's beats. Both are part of a sample's
  analysis; `daw samples chords` gives a song's on its beat map. `tonality.py`:
  the key of what a song plays, from its heard notes and its samples' keys
  moved by their transposes, and the transpose that puts a sample in it
  (`daw key`); see [key-chords-swing.md](features/key-chords-swing.md).
- `library.py`: shared folder registration in the app data directory, incremental SQLite filename/folder search, metadata, basic signal
  inspection, audition WAVs and content-addressed project imports.
- `perception.py`: saved-render loudness, spectrum, stereo and energy analysis;
  snapshot-derived musical context, render comparisons and PNG summaries.
- `look.py`: a stretch of a render or an audio file as a PNG on its bars, each
  stem with its clips and notes from the render's snapshot, its waveform and a
  spectrogram through three windows by pitch (`daw look`); see
  [look.md](features/look.md).
- `overlap.py`: where two stems of a render put their energy in the same band
  at the same moments, from each stem's power in cells of a band by a sixteenth
  note against the stems' sum: the pairs in `daw listen`, one pair by band and
  section with a picture, and each pair's change in `daw compare`; see
  [masking.md](features/masking.md).
- `spectrum.py`: the finer spectrum of a measurement, its power in 31 third
  octaves and the slope of a line through them, and each stem's resonances,
  the peaks that stand over the median of the two octaves about them in at
  least half the bars, read against what the song says each track plays
  (`aaw_model::schedule::sounded`, through `aaw_py`); their change in
  `daw compare` and the picture of the mix's third octaves over its stems'; see
  [spectrum-detail.md](features/spectrum-detail.md).
- `translation.py`: what a mix, its sections and its stems lose summed to mono,
  over all frequencies and in each of the seven bands, and through a small
  speaker's band, a highpass at 200 Hz and a lowpass at 8 kHz, from one
  spectrum of the channels and of their mid; the largest losses in words,
  their change in `daw compare`, and the two files `--write-translation`
  writes for a person to hear; see
  [translation-checks.md](features/translation-checks.md).
- `dynamics.py`: how a mix moves. The loudness range and the loudest 3 s and
  400 ms of a mix and its sections, from the analyzer's meter run over the
  saved audio (`aaw_dsp::loudness`, through `aaw_py.loudness`); how hard each
  track's scheduled hits land at its stem, at its group's and in the mix; and
  each compressor's, limiter's, clipper's, de-esser's and gate's reduction over the song and by
  section,
  which the engine measures as it renders and writes in the render's report;
  their change in `daw compare`; see
  [dynamics-detail.md](features/dynamics-detail.md).
- `reference.py`: a song the person names as a reference, measured once with
  its beat map's phrases as sections and kept as numbers in the workspace
  library, `~/Music/AAW/library/references/` (or `AAW_WORKSPACE`), with the
  file's path and hash and no audio; and a render compared with one, whole and
  section by section, with the differences in words; see
  [reference-comparison.md](features/reference-comparison.md).
- `export.py`: a named deliverable cut from a render, the whole song or a range of
  it in beats, bars or a section, in `exports/` unless a path says otherwise, as
  WAV, AIFF, FLAC, AAC or MP3 at the song's rate or one resampled to, with one
  gain for the level and a record of the render beside it; see [export.md](features/export.md).
  `--stems` writes a folder of family stems from the engine's hidden `daw families`
  (`aaw-cli/src/families.rs`), which renders the song without its master chain and
  each family with the other tracks muted; see [family-stems.md](features/family-stems.md).
  The Mac app's File › Export Audio… runs it through the bundle's `daw`, so there
  is one export; see [export-in-app.md](features/export-in-app.md).
- `joins.py`: checks of a rendered edit of a song: each join's beat, splice and
  level, the file's length, and an excerpt of each join; see
  [join-checks.md](features/join-checks.md).
- `device_runner.py`: runs a device of the person's own for the host: loads
  `device.py` from its folder, hands `process` the input, the fields and the
  lanes, or an instrument's `play` the track's notes, and writes the
  output; `--check` runs it once on noise, or an instrument on a chord. See
  [custom-devices.md](features/custom-devices.md).
- `separation.py`: `daw separate`, a song taken apart on this Mac into vocals
  and instrumental or drums, bass, vocals and the rest, each part a sample in
  the project with the source's length; the manifest of models
  (`separation_models.json`: address, size, hash, author, license), the
  runtime `daw separate setup` makes with `uv` under the app's data folder,
  and the recipe beside the parts. `separate_runner.py` runs under that
  environment, not the checkout's, and drives audio-separator; see
  [stem-separation.md](features/stem-separation.md).
- `timeline.py`: a song's places in beats and seconds, where each track's sound is,
  and the start of a sound that ends on a beat; see
  [timeline.md](features/timeline.md).
- `cli.py`: `samples`, `reference`, `listen`, `look`, `compare`, `check`, `timeline`,
  `joins`, `export`, `separate` and `transcribe`. `check` is `inspect` with measured root notes and the
  model's warnings, as objects with a code.
  Every other command is passed to the Rust `daw`, which passes these back, so
  there is one command either way. A
  sample import copies the file, or decodes a compressed one, and adds it to the
  song with `daw apply`, so a running host takes it as an undoable edit.

The sampler preloads and resamples source files. One renderer serves playback, full
mixes, stems and previews: its output does not depend on how the stream is cut into
blocks, so a song played from the start equals its offline render, and its
processing never allocates, so it runs in the audio callback. No second engine exists.

## Format

Required top-level fields: `session`. Optional `samples`, `tracks`,
`groups`, `returns`, `sections`, `markers` and `master`. `schema_version` is 3 in a song with a tempo lane on the master or a warped audio clip, and otherwise 2 in a song with a MIDI
track and 1 in any other, which saves byte for byte as it did before MIDI
tracks; either is read (D63). Unknown fields are rejected, and an edit that
names one is told the nearest field. Run `daw describe TOPIC` for each field's
path, bounds and default, `daw describe TOPIC.PART` for one part of it, and
`--schema` for the exact generated JSON schema. `daw describe recipes` lists
the commands for a job in order, from `aaw_model::recipes`, and a test runs
each on a song it makes from generated audio.

Session: `title`, `tempo`, `time_signature` (`N/D`, 1 to 32 beats over 1, 2, 4,
8 or 16, `4/4` by default, one for the whole song; see
[time-signature.md](features/time-signature.md)), `sample_rate` (44100 or 48000),
`length_beats`, `master_gain_db`, `end_fade_ms`, and `stretcher` (`signalsmith` or
`rubberband`; see [time-stretch.md](features/time-stretch.md)). `length_beats` is
the song's content, not a setting: after every edit the host sets it to the next
whole bar after the last clip's sound, automation point or section, one bar at
the least (`aaw_model::fitted_length`); a marker does not move it (D164); so no
sound lies past the end and
`daw set session.length_beats` is refused; a song saved longer keeps its length
until its next edit; see [song-length.md](features/song-length.md).

Sample: relative `path`, optional `sha256`, original `source`, optional
`source_sha256` and optional `root_note` with octave. Selected assets are copied
into `samples/HASH_original-name.wav`. Supported library formats: WAV, AIFF and
FLAC. Mono and stereo rendering only.

An import also takes `.m4a` (AAC or Apple Lossless) and `.mp3` by path. The engine
reads PCM only, so the file is decoded once into the project as 32-bit float WAV at
its own sample rate, named by the original's hash; `sha256` is the decoded file's
and `source_sha256` the original's. Importing the same file again finds the copy.
`afconvert`, which macOS has, decodes it, and `ffmpeg` where that is missing. Both
leave out the padding an encoder puts before the audio, so positions in the copy
are the original's; `ffmpeg` keeps about 15 ms of padding after AAC. A decoded
lossy file can peak a fraction of a decibel above full scale, which float keeps.
Files bought from the iTunes Store are plain AAC and decode; files downloaded
through an Apple Music subscription are copy-protected and cannot be read. The
library index includes compressed files using temporary decoding for metadata; `inspect`, `analyze` and
`audition` read the decoded copy in the project.

An import refuses a file the engine cannot play (unreadable, empty, or more than
two channels), and `daw check` warns of a sample like that in a song.

Track: an audio track, without `type`, or a MIDI track (below). An audio
track has a unique `id`, `gain_db`, `pan` (-1…1), `mute`, `solo`,
`audio` (audio clips: parts of a sample file on the timeline, see
[audio-clips.md](features/audio-clips.md); one with `loop_beats` and
`length_beats` plays its first beats again at each wrap until its length, each
repetition a copy with the clip's fades, the first from `loop_offset_beats`
into the loop when it has one, see
[looping-clips.md](features/looping-clips.md); one with `transpose` moves its
pitch, shorter by repitching or at its length by the stretcher, see
[clip-pitch.md](features/clip-pitch.md); one with `warp` has seconds of its file pinned to its beats and
plays a part a stretch between them, see
[warp-markers.md](features/warp-markers.md)), `effects`, `sends`, `automation`, an optional `group`, the
group the track's output goes into instead of the master sum, and an optional
`input`, where the track records from: `{device: NAME, channels: [1]}` an
input device by part of its name or `default` for the one chosen in the audio
settings, with one channel or two, or `{track: ID}`, `{group: ID}` or
`{master: true}` the song's own sound, which is resampling; see
[recording.md](features/recording.md). An optional `frozen`, `{path:
frozen/TRACK.wav}`, is the track frozen: the file of what its instrument,
effects and their lanes make before its fader, which plays in their place,
with its fader, pan, mute, solo and sends live and what the file was rendered
from held until `track.unfreeze`; see [freezing.md](features/freezing.md). A
send is `{to, gain_db, pre_fader}`, at most one per return.

A track, a group and a return may have a `name` beside the `id`: any one line
of text up to 64 characters, which the app shows in place of the ID. The ID
stays what sends, groups, sidechains, inputs and lanes store; a path segment
and a command that names a row take its exact name as well as its ID, an ID
first, and a name two rows share is refused there. See
[display-names.md](features/display-names.md).

A track, a group, a return and a note or an audio clip may have a `color`,
one of the 24 names of `COLORS` in `aaw-model`'s schema, which the app reads
through the FFI's `palette()`. Without one, a clip takes its track's, a track
or a group one of `DEFAULT_COLORS` by its place among the tracks or the
groups (`Project::track_color`, `group_color`), and a return has none; the
views give both the own color and the one drawn. `clip.color` sets a clip's,
and a row's is set by path. A `track.add` with a `group` and no `color` writes
the color the group is drawn in into the new track, and `group.color-tracks`
writes it into every track under the group, as one step. See
[colors.md](features/colors.md) and [group-colors.md](features/group-colors.md).

Group: `id` (unique across tracks, groups and returns), `gain_db`, `pan`, `mute`,
`solo`, `effects`, `sends` and `automation`, as a track has them, and an optional
`group`, the group this group is summed into. A group sums the tracks, groups
and returns that name it, runs its effects, then its gain and pan, and joins its own group or
the master sum and the returns it sends to, as a drum bus. Groups nest to any
depth; the model refuses a cycle. The tracks under a group, its own and those of
the groups in it, are next to each other in `tracks[]`, so that the app draws the
group's row above them, set in by its depth. A muted group silences everything
under it and their sends; a soloed group is heard with everything under it, and a
soloed track or group is heard through its groups. A sidechain cannot name a
group. See [groups.md](features/groups.md) and
[nested-groups.md](features/nested-groups.md).

Return: `id` (unique across tracks, groups and returns), `gain_db`, `pan`, `mute`,
`effects`, `automation` and an optional `group`. A return sums the sends of tracks and groups, runs its effects and joins the stereo master,
or with `group` the group it names, before which it runs; the model refuses a
return in a group that sends to it or is under one that does. See
[returns-in-groups.md](features/returns-in-groups.md).
Post-fader sends tap after track gain and pan, pre-fader sends after the inserts.
Muted or solo-muted tracks send nothing; returns are never solo-muted. No
return-to-return sends exist yet.

Effects: `filter`, `eq` (the parametric EQ: bells, shelves and passes with
their slopes and an `output_db` after them, drawn in the app as one curve over
the playing spectrum; see [parametric-eq.md](features/parametric-eq.md) and
[eq-output.md](features/eq-output.md); a bell or a shelf with `dynamic_db` moves with what it
hears, keyed by the eq's `sidechain` or not; see [dynamic-eq.md](features/dynamic-eq.md)), `compressor` (optional `sidechain` track, a highpass on its detector and a
`mix_percent`; see [compressor-mix-and-detector.md](features/compressor-mix-and-detector.md); and a `character`, clean, vca, fet, opto or vari_mu; see [compressor-characters.md](features/compressor-characters.md)), `limiter`
(with `true_peak`, a ceiling the render's estimated true peak does not pass; see
[true-peak-limiter.md](features/true-peak-limiter.md)),
`clipper` (a ceiling no sample passes, with a knee and oversampling; see
[clipper.md](features/clipper.md)), `de_esser` (the top over a frequency held at a threshold, by a
range at most, as a shelf or over the whole signal; see [de-esser.md](features/de-esser.md)),
`gate` (what stays under a threshold turned down by a range, with a hold, a
hysteresis, filters on its detector and an optional `sidechain`; see
[gate.md](features/gate.md)),
`delay`, `reverb`, `chorus`, `tremolo`, `phaser` and `flanger` (an LFO in Hz
or locked to the song's beats; a tremolo at 180 degrees is an auto-pan; see
[modulation.md](features/modulation.md)), `saturation`, `overdrive` (a distortion with a
tone after its curve; see [overdrive.md](features/overdrive.md)), `amp` (a
voicing's gain stages, tone knobs and a speaker cabinet; see
[amp.md](features/amp.md)), `exciter` (a band's harmonics added; see
[exciter.md](features/exciter.md)), `pitch_correction` (one voice moved
onto a scale's notes; see [pitch-correction.md](features/pitch-correction.md)), `utility`
(gain, pan, width, mono below a frequency, polarity and a delay in whole
frames; see [utility.md](features/utility.md)) and
`analyzer` (changes nothing; the app shows the sound through it, in the
device panel and in a window of its own; see
[analyzer.md](features/analyzer.md); not inside a Synth patch) and `device`
(a device of the person's own, `{type: device, name: SLUG, version, fields}`,
a folder with a manifest and its code under the project's or the
workspace's `devices/`, offline Python run by the host on the device's
input and played from its cache, or a real-time WebAssembly module run on
the audio thread; not in a rack or a patch; see
[custom-devices.md](features/custom-devices.md)), listed in order under
`tracks[].effects`, `groups[].effects`, `returns[].effects`, `master.effects` or, inside a Synth
patch, `tracks[].instrument.synth.effects`, each with an optional `id` unique
within its chain. A patch's effects come before the track's inserts, which
come before track gain and pan; a group's effects run on the sum of its tracks
and precede its gain and pan; return effects precede return gain and pan;
master effects follow `master_gain_db` and precede the end fade. See
[effects.md](features/effects.md) for parameters and semantics. A `rack` is
an effect that holds a chain of its own, in a track's, a group's, a return's
or the master's chain and not in a patch or in a rack: the engine runs its
effects where it is, as if laid in the chain, and bypass on it bypasses them
all; an effect inside is addressed through it as
`effects.RACK.effects.REF.FIELD`, for `daw set`, a lane and `daw effect`
alike, and the rack is a chain owner for `daw effect add` and `daw rack`
(`daw rack wrap|unwrap`, `daw effect move --to`). A saved rack is a chain as
a YAML file in the workspace library, `~/Music/AAW/library/racks/` (or
`AAW_WORKSPACE`), which `daw rack save` writes from any chain and `daw rack
load` and the browser add to a chain in any song as one rack device, or with
`--flat` laid in, an `id` the chain has numbered and a sidechain kept only
where the song allows it; an instrument rack is a MIDI track's instrument
with its chain, and a Sampler's files, as a file in `library/instruments/`,
`daw instrument rack save|load`, loaded as the instrument and one rack; see
[effect-racks.md](features/effect-racks.md). Favorites are one file beside
them, `library/favorites.yaml`, listing a sample by its path, a patch, a rack
or an instrument rack by name and a device by its kind in the order added,
which `daw favorite list|add|remove` and the browser's first section read
and change; see [favorites.md](features/favorites.md).

Automation: `tracks[].automation`, `groups[].automation`, `returns[].automation` and `master.automation`
list lanes `{param, points}`. `param` is `gain_db`, `pan`, `sends.RETURN.gain_db` (tracks and groups),
`effects.REF.FIELD`, `effects.RACK.effects.REF.FIELD` for an effect inside a rack, or, on a MIDI track with a synth, `instrument.FIELD`, the patch's effects included as `instrument.effects.REF.FIELD`, or with an instrument of the person's own `instrument.fields.F` (master: `gain_db`, effects and `tempo`, the song's tempo as steps, each `curve: hold`, which everything placed in beats follows; `session.tempo` is then its tempo at beat 0; see [tempo-changes.md](features/tempo-changes.md)). Points `{at, value, curve, shape}`
are in time order; `curve` is `linear` or `hold`, and `shape` bends a linear segment. A lane overrides the static value
for the whole song and holds its first and last values outside its points. See
[automation.md](features/automation.md).

MIDI track: `type: midi`, with `id`, `gain_db`, `pan`, `mute`, `solo`,
`effects`, `sends` and `automation` as any track, an `instrument`, MIDI
effects before it under `midi_effects`, and note clips under `clips`; no
audio clips. `daw track add` and `track.add` make one unless `type: audio`
asks for an audio track. `midi_effects` list devices that change
the notes as they play, in order: an `arpeggiator` (rate on the song's grid,
order, octaves, gate), a `chord` (six shifts), a `scale` (root, scale,
transpose), a `velocity` (scale, offset, random by seed, min, max) and a
`device` of the person's own whose manifest's kind is `midi`, run offline
by the host on the notes it is given and played from its cache, each
`{type, id, bypass, ...}`; the schedule applies them to a track's notes
before the frames are computed, so playback, a render, a freeze and
`sounded` play what they make while the clips keep the notes as written, a
note played now and the audition are the notes as written, and no field of
theirs takes a lane. `daw effect add|remove|move|bypass` reach them by the
kind and as `tracks.T.midi_effects.REF`; see
[midi-effects.md](features/midi-effects.md). A note clip is
`{id, at, length_beats, loop_beats, loop_offset_beats, notes}` and owns its notes, each `{id, pitch, at,
duration, velocity}` with `pitch` a MIDI number (a name such as `C4` is taken
and stored as 60) and `at` from the clip's start. A clip's ID is unique in the
song and a note's in its clip; one that arrives without an ID is given the
next `clipN` or `nN`. A note sounds until its end or its clip's, and one that
starts before its clip, at a negative `at`, or at or after its end is kept and
does not play: a clip trimmed from either edge keeps the notes it passes.
`note.quantize` moves notes' starts onto the nearest line of a grid counted
from the clip's start, all the way or by a strength in percent, and leaves
their lengths; nothing else snaps a written position (see
[quantize.md](features/quantize.md)). `note.write`, `clip.add` with `text`
and `notes` with `text` write and read a clip's notes as note text, a token a
cell on a grid with checked bar lines and rows as voices, parsed and printed
by `aaw-model`'s `note_text` (see [note-text.md](features/note-text.md)). With
`loop_beats`, the notes of the clip's first so many beats play again and again
from its start until its end, the last repetition cut off there, a note held
across the loop's end cut there and one at or after it kept and not played;
the schedule unrolls the loop, so the engine plays what copies would play.
`loop_offset_beats` is how far into its loop a clip starts, what a looped clip
split inside a repetition or trimmed at its start keeps, a note sounding there
playing from the clip's start. An audio clip loops by the same fields, with
`length_beats` for how long; see
[looping-clips.md](features/looping-clips.md). A clip of any kind with
`active: false` is deactivated: it keeps its place and the song's length,
the schedule and the audio voices skip it, and `clip.active` sets it, as 0
does in the app (see [clip-activation.md](features/clip-activation.md)).
`instrument` is
null, which plays nothing, `{sampler: {pads, map}}`, `{synth: {...}}` or
`{device: {name, version, fields}}`, an instrument of the person's own (see
[custom-devices.md](features/custom-devices.md)): pads as below, and map
entries `{notes, pad, pitched}` naming a note or an inclusive range, which may
not overlap; a pitched entry repitches its pad from its sample's root note, or
from middle C (C4, 60) when the sample has none, to the note. The schedule gives a MIDI track's notes to its instrument as pitch,
velocity, start and note-off, and the sampler makes of them its pads' hits. The Synth plays them itself, every frame, from a patch of
oscillators with unison and wavetables, a filter a voice, envelopes, LFOs, a
modulation matrix, macros and a chain of effects of its own, whose fields a
track's lanes reach as `instrument.FIELD`; see
[synth.md](features/synth.md) and `daw describe synth`. A patch is that
mapping as a YAML file: twelve factory patches are built into `daw`, and
`daw patch save` writes the person's own to the workspace library,
`~/Music/AAW/library/patches/` (or `AAW_WORKSPACE`), the first folder of the
workspace, which `daw patch load`, `daw synth add --patch` and the browser
load into any song. A Standard MIDI file of one part is imported as a note clip
and a note clip exported as one; the file is not kept or linked, and its tempo
is not taken. See [midi-clips.md](features/midi-clips.md) and `daw describe midi`.

Pad: `sample`, `mode` (`one_shot` or `gate`), `gain_db`, `pan`, `transpose` in
semitones, `start_seconds`, `end_seconds`, `attack_ms`, `release_ms`, optional
`choke_group`, `reverse`, optional `source_bpm`, `stretch` (`repitch` or
`preserve_pitch`), and `mono` for downmixing.

Patterns are gone (D191): a drum part is a note clip on a MIDI track whose
Drum Rack, a sampler with `drum_rack: true`, maps the drum notes to pads. The
model refuses `patterns`, pads on a track and pattern clips; an audio track
written with `pads: {}`, as every one was until then, is read and written
without it. A song made before note clips that still holds them is converted
the first time it is read from its file, by `aaw_model::load` (every
command, the Python package and renders) and by the host's `Session` when it
opens a song or loads an outside edit: `aaw_model::convert` reads them from
the song's text (`aaw_model::legacy`), makes each such track a MIDI track of
the same ID whose Drum Rack holds its pads and each pattern clip a note clip
of the same hits, writes the song as it was to `song.before-drum-rack.yaml`
beside it and the converted song over it (D190). A pad named as a General
MIDI drum takes that drum's key, the rest the lowest free keys from C2 up; a
pad played with notes keeps a pitched range of them, and a hit its event
transposes plays a copy of its pad moved as far (`kick-2`), so every hit
sounds as it did. A pattern clip that repeats is a clip looped over the
pattern, unless a gated hit lasts past the pattern's end, which a loop would
cut, and then the repetitions are written out. A clip's `velocity_scale` is
rounded into its notes' velocities, 0.05 dB at most. Audio clips and an input
on such a track go to a track `ID-audio` after it with the same mixer, chain,
sends and lanes, which sums as one track did through a chain that is linear
(an equalizer, a filter, a delay, a reverb) and not exactly through a
compressor, and a sidechain keyed by the track no longer hears them. Such a
song given as text, to `aaw_model::parse`, `daw model` or a patch, is
refused with the reason, and so is a render's snapshot of one, which no
longer verifies. The fingerprints keep the keys the removal took out, so a
report written before it still verifies its song (`aaw_model::hash`).

Sections have unique `id`, `at`, `length_beats`.

Marker: `id` (unique among the markers; left out, the next free `mN`), `at` from
0, and `text`, up to 200 characters. A marker is a note the
person left at a beat while listening, with M in the app; it plays nothing and
is in no render, and the agent reads the markers with `daw marker list`, each
with the bar it is in, the section over it and the clips sounding there. An
empty list is not written, so a song without markers saves and fingerprints as
it did. See [listening-markers.md](features/listening-markers.md).

## Timing and audio semantics

All `at`, `duration` and `length_beats` values are quarter-note beats, whatever the
time signature: a bar of 3/4 is 3 beats, of 6/8 3 and of 7/8 3.5. Position zero
is the first downbeat. Strings such as `1/3` represent exact rational beats. Decimal
values are converted through their string representation. The scheduler computes
each absolute frame independently using round-half-up; it never accumulates rounded
step intervals. This differs from the older draft's bar.beat.fraction notation.

Velocity maps linearly to sample amplitude. A target note is relative to the sample's
explicit root note. Transposition and source-tempo matching use bandlimited repitch:
changing pitch changes playback duration, unless the pad or audio clip is stretched
at its own pitch ([time-stretch.md](features/time-stretch.md)); an audio clip's
`transpose` in a stretching mode is moved by the stretcher at its length
([clip-pitch.md](features/clip-pitch.md)). There is no sustain
loop or glide. The engine does not detect a sample's root note or tempo;
`daw samples analyze` measures them ([sample-analysis.md](features/sample-analysis.md)).

Gate note-off starts a linear release; natural sample end also fades. A note cannot
outlast its source. Choke groups are scoped to each track and release the previous
voice; use a common group for hats or monophonic bass. Very short releases can
still click on low-frequency material; longer releases may be needed on bass.

Mono pad pan uses equal-power gains; stereo pad and track pan use balance, preserving
center stereo levels. Mono conversion averages source channels. Tracks sum in
float64; master gain is `session.master_gain_db` unless a master `gain_db` lane
replaces it. Sidechain keys are the source track after its
inserts and before its gain, pan, mute and solo. Mute takes precedence over solo.
A grouped track's output enters its group early by the group's lead, its chain's
latency over its own group's lead, and every other track waits for the slowest
path, so the faders, sends, the outermost groups' outputs and return inputs share
one timeline; a grouped track's or group's sends are delayed to it. Session end is
finite and applies an explicit final fade; tails beyond it are discarded.

The 4× oversampled peak reported by the engine is an estimate, not a certified
true-peak measurement. An independent FFmpeg EBU R128/peak check can supplement these measurements.
Listening determines musical quality; these numerical checks do not.

## Playback and live editing

`daw play PROJECT --from BEAT` plays from any beat through the system's default
output, or the device `--output` names by part of its name; `daw audio-device list`
prints what the Mac has. The output is opened at the song's rate when the
device offers it, bit for bit the render, and else at the rate the device
runs at, the player's output resampled to it in the callback, so a song at
44.1 kHz plays through AirPods at 48. A host follows the Mac's default output
as it changes and opens a chosen device that comes back; `daw audio-device use` and
Settings › Audio in the app change its devices and buffer with the song still
playing ([audio settings](features/audio-settings.md), D135).
Samples already sounding at that position are picked up partway through; effects
start empty when the stream does and then run on, so a reverb rings through a
locate or a stop. `daw stop`, `locate` and `loop` move a running transport.

While a session host runs for a song (the Mac app has it open, or `daw host` or
`daw play` is running), every edit is a command to that host, from the agent or the
person. The transport bar’s editable BPM field sets `session.tempo`, or in a song
with a tempo lane the step the playhead is in, through this
same command path, including save and undo. The host validates it against the whole song, saves `song.yaml`, records it
in one undo history and change log with its origin, and plays it: levels, pans,
sends and the knobs automation can move glide to their new values over 5 ms, and a
change of structure, such as an added effect, fades through a 10 ms dip. Automation
written in the document is never smoothed, and a render reads only the saved values,
so playback from the start and a render are the same audio. With no host, the same
commands edit the file. [../engine/README.md](../engine/README.md) lists the commands
and describes the host; decisions D36 to D38, D41 and D44 record the choices.
The agent is asked to work in steps the person can watch, a part a command as
soon as it is decided, and a host whose agent sent nothing for five minutes
says so in the reply of its next edit, as `hint`
([watchable-steps.md](features/watchable-steps.md), D87).

`note.preview` is a transport command too: a note of a pitch, velocity and
length played now through a MIDI track's instrument, a Synth, a Sampler or
a real-time instrument of the person's own, and the track's chain, from where the stream stands, whether or not the song
plays, outside the timeline and the undo history and in no render.
`note.on` holds such a note until `note.off` lets go that pitch alone, the
typing keyboard's way, and while the track records they are taken into its
clip ([typing-keyboard.md](features/typing-keyboard.md)). A
Sampler's note is prepared by the host, as the same note in a clip would be,
and handed to the audio thread, which hands it back to be freed. With
`replace` the track's earlier previews are let go first, each through its
release, so one is heard at a time. The app's Synth panel sends it from its
keys, the piano roll as notes are drawn, clicked and moved, with `replace`,
and `daw synth audition --play` from the terminal. While the
transport stands still the stream is cut by nothing: the end fade and the
gate at the song's end apply only while it rolls, so a tail or a previewed
note is heard whole wherever the transport is. Told to roll on, as every host
but a `daw play` hosting for its own duration tells it, the player goes on
past the song's end until a stop: the transport moves over nothing there
(`Renderer::pass`) and renders as it does standing, so tails ring whole while
the playhead, the metronome and a take go on (D163).

The metronome is host transport state, initially off, outside the song and its
undo history. The player mixes its synthesized click after song processing,
at the renderer's audible timeline and current BPM, including on an empty song.
It follows playback, locate and loops, clicks on the note the time signature
counts with an accent on the first of each bar, and fades its monitoring level
over 5 ms when switched. The offline renderer never receives
it, so exports and stems contain only the song. See [metronome](features/metronome.md).

## Verification

`uv run pytest -q` drives the built `daw` and the Python tools; `cargo test` in
`engine/` tests each crate, including every device, the scheduler, the host's
commands and playback under allocation checking.

The model is held to what the Python model did when it was retired: for a generated
corpus of valid songs, broken copies and YAML edge cases, `tests/golden_model.json`
pins each document's canonical YAML and fingerprints, or its errors' locations, types
and messages, and the outcomes of generated `fmt` and `apply` edits. Fingerprints of
each earlier schema are pinned too, so reports from every engine still verify. The
published schema is checked against validation field by field. Generated songs in
every sample format are rendered whole, in other block sizes, as sections and as
single channels, and the results are held to each other.

Tests cover timing/fractions, schema errors, references, pitch, source-rate conversion,
choke groups, swing, gate release, block-size invariance, stems reconstruction,
clipping rejection, copied-asset portability/tamper detection, incremental index
updates, stable formatting, stale-edit rejection, section equivalence and track previews.
Effect tests cover filter and EQ responses, compressor curves, limiter ceilings and
latency, a true peak held, the clipper's ceiling, knee and latency, the de-esser's
shelf and range, the gate's attack, hold, release, hysteresis and key, a dynamic
eq band's movement and key, the overdrive's
curve and tone, the amp's gain, cabinets, folding and latency, the exciter's harmonics, level independence and band, pitch correction's notes, scales, speed, vibrato, drift and clean joins, delay echo timing, reverb
decay and seeding, each reverb space's onset, reflections, decay at each frequency, hold and echoes, block-partition invariance,
sidechain ducking and preview/stem equivalence. Routing tests cover pre/post-fader
sends, mute/solo, return stems and previews and section tails. Automation tests
cover envelope semantics, constant lanes rendering exactly as static values, sweeps and ramps,
latency-compensated timing, block-partition invariance and validation.
Perception tests use known tones, gain changes, silence, stereo polarity, changed
frequencies, localized arrangement edits, previews and tampered render artifacts.
Overlap tests use generated songs whose contests are known: two tones in one
band over some bars, a bass under a kick with and without a keyed compressor,
a group, a return and their tracks, a hit on the grid, and the pair's report
and picture through `daw`.
Reference tests use a generated song of a quiet and a loud half: its phrases as
sections, a mix with its sub 6 dB up reported by section, sections matched by
ID and by loudness, a file compared whole, a band one side lacks, and an AAC
file of which nothing is kept.

## What is not built

[backlog.md](backlog.md) lists it, in order. Each feature's own limits are in its
file under [features/](features/), and the app's in
[../apps/mac/README.md](../apps/mac/README.md).
