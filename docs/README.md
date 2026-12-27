# AAW docs

For a task, start with [AGENTS.md](../AGENTS.md): it routes music work and
development separately. The [project introduction](../README.md) covers setup.
[development.md](development.md) says how these files are kept.

| File | Holds | Tense |
|---|---|---|
| [music.md](music.md) | How to operate AAW; references loaded only for the current musical task | Do |
| [development.md](development.md) | How to change, test and document the software | Do |
| [concept.md](concept.md) | What AAW should be: the mission, the principles, everything the app does | Should |
| [backlog.md](backlog.md) | What is not built yet, in order, with an inbox for ideas | Next |
| [features/](features/) | One file per feature: its design before it is built, its reference after | Will, then is |
| [architecture.md](architecture.md) | How it is built: the parts, the song format, the semantics | Is |
| [decisions.md](decisions.md) | Why each choice for the whole project was made, numbered and never rewritten | Because |
| [completed.md](completed.md) | What was built, when, and what a person tried | Was |
| [images/](images/) | Pictures the README and docs show | — |
| [archive/](archive/) | Superseded documents, kept for history | — |

More exact than any of these, for what exists: `daw describe` prints the song's
schema and the authoring contract from the code, and
[../engine/README.md](../engine/README.md) and
[../apps/mac/README.md](../apps/mac/README.md) sit beside the code they describe.

## Features

Built:

