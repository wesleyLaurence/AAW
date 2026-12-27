# Making music with AAW

Use `uv run daw ...` in this checkout, from its root or from a project's
folder under it. This guide is for operating existing capabilities; developing
them follows [development.md](development.md).

## Find the song and its state

A command's PROJECT is a project folder, its `song.yaml` or its `.aaw`. Use the supplied
path, or `uv run daw projects` to find open projects, the front window first.
For a new song, `uv run daw init projects/NAME` creates an empty project, in
4/4 unless `--time-signature 3/4` says otherwise;
`uv run daw describe start` is the dozen commands from there to a rendered song,
and the quickest way to learn the verbs. `daw describe recipes` lists the
others, the commands for a job in order with what each reply says, and the
table below names each beside its task; a test runs every one as written.

Run `uv run daw map PROJECT` to see the arrangement bar by bar: where each
track plays, the same music under the same letter, and `#` where two clips of a
track sound at once. Run it again after laying out clips, before rendering.
Run `uv run daw inspect PROJECT` before editing and `uv run daw status PROJECT`
for transport, host state and the person's selection. Use `daw get PROJECT PATH`
for just the objects needed. If a Rust command reports a new `project` path after
Save As, use that path from then on, including for Python commands.

## What the song and the person ask for

Every project has a `SONG.md` at the top of its folder. It is to the project
what `AGENTS.md` is to a code repository: read at the start of every session
on the song, short, and about what holds, not what happened.

| Section | Whose | Holds |
|---|---|---|
| Vision | The person's: suggest a change, never rewrite it | The idea, the feel and style, the references, what the song is for |
| Instructions | The person's: never edit it | Rules for this song alone: what not to touch, who it is for, how it is delivered |
| Direction | Both: keep it current | Where the song is heading: what is wanted next, what is unresolved, what the person liked and disliked that still holds |
| Decisions | Both | Settled choices and why |

- **Have it before the first edit.** The project's own `AGENTS.md` imports it,
  and Claude Code then puts its text in the session: at launch when the
  session started in the project's folder, and at the first file read in the
  project when it started at the root. A `daw` command is not a file read, so
  read `SONG.md` yourself when its text is not in the session yet.
- **No history.** No log, no dated list of sessions, no revision notes. A
  decision that is replaced is rewritten where it stands. What happened is the
  host's history (`daw changes`) and the conversation.
- **Nothing the tool prints.** Tracks, clips, tempo, sections and levels come
  from `daw inspect`, `daw map` and `daw status`.
- **About a page,** since every session reads it whole. Past that, propose
  what to cut; start no second file.
- **Say what you changed in it** at the end of a turn that changed it.
- **A project without one** was made before `daw init` and the app wrote it.
  Offer to write it with the person: from a `HANDOFF.md` or `brief.md`, keep
  the vision and the rules and decisions that still hold, and drop the
  revision lists.

The person's instructions for all their music are
`.claude/rules/instructions.md` at the checkout's root, and what agents have
learned of their taste is `.claude/rules/taste.md` beside it. Claude Code loads
both into every session started at the root or below it; read them first
otherwise.

- **Never edit the instructions.** They are the person's.
- **Taste is written with the person.** Each entry has its evidence and dates:
  "Keeps lead vocals dry and upfront. Evidence: asked to remove vocal reverb in
  two songs (2026-10-02, 2026-10-15)." Say what you would add at the end of a
  session, and write it when the person agrees. An edit the person made by
  hand may be an experiment or a fix for one song: ask whether it holds beyond
  this song before writing it down. What is true of one song goes in its
  `SONG.md`.
- **Where they differ:** the person's instructions, then `SONG.md`, then
  taste, then defaults. Say which one decided when it matters.

A skill is a workflow the person keeps for a kind of job. Skills for every
project are in `.claude/skills/` at the root, and a project's own in
`.claude/skills/NAME/SKILL.md` in its folder. Where the session started
decides what it has:

| Started in | Has | Lacks |
|---|---|---|
| The project's folder, `cd projects/NAME && claude` | The root instructions, the person's two files and the root's skills from the folders above; `SONG.md` at launch; the project's skills as commands; a conversation list of this project alone (`claude --resume`, `claude --continue`); PROJECT is `.` | Other projects, which are outside the session's folder: reading one asks first, and `claude --add-dir` on the checkout or the other project grants it |
| The checkout's root | Every project in reach, to reuse a sound from another song or compare two mixes | A project's skills, which Claude Code does not load from a folder Git ignores: read the name and description at the top of each `SKILL.md` under the project's `.claude/skills/`, and the body of one that applies. One conversation list for every song |
| The app's agent panel (View › Agent) | What a session in the project's folder has, the checkout attached, and ahead of each message the start position, the loop, the selection and what the person changed in the window since the last turn; `daw` commands on the project run without asking, and the project's conversations are listed in the panel's menu ([the agent panel](features/agent-panel.md)) | Anything that is not `daw` on the project is a card the person answers, so say in words what is needed outside the project before asking for it |

