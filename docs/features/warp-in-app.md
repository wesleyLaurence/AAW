# Warp markers in the app — implemented 2026-12-05

Status: implemented; the warp half of item 5 of [tempo changes and warp
markers](tempo-and-warp.md#5-both-in-the-app), after the tempo half
([tempo in the app](tempo-in-app.md)). The markers in the song and `daw audio
warp` are [warp markers](warp-markers.md).

## What

The person warps an audio clip in the app, as the agent does with `daw audio
warp`:

- **The clip panel's warp editor.** Selecting an audio clip shows its file's
  waveform along the song's bars to the right of its settings, as it plays:
  the clip's part lit and the rest of the file dim, the file's beat map at the
  foot, and the clip's warp markers as flags in a strip over it, each with a
  line down the waveform. A line over the editor says what the clip plays,
  with Warp to Beats and Unwarp beside it.
- **A marker dragged** along the editor moves it to another beat with its
  second of the file, the audio stretching either side of it, on the grid or
  with ⌘ off it, as Ableton's warp marker moves. **With Shift** the audio
  slides under the marker instead: another second is pinned to its beat.
- **A double-click** adds a marker: on a beat of the file's beat map when one
  is within a few points, pinning that beat where it plays now, so it can be
  dragged onto a bar line; elsewhere on the grid, pinning the second playing
  there. A double-click on a marker, Delete with one selected, or Delete Warp
  Marker in its menu removes it.
- **Warp to Beats** runs `daw audio warp --to-beats`, a marker on each of the
  file's downbeats; **Unwarp** takes the markers away. Both are in the editor's
  line and its menu, and under Warp ▸ in one audio clip's menu on the timeline.
- **A warped clip on the timeline** draws its waveform and its beat map's
  beats through its markers, with a small mark at the top of the waveform
  where each one is.

## Why

The song holds warp markers and `daw audio warp` writes them, but the person
could neither see them nor move one in the app, and a warped clip's waveform
was drawn at the speed it starts at ([warp markers](warp-markers.md#limits)).
Lining up a song that drifts is done by eye and ear, one late beat at a time.

## Design

**The editor** (`WarpEditor.swift`) is an AppKit view in the detail panel
where the note clip's piano roll is, its geometry `WarpLayout`: the song's
beats across it from the clip's start to its end when the clip is first
shown, ⌘-scroll or a pinch zooming about the pointer and a scroll moving
along the file. Its grid is its zoom's: the sixteenth, the eighth, the beat,
the bar, or bars doubling, the finest with lines 12 points apart.

**Where the file plays** is `ClipTime` (`TempoMap.swift`), which the timeline
draws with too: through the tempo's steps for a clip at its own speed, its
`source_bpm` for one that follows the song's, and for a warped one
`WarpMap`, the markers as the engine reads them, each stretch at one speed
and the nearest pair's beyond the first and the last. A warped clip's file
starts and ends where its markers put them, so an edge's trim stops there.

**The host's view** of an audio clip carries its `warp`, each marker's beat
from the clip's `at` and its second. The app's edits name a marker by its
place in order, and the FFI writes the markers' exact beats from the song:

| Edit | Sends |
|---|---|
| `AudioWarpMove { clip, index, beat }` | `audio.warp` with every marker, the one dragged at its new beat, to a thousandth |
| `AudioWarpMove { clip, index, seconds }` | The same with its new second |
| `AudioWarpAdd { clip, beat, seconds? }` | `audio.warp {add}`; an unwarped clip is first given the two markers its playing implies |
| `AudioWarpRemove { clip, index }` | `audio.warp {remove}` at that marker's exact beat |
| `AudioWarpClear { clip }` | `audio.warp {clear}` |

A drag sends its edit as it moves, under one gesture, so it is one undo step
named "Move a warp marker of audio clip NAME". The app keeps a dragged marker
a sixty-fourth of a beat from its neighbors, and a slid second a millisecond
from theirs, and goes no further where the clip's start would play before its
file, so the host refuses nothing on the way. Warp to Beats runs the bundle's
`daw` off the main thread as Follow This Clip does; one of the two runs at a
time, and Follow This Clip is dimmed on a warped clip, which `daw tempo
follow` refuses.

**The host** writes the end marker it gives an unwarped clip on a thousandth
of a beat, at the second playing there, rather than as the binary fraction
of a float.

## Done when

- The FFI moves, slides, adds, removes and clears markers, a drag's sends one
  undo step and a marker's beat written exactly (`aaw-ffi/tests/song.rs`); the
  host writes an unwarped clip's end marker on a thousandth and it plays the
  same (`aaw-host/tests/warp.rs`).
- A warp's seconds and beats, its pieces, a marker dragged and slid within
  its neighbors and the file's start, a warped clip's file edges, the editor's
  fit, zoom, grid and reach, and the menus are tested
  (`Tests/AAWAppTests/WarpEditingTests.swift`).
- Scripted runs of the bundle on a generated live song: warped `--to-beats`,
  its downbeats drawn on the bar lines in the timeline and the editor; on the
  unwarped song, a double-click adds a marker on the file's beat at 26.13 s, a
  drag takes it to the bar line at beat 64 with its second, ⌘Z after the drag
  puts it back in one step, and a marker selected and Delete removes it and
  not the clip.

## Decisions

- **A drag moves the marker along the beats with its audio; Shift slides the
  audio under it.** The design had a drag pin another second to the marker's
  beat. Ableton, Logic and Pro Tools all move the marker with its audio, and
  the work is a late hit dragged onto its bar line, so the drag is theirs;
  Ableton's Shift-drag is the other way. Rejected: the design's, which a
  person used to any of them would meet as backwards.
- **The editor is in the clip panel, not on the timeline's clip.** The
  design asked for markers on the waveform in the detail panel, where the
  beat map's beats were said to be marked, but the panel showed only words;
  the editor is new, as Ableton's clip view is, and the timeline's clip shows
  only where the markers are. Rejected: dragging markers on the timeline's
  clip, whose body already moves, trims and fades it.
- **A marker is named by its place in order.** The view's beats are floats,
  and a third of a beat sent back as one would move a marker it did not
  touch. The FFI reads the exact beats from the song and changes only the one
  named; the order holds through a drag since neighbors bound it.
- **A double-click near a beat of the file's map pins that beat.** That is
  the person's work: a beat heard late is found by its tick and dragged to
  the grid. Elsewhere the marker pins what plays there and changes nothing.
- **The editor's grid is its zoom's,** not the timeline's Grid menu, which
  is the timeline's own zoom's when none is chosen, and would snap the editor
  to steps it does not draw.

## Limits

- The editor draws no playhead, and the clip's lead and fades are not drawn
  in it.
- A looped clip's file is drawn once in the editor, not at each wrap.
- Markers before the song's start, a negative song beat, are not reached.