| Feature | Covers |
|---|---|
| [metronome](features/metronome.md) | Playback monitoring click and its transport toggle |
| [manual BPM](features/tempo-control.md) | Editable session tempo in the transport bar |
| [tempo changes](features/tempo-changes.md) | A `tempo` lane on the master, steps that everything placed in beats follows, and `daw tempo` |
| [tempo follow](features/tempo-follow.md) | `daw tempo follow`: the tempo lane written from a song played live, so its bars are the session's |
| [warp markers](features/warp-markers.md) | An audio clip's `warp`, its file's seconds pinned to its beats, kept through edits, and `daw audio warp` |
| [tempo in the app](features/tempo-in-app.md) | The master's Tempo lane edited by hand, the tempo field setting the step at the playhead, Follow This Clip, and audio clips drawn through the steps |
| [warp markers in the app](features/warp-in-app.md) | The clip panel's warp editor: markers dragged, slid, added and removed on the waveform, Warp to Beats and Unwarp, and a warped clip drawn through its markers |
| [effects](features/effects.md) | Insert effects on tracks, returns and the master, sidechain compression, the limiter, delay, reverb, and sends to returns |
| [automation](features/automation.md) | Lanes for levels, pans, sends and effect parameters |
| [perception](features/perception.md) | `daw listen` and `daw compare` |
| [a stretch of sound as a picture](features/look.md) | `daw look`: part of a render or a file drawn on its bars, each stem with its clips, notes, waveform and spectrogram |
| [sample analysis](features/sample-analysis.md) | `daw samples analyze`, measured search filters, root-note warnings |
| [sound descriptors](features/sound-descriptors.md) | What a sample sounds like in seven numbers and five words, `daw samples search` sorted and filtered by them, `daw samples like`, and a category from the audio |
| [beat map](features/beat-map.md) | `daw samples beats`: a song's tempo and where it steps, beats, downbeats and phrases |
| [the downbeat model](features/downbeat-model.md) | Beat This! leading `daw samples beats`: the bars it hears, odd bars listed, corrections that hold |
| [a song's hits](features/song-hits.md) | `daw samples hits`: a song's or a stem's hits in one band, a kick's or a snare's, by bar and beat, with a picture |
| [notes from audio](features/transcribe.md) | `daw transcribe`: the notes a part plays, heard by Basic Pitch and placed on the beat map, as note text, a MIDI file or a note clip |
| [the drum groove as notes](features/drum-groove.md) | `daw transcribe --drums`: a drum part's kicks, snares and hats, the grooves its bars share and its fills, written as a drum track of its own hits |
| [the form of a song](features/form.md) | `daw samples form`: which bars are the same music, sections labelled and named, the key changes, and checks of the meter and the bars, with a picture |
| [words by bar](features/words.md) | `daw transcribe --words`: the words a voice sings by bar and beat, heard by Whisper, the doubtful stretches read again, the hook, and the chorus of the form named by its words |
| [sound and effects from audio](features/sound.md) | `daw samples sound`: each part's tone as `eq` bands, width by section, pumping with the kick, a reverb's decay and a delay's repeats from its tails, and its dynamics, checked on renders with known settings |
| [one analysis file](features/study.md) | `daw samples study`: every measure of a song and its parts in one `study.json` with each one's confidence, a table of the bars, the tuning, and a markdown summary |
| [key, chords and swing](features/key-chords-swing.md) | a sample's and a song's key, chords by beat and swing; `daw key`, a song's key and the transpose that puts a loop in it |
| [audio clips](features/audio-clips.md) | Parts of a file on a track, and the `daw audio` commands |
| [audio clips in the app](features/audio-clips-in-app.md) | A file dropped on the timeline, a clip moved, trimmed, faded and split there, the song growing to hold it, and the beat map on its waveform |
| [time stretch](features/time-stretch.md) | A pad or audio clip that follows the tempo at its own pitch |
| [timeline](features/timeline.md) | `daw timeline`: beats and seconds, end alignment, fitting the length |
| [join checks](features/join-checks.md) | `daw joins`: each join of an edited song, and the file's length |
| [export](features/export.md) | `daw export`: what is heard of the song, whole or a range, as a named WAV, AIFF, FLAC, AAC or MP3 file in `exports/` |
| [stems by family](features/family-stems.md) | `daw export --stems`: a WAV of each group or track family, with its share of the returns and without the master chain, checked to sum to the mix |
| [skills](features/skills.md) | Where a skill and its sounds live, out of Git, and what goes in one |
| [what every session is given](features/agent-context.md) | `SONG.md` in every project and the `AGENTS.md` that imports it, a project's own skills, the person's instructions and taste under the root's `.claude/rules/`, and what a session started in a project's folder or at the root has |
| [new and untitled projects](features/new-and-untitled-projects.md) | The app's launch on Untitled, File › New, Save As…, the project index, `daw projects`, `daw move` and `daw copy` |
| [the `.aaw` project file](features/project-file.md) | The file beside the song that the Finder opens with the app, named for the folder, with the project's ID; the folder's icon; the file type; the index matching by ID |
| [MIDI tracks and note clips](features/midi-clips.md) | Note clips that own their notes, the sampler as their instrument, the piano roll, and MIDI files of one part in and out |
| [the browser](features/browser.md) | Favorites, samples, instruments, effects and shared folders at the window's left |
| [the Sampler device](features/sampler-device.md) | A sample loaded onto an empty Sampler and shaped in its panel |
| [learning the CLI quickly](features/cli-discovery.md) | Short `daw describe` topics, `daw describe start`, `--help` with fields, and errors that say what to do |
| [the arrangement map](features/arrangement-map.md) | `daw map`: the song as a grid of tracks by bars, the same music under the same letter |
| [musical checks](features/musical-checks.md) | `daw check`'s warnings as objects with codes, the checks of the music, and `clip duplicate` laying copies in a row |
| [selecting several things](features/selection.md) | Clips copied by Option-drag, several pattern events and automation points selected, moved, copied and removed together |
| [the piano roll](features/piano-roll.md) | Writing notes by hand: previews through either instrument, the velocity lane, zoom up and down, a note's start, Option-drag copies, ⌘ off the grid and grids as note values |
| [the grid](features/grid.md) | The timeline's grid named in the transport bar and chosen in a Grid menu with ⌘1 to ⌘4, acting on the editor that has the keys; triplets, and Snap to Grid off |
| [watchable steps](features/watchable-steps.md) | The agent making the song a part at a time with a host running, each command as it is decided, and a hint in the next edit's reply after five minutes of silence |
| [time signature](features/time-signature.md) | One time signature for the song, `3/4` or `6/8`, typed in the transport bar or set with `daw`; positions stay quarter-note beats while the bars, grid, rulers, position, metronome, map, MIDI files and beat map count the meter |
| [the Synth](features/synth.md) | A polyphonic synthesizer as a MIDI track's instrument, its sound a patch in the song: the engine, `daw synth`, patches as files and factory patches, the panel, unison, wavetables and the patch's effects |
| [editing a range of bars](features/bar-ranges.md) | `daw range copy\|insert\|delete\|clear` across the tracks with the clips, audio, lanes and sections in a range, and a section duplicated, moved or removed with its content |
| [a time selection in the app](features/time-selection.md) | Beats dragged across tracks and groups, or along the ruler, and copied, cut, pasted over their whole length, duplicated and emptied with the keys |
| [export in the app](features/export-in-app.md) | File › Export Audio… (⇧⌘R): a sheet with the range as bars and beats from the selected clips, the format, rate, depth and level, writing into `exports/` through the bundle's `daw export`, with its measurements in a banner |
| [clips that loop](features/looping-clips.md) | A note clip or an audio clip whose content repeats until the clip ends, and `daw clip loop` |
| [the live analyzer](features/analyzer.md) | An effect that changes nothing and shows the sound passing through it: a strip in the device panel and a window with levels, loudness, spectrum, stereo field, spectrogram and waveform |
| [comparing with a reference](features/reference-comparison.md) | `daw reference`: a song kept as what good sounds like, as measurements in the workspace library; `daw compare RENDER --reference NAME`: the mix against it, whole and section by section, with the differences in words |
| [overlap between stems](features/masking.md) | `overlap` in `daw listen`: the pairs of stems with energy in the same band at the same moments, the band, how much of the time and where; `--overlap A B` for one pair by band and section, with a picture; each pair's change in `daw compare` |
| [a finer spectrum in numbers](features/spectrum-detail.md) | `spectrum_db`, the mix and each stem in 31 third octaves, and `tilt_db_per_octave` in `daw listen`; each stem's `resonances`, the peaks that stay while the notes move, as a frequency, a height and a `q`; `--section ID` for one section's; their change in `daw compare`, and the balance against a reference in third octaves |
| [translation checks](features/translation-checks.md) | `translation` in `daw listen`: what the mix, each band and each stem loses summed to mono and through a small speaker's band, 200 Hz to 8 kHz, with the largest in words; `--write-translation` for `mono.wav` and `small-speaker.wav` to hear; each loss before and after in `daw compare` |
| [dynamics in detail](features/dynamics-detail.md) | In `daw listen`: the mix's and each section's `loudness_range_lu` and loudest 3 s and 400 ms, from the analyzer's meter; each track's `hits`, how hard they land at its stem, through its group and in the mix; `effects`, what each compressor, limiter and clipper took off over the song and in each section, which the render's report now holds; each of them before and after in `daw compare` |
| [the overdrive](features/overdrive.md) | An `overdrive` effect: a distortion harder than the saturation's curves, with a drive, a tone after the curve, an output and a mix, each a lane target |
| [dynamic EQ bands](features/dynamic-eq.md) | A bell or a shelf of an `eq` with `dynamic_db`, whose gain moves while what it hears of its own frequencies, or of a `sidechain` key, passes its `threshold_db`: a harsh band cut only when the singer belts, a bass's low end only while the kick hits |
| [the amp](features/amp.md) | An `amp` effect: a guitar or bass amp, `clean`, `crunch`, `lead` or `bass` gain stages oversampled, bass, middle and treble, and a speaker cabinet from filters, `1x12` to `8x10`, that turns nothing up; `clean_below_hz` keeps a DI bass's or an 808's low end clean under it |
| [time alignment](features/time-alignment.md) | `daw align PROJECT A B`: how far two tracks of one source are apart and whether one is the other flipped, measured from the song as it plays (GCC-PHAT), and lined up as one undo step by a utility `align` holding the earlier one back by `delay_ms` and flipping the other; refused when the two share no clear offset |
| [reverb spaces](features/reverb-spaces.md) | A reverb's `space`: `diffuse` as before, `hall` with sparse reflections and a tail that builds, `room` with dense early ones, `chamber`, `plate` dense and bright at once, `spring` echoes that come round dispersed, `gated` held and cut, each a synthetic response from the seed |
| [pitch correction](features/pitch-correction.md) | A `pitch_correction` effect: one voice's pitch heard 100 ms ahead and moved onto the nearest note of a `scale` on a `root`, its centre onto the note, `drift_percent` of its slow wander and `vibrato_percent` of its vibrato kept, reached at `speed_ms`: at 0, 0 and 0 the tuning heard as an effect |
| [the exciter](features/exciter.md) | An `exciter` effect: the 2nd to the 8th harmonics of the band above `frequency_hz`, or below it, made from its analytic signal as a share of it at any level, `even`, `odd` or `both` and fuller as `drive_db` rises, added by `mix_percent` with nothing under the frequency changed; `band: below` makes a bass heard on a small speaker |
| [compressor characters](features/compressor-characters.md) | A compressor's `character`: `clean` as before, `vca` an RMS detector, `fet` harmonics growing with the reduction, `opto` a two-stage release that slows the longer it compressed, `vari_mu` a ratio rising with the level and even color; the color measured against the threshold or the signal's own peak |
| [modulation](features/modulation.md) | `tremolo`, `phaser` and `flanger` effects sharing one LFO, in Hz or locked to the song's beats with `rate_beats`, with a shape, a phase and a stereo phase; a tremolo at 180 degrees is an auto-pan |
| [the gate](features/gate.md) | A `gate` effect: what stays under a threshold turned down by a range, with an attack, a hold, a release and a hysteresis, filters on its detector and a `sidechain` key, for bleed, a pad that pulses with a hat and gated reverb |
| [the de-esser](features/de-esser.md) | A `de_esser` effect: the top over a frequency held at a threshold, by a range at most, as a moving high shelf or over the whole signal, with a switch to hear what it hears, and what it took off in the render's report and `daw listen` |
| [the clipper](features/clipper.md) | A `clipper` effect: a ceiling no sample passes, with a knee, a drive and oversampling, and what it took off in the render's report and `daw listen` |
| [a limiter that holds a true peak](features/true-peak-limiter.md) | `true_peak` on the `limiter`: the level between the samples read as the render's report estimates it, so that `ceiling_db: -1` is −1 dBTP |
| [listening markers](features/listening-markers.md) | A note the person leaves at a beat while the song plays, with M in the app, in a strip of the ruler; `daw marker list` giving the agent each one's bar, section, text and the clips sounding there; a row in `daw map`, and the markers the person left since the agent's last command in its next edit's reply |
| [time ruler](features/time-ruler.md) | The ruler's time strip under the bar numbers: the time from the song's start as a clock at the session tempo, its labels and ticks following the zoom, minutes zoomed out and tenths of a second zoomed in |
| [versions](features/versions.md) | The whole song kept under a name in `versions/`, saved with a bounce by `daw export --save-version`, restored as one undo step with the song as it was kept first; File › Save Version… and Revert To in the app |
| [returns in groups](features/returns-in-groups.md) | `returns[].group`: a return's output into a group, so the group's chain, fader and mute take the reverb with its tracks and an `all` group carries everything to the master; loops refused, latency lined up, Output ▸ in the return's header menu |
| [a track or a group dragged into a group](features/rows-into-groups.md) | A header dropped among a group's rows joins it and outside them leaves it, a group moving with its tracks; Move to Group ▸; `daw track move` and `daw group move` with `--group` |
| [the agent's questions in the panel](features/agent-questions.md) | The agent's questions with choices drawn in the conversation, one or several and Other, the answers sent back; a plan to approve or send back; a request the panel does not answer said in a line |
| [beats and sixteenths in the ruler](features/ruler-beats.md) | The bar strip labels beats, eighths and sixteenths as the zoom leaves room, `5.2` and `5.2.3`, in the meter's own beats and a triplet grid's thirds, the piano roll's ruler alike; a click there lands on what is shown |
| [finding one's way in the CLI](features/cli-navigation.md) | `daw --help` in sections, `daw describe batch`, `daw describe TOPIC.PART`, tested recipes, `daw audio-device` for the Mac's audio devices, and a line for every command, each held by a test |
| [the compressor and the limiter seen working](features/dynamics-meters.md) | While the song plays, the compressor's display of the level reaching it and leaving it with the reduction from the top and its threshold a line dragged up and down; a meter on the limiter and the clipper with the ceiling marked; the most taken off held as a number; a reduction bar on a folded device |

Proposed, in the order of Next in the backlog:

| Feature | Backlog |
|---|---|
| [the equalizer's output gain](features/eq-output.md) | Built |
| [effects dragged onto a track and along a chain](features/effect-drags.md) | Built |
| [a group's color for its tracks](features/group-colors.md) | Built |
| [selected rows' height dragged together](features/selected-rows-height.md) | Built |
| [tempo changes and warp markers](features/tempo-and-warp.md) | Items 1–5 built; ramps and meter changes Next 1 |
| [folders as a tree in the browser](features/browser-folders.md) | Built |
| [what makes the person wait](features/performance.md) | Built |
| [colors for tracks and clips](features/colors.md) | Built |
| [a track's height dragged](features/track-height.md) | Built |
| [names with spaces](features/display-names.md) | Built |
| [the Drum Rack, and patterns gone](features/drum-rack.md) | Built |
| [reverse-engineering a song](features/reverse-engineer.md) | Items 1–6 built; the rest Next 2 |
| [the agent panel](features/agent-panel.md) | Built |
| [the agent panel's look](features/agent-panel-look.md) | Built |
| [skills as slash commands](features/skill-commands.md) | Built |
| [a skill named anywhere in a message](features/skill-commands-anywhere.md) | Built |
| [files and clips in the conversation](features/agent-attachments.md) | Built |
| [`@` mentions](features/agent-mentions.md) | Built |
| [speaking to the agent](features/voice-input.md) | Built |
| [stem separation](features/stem-separation.md) | Built: `daw separate`; more splits, the app and a reference's stems are Later |
| [generated audio](features/generated-audio.md) | Built: `daw generate sound` and `daw keys`; whole songs and the app are Next |
| [the agent's engine for other people](features/agent-engine.md) | Later › Shipping |
| [groups within groups](features/nested-groups.md) | Next; proposed |
| [a song with no end to hit](features/song-length.md) | Next; proposed |
| [audio settings](features/audio-settings.md) | Built |
| [recording audio](features/recording.md) | Built |
| [freezing a track](features/freezing.md) | Built |
| [effect racks and instrument racks](features/effect-racks.md) | Built |
| [MIDI effects](features/midi-effects.md) | Built: an arpeggiator, a chord, a scale and a velocity before a MIDI track's instrument |
| [favorites](features/favorites.md) | Built: the browser's first section and `daw favorite`, one file in the workspace library |
| [devices anyone builds, to a spec](features/custom-devices.md) | Stage 1 built: the manifest, the `device` kind, the offline Python tier and `daw plugin`; the real-time tier, instruments and MIDI effects are Next |

## Archive

| File | Was |
|---|---|
| [idea.md](archive/idea.md) | The first statement of the idea; replaced by the concept |
| [spec.md](archive/spec.md) | The first specification, for a Python build that was not made this way |
| [plan.md](archive/plan.md) | The first build plan |
| [design-notes-2026-09-07.md](archive/design-notes-2026-09-07.md) | A first-principles review of the design before the MVP |
| [design-notes-2026-09-30.md](archive/design-notes-2026-09-30.md) | Ideas for the app, the workspace, memory, skills and devices |
| [Rust-Swift-Update.md](archive/Rust-Swift-Update.md) | The plan of the Rust and Swift rebuild, with each milestone's exit test |
| [new-features-2026-10-01.md](archive/new-features-2026-10-01.md) | What editing a finished song from timecodes needed |
| [2026-09-29-code-review.md](archive/2026-09-29-code-review.md) | A review of the automation pull request |

Conventions throughout: Ableton's vocabulary (session, track, clip, device, send,
return, automation), positions in zero-based quarter-note beats, and real units.
