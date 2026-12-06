# Warp markers — implemented 2026-12-05

Status: implemented; item 4 of [tempo changes and warp markers](tempo-and-warp.md#4-warp-markers).
Dragging markers in the app is the next item,
[both in the app](tempo-and-warp.md#5-both-in-the-app).

## What

An audio clip's `warp` pins seconds of its file to beats of the clip, and
the clip is stretched between them, so a song that drifts or changes tempo
plays on the grid. `daw audio warp` writes the markers from the file's beat
map, or adds, moves, removes and clears them one at a time.

```yaml
- sample: song
  at: 64
  stretch: preserve_pitch
  warp:
  - {beat: 0, seconds: 12.402}
  - {beat: 16, seconds: 22.718}
  - {beat: 32, seconds: 32.961}
  - {beat: 48, seconds: 43.390}
```

## Why

The person's edits and mashups start from finished songs, and not every song
keeps one tempo ([tempo and warp](tempo-and-warp.md#why)). `daw tempo follow`
lays the grid on such a song; warp markers do the other thing, and lay the
song on a grid: a live song under a studio song at the studio song's tempo, a
sample from a record not played to a click looped on the grid, or one late
hit pinned back onto its beat.

## Design

**In the song.** `warp` is a list of at least two markers `{beat, seconds}`:
the beat counts from the clip's `at` and may be negative, a marker before
the clip's start, and the second is of its file. Beats and seconds both rise
from one marker to the next. Between two markers the clip plays at the one
speed that takes each to its beat; before the first and after the last, the
nearest pair's speed holds. The beats are the song's, so the time they play
at comes from the tempo map: a warped clip follows a tempo lane too.

- `source_start_seconds` is the second the markers give beat 0, which the
  model sets; one written that differs by more than a millisecond is refused,
  naming `daw audio trim`, and markers that put beat 0 before the file's
  start are refused.
- `source_bpm` must be null: a clip with one is the case of two markers at
  one speed.
- `transpose` needs `stretch: preserve_pitch` or `preserve_formants`, since a
  repitched transpose makes the clip shorter and its beats are pinned. With
  either, each stretch keeps its pitch; with `repitch`, each plays faster or
  slower with its pitch, as a record nudged.
- `source_end_seconds` is in the file, as for any clip; the clip's length in
  beats is the beat its markers give that second.
- A song with a warped clip is `schema_version: 3`, which an engine that
  knows only 1 and 2 refuses. A song without one saves as before.

**The engine** plays a warped clip as a part a stretch
(`AudioClip::warp_parts`): each part a clip from one inner marker to the
next, with the `source_bpm` that stretch plays at, so it is prepared and
follows the tempo as any clip with a tempo of its own does, a part across a
tempo step split again at the step. A part after the first starts 5 ms
before its marker and fades in over that, and the one before fades out over
the same, as the parts at a tempo step cross over. A loop repeats the warped
content: each repetition is the clip from where it is in the loop, its
markers moved by as many beats. A render's report names the stretcher.

**Edits keep the markers.** A split gives both halves every marker, the
right half's moved by the split's beat; a trim of the start moves them as
far as the start moves, and a trim back brings the audio before it back
through the markers before the start; `audio.cut`, `range.delete` and the
other range verbs cut through `split`, and a join makes two halves of a
warped clip one when their markers are one warp. A move or a copy keeps them
as they are, since they count from the clip's start.

**Commands.**

```sh
uv run daw audio warp PROJECT tracks.b.audio.0 --to-beats                 # a marker a downbeat
uv run daw audio warp PROJECT tracks.b.audio.0 --to-beats --by beat       # a marker a beat
uv run daw audio warp PROJECT tracks.b.audio.0 --to-beats --from-bar 17   # the file's bar 17 on the clip's start
uv run daw audio warp PROJECT tracks.b.audio.0 --add 32 --seconds 32.961
uv run daw audio warp PROJECT tracks.b.audio.0 --add 32                   # pins the second playing there now
uv run daw audio warp PROJECT tracks.b.audio.0 --move 32 --seconds 32.95
uv run daw audio warp PROJECT tracks.b.audio.0 --remove 32
uv run daw audio warp PROJECT tracks.b.audio.0 --clear                    # unwarped again
```

`--to-beats` measures the file's beat map (`daw samples beats`) and pins
each downbeat, or with `--by beat` each beat, to the clip's bars: the file's
bar N on the clip's beat 0 and bar N + k on its bar k, a bar of another
length in the map spread over one of the song's bars, with the beats of each
bar evenly through it. N is `--from-bar`, or the first downbeat the clip
plays, no more than 50 ms before its start; the clip then starts on that
downbeat, and `start_moved` says how far its start moved in the file. Every
bar of the map is pinned, those before N before the clip's start. The reply
adds `by`, `from_bar`, `starts_at_seconds`, the clip's `odd_bars` counted
from 1 at N, and the beat map's file and analyzer.

The rest are the host's `audio.warp`. A clip without markers is first given
the two its playing implies, at its start and at its end (or four beats on
when its file's length is not known), its `source_bpm` in them and gone, so a
marker added at the second playing there changes nothing it plays. `--add`
refuses a beat with a marker, `--move` and `--remove` name the beats there
are, a warp left with fewer than two markers is refused in favour of
`--clear`, and `--clear` leaves the clip at its own speed from the same
second. Every reply but `--clear` gives `markers`, how many, and
`stretches`: `count`, and the eight `furthest` from the file's speed, each
with its `beat`, `seconds`, `speed` (seconds of the file a second of the
song plays) and `percent`. In a batch: `audio.warp {clip, markers: [{beat,
seconds}], add: {beat, seconds}, move: {beat, seconds}, remove, clear}`.
`daw tempo follow` refuses a warped clip: clear it first.

**Checks.** `daw check` warns of a stretch more than about 8% faster or
slower than its file at any tempo it plays at (`warp-audible`), by the
marker it starts at, and of two markers closer than a sixteenth note
(`warp-markers-close`). The `stretch-audible` and `stretch-without-tempo`
warnings leave a warped clip to these.

**Python.** `timeline.py` places a warped clip's parts as the engine does
(`warp_parts`, `warp_seconds`, `warp_beat`), so `daw timeline`, `daw joins`
and the regions read from it follow the markers; `daw transcribe --project`
places the notes of a warped clip on the song's beats through them, and
`daw key` weighs one by the speed it starts at.

## Done when

- A generated live song, an intro, 32 beats at 120 then 150 and each beat
  off by up to 8 ms, warped a marker a beat into a session at 128, renders
  every beat within 2 frames of the grid, and within 5 ms stretched at its
  pitch; warped a marker a bar, every downbeat; looped, each repetition's;
  under a tempo lane with steps inside its stretches, every downbeat
  (`aaw-engine/tests/warp.rs`).
- Split, trimmed back and forth, cut with `audio.cut` and `range.delete`,
  and joined again, it renders the same beats; markers are added, moved,
  removed and cleared through the host, a marker added to an unwarped clip
  with `source_bpm` changes nothing it plays, and the tempo does not follow
  a warped clip (`aaw-host/tests/warp.rs`).
- The song played live of the tempo follow tests, with its pickup, step and
  band's drift, warped `--to-beats` into a session at 128 and rendered, has
  every downbeat measured by `daw samples beats` within 5 ms of the grid,
  split or not, and `daw check` warns of its stretch at 150
  (`tests/test_warp.py`).
- A clip with `source_bpm` renders as before: every render comparison of the
  existing tests holds.

## Decisions

- **A warped clip plays as parts, one a stretch, each at one ratio.** The
  design had Signalsmith fed a changing ratio and Rubber Band given the
  markers as a key-frame map. A part at one ratio is what both stretchers'
  prepared path already makes, and a part per stretch reuses the crossing
  over that a stretched clip across a tempo step has (5 ms before the step),
  so a warped clip under a tempo lane is the same machinery twice. Rejected:
  a changing ratio, a second path through each stretcher for one feature.
  The cost is a stretcher join at each inner marker, which `daw check` warns
  of when markers are closer than a sixteenth.
- **Both halves of a split keep every marker.** The design had the right
  half take those after the cut. A half needs two markers to have a speed,
  and the markers before a clip's start are what a trim back plays, so each
  half keeps them all, counted from its own start; two halves whose markers
  are one warp join again. Ableton's halves keep theirs too.
- **The model sets `source_start_seconds` from the markers.** Two fields
  that must agree are kept so by the model, as the host keeps
  `session.tempo` with the tempo lane; a different second written by hand is
  refused rather than one of the two silently winning.
- **A repitched transpose is refused on a warped clip.** It plays the file
  faster and the clip shorter, which would move every pinned beat. Rejected:
  scaling the markers' beats by it, which would no longer be the markers
  written.
- **`--to-beats` pins bar to bar, as `daw tempo follow` does.** The file's
  bar N + k goes on the clip's bar k whatever the map counted in it, so the
  song stays on the bars; an odd bar is listed. Rejected: counting the map's
  beats, which would leave every bar after an odd one off the grid. The
  clip's beat 0 is a downbeat, so a free intro before it is before the
  clip's start, which a trim back brings in.
- **An unwarped clip is first given two markers from its own playing.** A
  marker added to it then changes nothing else it plays, as Ableton's warp
  turned on keeps a clip where it is.

## Limits

- The app draws a warped clip's waveform at the speed it starts at, and its
  markers are not yet drawn or dragged
  ([both in the app](tempo-and-warp.md#5-both-in-the-app)).
