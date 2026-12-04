# A group's color for its tracks — proposed November 26, 2026

Status: the first part, a new track in a group taking its color, implemented
December 4, 2026 (#221); Apply Group Color to Tracks proposed, Next item 1
of the backlog (D206).

## What

1. **A new track in a group takes the group's color.** Add Track and Add MIDI
   Track in a group, any other way the app makes a track inside a group, and
   `daw track add --group G` write the group's color, its own or the one it shows
   by its place, into the new track's `color`.
2. **Apply Group Color to Tracks** in a group's right-click menu, beside
   Color ▸, colors every track under the group with the group's color, in one
   undo step.

## Why

The person's notes of November 26, 2026: "when you create a track within a
group it should inherit the color of the group" and "Apply color to tracks in
group should be a button in the right click menu when you click a group and it
takes the color of the group and applys to all tracks within it."

Today a new track with no color takes one by its place among the tracks
([colors](colors.md)), so a track added in a blue group comes out coral, and
coloring a group's tracks to match is a selection of each and a pick from the
grid.

## Design

- **Written, not followed.** The track gets the color as its own when it is
  made; changing the group's color later does not change it, as in Ableton.
  The menu item is how a group's tracks are brought back to it.
- **Every track under the group,** in groups within it too; the groups within
  keep their own colors. The edit is the one that colors several selected
  rows today.
- **A group without a color of its own** gives the color it is drawn with, its
  default by place, so what the person sees is what the tracks get.
- **The item is disabled** on a group with no tracks under it.
- **The agent:** `daw track add --group G` without `--color` takes the
  group's; `daw group color-tracks SONG G` is the menu item, one batch.

## A new track in a group, as built

The host's `track.add` does it: with a `group`, by its ID or name, and no
`color`, it writes the color the group is drawn in, its own or
`default_group_color` by its place, into the new track's fields before the
track is made, so the track and its color are one step. The app's Add Track
and Add MIDI Track with a grouped row selected (`Edit::TrackAdd` with a
group), `daw track add --group` and a batch's `track.add` all pass through it.
A `color` given wins; a track added outside a group still takes none, and
takes one by its place as before. `daw describe project` says so under
colors.

## Decisions

- **In the host's `track.add`, not in the app's edit.** One place covers the
  app, the command line and a batch the agent sends, and the color is in the
  same undo step as the track. Writing it in the FFI's `Edit::TrackAdd` and
  again in the CLI was rejected as two homes for one rule.
- **Only when made.** Moving a track into a group, by `track.move` or a drag,
  keeps its color: the note asked for a track created in a group, and a
  track brought in already has a color the person sees.

## Done when

Tests hold a track added in a group, from the host and from `daw track add
--group`, carrying the group's color, and the menu's edit coloring every track
under a nested group in one step; a scripted picture shows the group's tracks
recolored.