## Edit together

Prefer commands such as `set`, `clip move`, `note add` and `effect add`.
A running host (the Mac app, `daw host` or `daw play`; status reports `host: true`)
shows and plays edits as they land and keeps one undo history with their origin.
Without a host the commands edit the file, but undo/history require a host.
Read `daw changes PROJECT --since REV` for changes since a known host revision.
Give `daw batch PROJECT FILE` a `--label` describing the musical edit;
`daw describe batch` lists every op a batch file takes and its keys.

With a host running, work in steps the person can watch. Make the song a part
at a time: a sound found and imported, a track added, a clip and its notes,
each a command as soon as it is decided, so it appears on the timeline and in
the activity as it is made and the person can say what they think before the
next. Read the song once, then start placing; plan the next part while the
last one plays. Do not plan the whole song and then run everything at once. A
batch is one musical edit, a phrase with its variations, not the song held
back until it is finished. A host whose agent sent nothing for five minutes
says so in the next edit's reply, as `hint`.

The person leaves markers while they listen: M in the app drops one where the
song is playing, with a few words if they want, "too busy" or "love this". Run
`uv run daw marker list PROJECT` when they say "here", "this bar" or "my
markers", and when an edit's reply carries `new_markers`: each marker comes
with the bar it is in, the section over it and the clips sounding there, and
`daw map` shows them as a row. A marker dropped while the song played is a
moment after what was heard, so read what led into it too, and ask when it
could mean either. Answer a marker by changing the music or by saying why not,
and remove it in the same batch as the edit that answers it (`{"op":
"marker.remove", "markers": ["m1"]}`), so that one undo brings both back;
leave one that asks for nothing and keep what it marks. `daw marker add
PROJECT AT --text TEXT` leaves one of your own, to point the person at a bar.

`inspect` returns `project_sha256`; use it with `daw apply PROJECT PATCH --expect SHA`
when a merge patch is needed. Objects merge, arrays replace, and null removes a
field. Raw file changes are possible, but a host records them as external edits.

Positions are zero-based quarter-note beats; use fractions such as `1/3` for
triplets. A grid of `1/4` means sixteenth notes.

## Load detail when needed

Use `uv run daw COMMAND --help` for syntax and the fields a command takes.
`daw describe TOPIC` says what a topic's fields mean and gives each field's path,
range and default on one line; `--schema` adds the JSON Schema when it is
needed. `daw describe` lists each topic's parts and size, and `daw describe
TOPIC.PART` prints one part, `effects.compressor` or `batch.clip`, where the
whole topic is more than the step needs. The commands below also use the `uv run` prefix; read only the topics
the operation needs. A refused edit names the field it meant and the fix.

| Task | Read or do |
|---|---|
| Find sounds | `daw describe samples`: `daw favorite list` first, what the person keeps at hand; `daw samples search` by name, sorted and filtered by what a sample measures as (`--sort punch`, `--short --bright`, `--max-decay 300`), and `daw samples like SAMPLE` for the nearest to one chosen; `daw samples analyze --all` measures the library once; filenames are hints, and a measurement is not a listen |
| A loop in the song's key | `daw describe samples.key`; `daw key PROJECT` for the key of what the song plays, `daw samples search --measured-key KEY --key-within 2` for loops near it, and `daw key PROJECT --sample LOOP` for the `transpose` and `source_bpm` to place it with; `daw samples chords FILE` for a song's chords by bar, and `swing` in `daw samples analyze` and `beats` for a groove's; the key is least certain by a fifth and between a key and its relative |
| Use a sound | `daw samples import` copies it into the project; import compressed audio before measuring it |
| A recording's bars, where the downbeat is in doubt | `daw describe beats.model`; `daw samples beats FILE` and read `model`, `odd_bars` and `downbeat.uncertain_bars`; write a `--click` audition where they say so, and give `--downbeat TIME` for each place the bars are wrong |
| Where a recording's drums hit | `daw describe beats.hits`; `daw samples hits STEM --band kick --picture OUT.png` on the drums stem from `daw separate --split stems`, each hit by bar and beat with its level; read the picture before placing anything against them |
| A recording's sections and key changes | `daw describe beats.form`; `daw separate PROJECT SONG --split stems` first, then `daw transcribe SONG --words` when it is sung, then `daw samples form` on the song's sample in the project, `--picture OUT.png` to read it: sections labelled A, B, A′ and named, each section's key and `key_changes`; read `checks` and `warnings` before trusting the bars, and say the names are guesses until the words or the person confirm them (`named_by` says whether the words named them) |
| How a recording's parts sound | `daw describe beats.sound`; `daw separate PROJECT SONG --split stems` first, then `daw samples sound` on the song's sample, `--picture OUT.png` to read it: each part's tone as `eq` bands, width by section, `pumping` with the kick (and `in_the_mix`), its tails' `decay_seconds` and `echoes`, its dynamics; `--against STEM` with a made part's render stem for the eq and dynamics that move it toward the record's; say each is an estimate until heard |
| Everything measurable about a recording at once | `daw describe beats.study`; `daw separate PROJECT SONG --split stems` first, then `daw samples study` on the song's sample: one `study.json` of the grid, key and chords, tuning, words, form, each part's notes, the drum groove, the sound and the master, each with its state and confidence, the bars side by side, and `study.md` to read; correct the beat map with `daw samples beats` and run it again; say each figure is an estimate until heard |
| A recording's words by bar | `daw describe beats.words`; `daw transcribe SONG --words` on a song `daw separate` took apart (it reads the vocals part), `--lyrics OUT.txt` for a sheet to read: lines with bar, beat and time, `hook` and `repeats`, what was read again; read `warnings` (the lead voice only, loud stretches with no words) and say the words are Whisper's until someone listens along |
| The notes a part plays | `daw describe beats.transcribe`; `daw transcribe STEM --line --text` on the bass or a lead from `daw separate --split stems`, without `--line` for chords; `--project SONG` with the stem's audio clip, `tracks.T.audio.N`, adds a note clip where it plays; read `sure`, `octave_doubt` and the text, and say they are estimates until heard |
| A drum part's groove | `daw describe beats.drums`; `daw transcribe STEM --drums --text` on the drums stem from `daw separate`: kicks, snares and hats, the grooves its bars share and its fills; `--project SONG` with the stem's audio clip adds a drum track of its own hits, a looped clip a groove; read `grooves`, `differs` and `unnamed` (toms and cymbals are not written), and say they are estimates until heard |
| A song's vocals, instrumental or stems | `daw describe separate`; `daw separate PROJECT SOURCE` for an a cappella and an instrumental, `--split stems` for drums, bass, vocals and the rest, each a sample in the project, `--tracks` to lay them under the source; `daw separate models` says what is downloaded, and a measurement is not a listen |
| A song to sample from | `daw describe generate.plan`; `daw generate plan "PROMPT" --seconds S --out plan.json` at no cost, its chunks edited (a section's length in bars at the song's tempo, its lyrics, its styles), then `daw generate music PROJECT --plan plan.json`, or `daw generate music PROJECT "PROMPT" --seconds S`; always with a length, after `--estimate`, within the agent's budget. Nothing is placed: cut it into audio clips on the reply's `beat_map.bars` with `daw audio add --source-start-seconds --source-end-seconds`, fitted with `--source-bpm` |
| A sound the library lacks | `daw describe generate`; `daw generate sound PROJECT "TEXT" --seconds S`, or `--bars N --loop` for a loop at the song's tempo, makes it with ElevenLabs at the person's own key and imports it as a sample, placing nothing; `--estimate` first, within the agent's daily budget; without a key the person enters one with `daw keys set elevenlabs`; a prompt names no artist, and a measurement is not a listen |
| Pitched or gated samples | `daw describe sampler`; confirm root octave with `samples analyze` or import `--root-note auto`; resolve `daw check` root warnings |
| MIDI notes and instruments | `daw describe midi`; a phrase, a variation of it and a looped part are `daw describe recipes.phrase` |
| A synthesized sound | `daw describe synth`; start from a factory patch with `daw synth add TRACK --patch NAME` (`daw patch list`), hear it with `daw synth audition`, keep it with `daw patch save` |
| Effects, groups or return buses | `daw describe effects`; a drum bus is `daw group add PROJECT drums --tracks kick,snare,hats`, with effects, a level and sends of its own; a return goes into a group with `daw set PROJECT returns.R.group G`, so the vocals' reverb follows the vocals' fader; step by step in `daw describe recipes.drum-bus`; a chain worth keeping is `daw rack save PROJECT tracks.T NAME`, and `daw rack load` adds it to a chain in any song (`daw rack list`); track stems include inserts but exclude return contributions and master effects; groups and returns have separate stems, and a grouped track's stem is before its group |
| Automation | `daw describe automation`; give automated effects an `id` and ramp levels over a few milliseconds |
| Repeat, insert, remove or empty whole bars across the tracks | `daw range copy\|insert\|delete\|clear` and `daw section duplicate\|move\|remove --with-content`; `daw describe edit` under `ranges` |
| A mix pass: what to change found in a render and checked after | `daw describe recipes.mix-pass`: `check`, a render, `listen` and one pair's `--overlap`, an eq bell from a resonance, a render again and `compare`; [Check and hand off](#check-and-hand-off) says how to read them |
| The person's markers | `daw describe recipes.markers`: `daw marker list`, an answer and the marker's removal in one batch, a marker that asks for nothing kept |
| Finished-song edits from timecodes | `daw describe edit`, `beats`, `joins` and `export`, each before its step, and `daw describe recipes.finished-edit` for the commands in order; follow the person's own skill for the kind of edit when one is listed, at the root or in the project |

## Check and hand off

Run `daw check PROJECT` before rendering and read each warning's code
(`daw describe check`); investigate edits with a short section or isolated
track render. Full mixes point from `renders/latest.json`; previews use
`renders/latest-preview.json`. `renders/` keeps the newest three full renders
and three previews, so export a render that is to be kept; `daw export
--save-version` also keeps the song it was cut from, which `daw version
restore` brings back (`daw version --help`). Stems to deliver, each family
with its share of the returns, unlimited and checked to sum to the mix, are
`daw export --stems` (`daw describe export.stems`). `daw listen` and
`daw compare` measure audio; do not claim listening when only numerical
analysis was performed
(`daw describe listen`). A render's `overlap` names the pairs of stems that put
their energy in the same band at the same moments; `daw listen RENDER --overlap
A B` reads one pair by band and section, and `daw compare` says what an edit did
to it. A pair is an observation, not a fault: say which pair and band before
choosing what gives way. `spectrum_db` is the mix and each stem in third
octaves, and a stem's `resonances` are its peaks that stay while the notes
move, each with the `freq_hz`, `prominence_db` and `q` an `eq`'s bell takes;
read `could_be_note` before cutting one, and `daw compare` afterwards for how
far it fell. `translation` is what the mix and each stem lose in mono and on a
small speaker, with the largest in `observations`: a low end that cancels, a
bass a phone will not play. `daw listen RENDER --write-translation` writes
`mono.wav` and `small-speaker.wav` for the person to play; a loss can be
meant, so say what was found before narrowing or driving anything.
Before setting a compressor, a limiter, a clipper, a de-esser or a gate, read `effects`, what each
one took off in each section, and a track's `hits`: `punch_db` is how hard its
hits land at its stem and `punch_in_mix_db` in the mix, so a kick that hits at
its stem and not in the mix is covered, and an attack that is too fast shows
as `punch_db` falling in `daw compare`. The mix's `loudness_range_lu`,
`max_short_term_lufs` and `max_momentary_lufs` are what a master is held to.
A master limiter that takes several decibels at the drums' hits turns the
whole mix down at each one; a `clipper` before it, its ceiling a few decibels
under the peaks that reach it, cuts those peaks off instead and leaves the
limiter less to do (`daw describe effects`). It distorts what it cuts, so read
its `fraction_over_1db_reduction`, which should stay near zero, and have the
person hear it.
A compressor's `character` is its kind: when unsure, try `fet`, then `opto`,
then `vari_mu` on a vocal; `opto` for a vocal or bass that should sit steady;
`vari_mu` with slow times, driven hard, for glue and a valve's tone; `vca` for
even control of dense material (`daw describe effects.compressor`). Have the
person hear the change, as the color is part of the choice.
A part recorded straight in (DI) wants an `amp`: a bass at `voicing: bass`
with `clean_below_hz` near 100, so the clean DI keeps the low end, in phase,
under the amp's grit (a `mix_percent` under 100 cancels the lowest notes
instead); the same on an 808 keeps its sub clean; a guitar at `clean`,
`crunch` or `lead`, its cabinet `matched` unless the part asks for another.
It also roughens a synth bass or a lead. Driven, it comes out near full
scale: set `output_db` for the level, and shape it with `bass_db`, `mid_db`
and `treble_db` (`daw describe effects.amp`). Have the person hear it.
Two tracks of one source, two microphones on a drum, overheads against a
close mic, a DI and its amp on two tracks, are lined up before anything else
is done to them: `daw align PROJECT A B` measures how far apart they are and
whether one is flipped, and holds the earlier back and flips the other in a
utility `align`. It refuses two parts that share no clear offset; read it
first with `--dry-run`, and with `--section` where both play.
An `exciter` makes a part clearer without turning it up: its harmonics
over `frequency_hz` (2000 to 8000 for a vocal's or a mix's top) at
`mix_percent` 50, more for presence; `harmonics: even` is smoother, `odd`
edgier. On a bass or an 808 that small speakers lose, `band: below` with
`frequency_hz` near 100 and `mix_percent` up to 100 adds its upper harmonics
and leaves the sub as it was; keep `odd` or `both`, as `even` alone is heard
an octave up (`daw describe effects.exciter`). Have the person hear it.
A `pitch_correction` first on a vocal (or a bass line, or a solo; never
chords or a mix) moves its notes onto the song's scale: give `root` and
`scale` when the key is known, or leave it `chromatic`. The defaults only
bring notes onto pitch and keep the voice's own movement; `speed_ms: 0`,
`vibrato_percent: 0` and `drift_percent: 0` are the tuning heard as an
effect. Fix only what the person hears as off: a correction of more than a
semitone is heard as a change of voice (`daw describe
effects.pitch_correction`). Have the person hear it.
A `de_esser` on a vocal, after its compressors, turns its esses down: set
`frequency_hz` where they are and the threshold about 15 dB under the peak of
what reaches it, then read its `fraction_over_1db_reduction`. A few percent to
a tenth of the time is the esses; much more is the voice's top.
A `gate` turns down what stays under its threshold: a tom's ring or a close
mic's bleed between hits (threshold a few dB under the hits, a
`detector_highpass_hz` over the kick's bleed), a pad keyed by a hat
(`sidechain`) to pulse with it, or a reverb on a return keyed by the snare for
gated reverb. Edit the clip instead where the bleed is in a few places.
A reverb's `space` is its kind: go through `hall`, `room` and `plate` until
one sets the part off; a `plate` sits in the track, on a vocal or a snare; a
`room` (0.3 to 1 s) places a part in a real space; a `hall` (2 s and more) is
big and smooth behind it; a `chamber` is warm and dense; a `spring` is ratty
on a guitar or a dub; a `gated` one (0.2 to 0.5 s) is the 80s snare without a
gate. `decay_seconds` is 1.5 unless given in every space, so set it for the
space (`daw describe effects.reverb`). Have the person hear the choice.
A band of an `eq` with `dynamic_db` cuts only while its frequencies are loud:
a singer's harsh band only where they belt (a bell, `dynamic_db` −4 to −8,
`threshold_db` a few dB under that band's belted peaks), or with the eq's
`sidechain: kick`, the bass's low end only while the kick hits. Read how far it
moved in `daw listen`'s `effects`.
Motion on a part that sits still: a `tremolo` with `rate_beats` (1/2, 1/4)
moves on the song's beats wherever it plays from; at `stereo_phase_degrees`
180 it is an auto-pan, which widens a mono keys part or a sparse beat. A
`phaser` or a `flanger` at a slow rate thins a dark part so it cuts through;
keep their `mix_percent` near 50 for the notches, lower for less. Use these
rather than lanes drawn on a utility's gain or a pan.
A limiter holds the samples, and the mix's `estimated_true_peak_dbtp` passes
its ceiling. For a file that is to be encoded or streamed, set `true_peak:
true` on the master's last limiter with `ceiling_db` the true peak wanted,
−1 as a rule, instead of lowering the ceiling by guess or the whole export
with `--peak`; the render's report then reads at or under it.
When the question is whether something is wrong rather than how much, look:
`daw look RENDER --bars 19-21 --track drums --track bass` draws that stretch
with each stem's clips, notes, waveform and spectrogram, and prints the
picture's path to open (`daw describe listen.look`). Look at an edit's edges, a
tail, a layered hit or a riser before saying it is right, close in, and take
the numbers for the fix from the song and the measurements, not the pixels.
When the person names a song as what the mix should sound like, keep it with
`daw reference add FILE --name NAME` and read `daw compare RENDER --reference
NAME` for how the mix differs from it, by section (`daw describe reference`);
its lines are differences, not faults, so say what was found before changing
the mix toward it.
For finished-song edits, check rendered joins with `daw joins` before export;
read `daw describe export` when delivering a named file.

Keep the editable project, selected source hashes, stems and render report with
demos. Keep song-specific automation inside the ignored project directory.
Report the result, artifact paths and uncertainties. Bring the project's
`SONG.md` up to date where the session changed where the song is heading or
what is decided, without copying state the CLI can read, and say what you
changed in it.
Audio, the sample database and environments stay out of Git; no upload is required.
