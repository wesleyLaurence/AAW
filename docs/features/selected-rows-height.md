# Selected rows' height dragged together — implemented December 5, 2026

Backlog: Next 1, the last of the person's notes of November 26, 2026 (D206):
"You should be able to Shift-Click a selection of tracks and adjust their all
their track height together."

## What

With several rows selected by Shift-click, dragging the lower edge of one of
them sets every selected row to the height dragged to, as Ableton's does; a
double-click on a selected row's edge puts every selected row back to its
default. A row not selected is dragged alone, as before, and Option still
sets every row. Escape during the drag puts every selected row back to the
height it had.

## The app

- `SongModel.resizedRows(from:every:shown:)` says which rows a press on an
  edge sets: every track, group and return with Option; the header's
  selected rows, as a header's menu takes them (`menuRows`), when the row
  pressed is among them; else the row alone. `shown` leaves out a selected
  row that is not drawn, under a folded group.
- `ArrangementView.heightDown` passes it the rows the timeline has placed.
  The drag, its one write of `.daw/rows.json` when it ends and Escape are
  the one-row drag's, which already took a list of rows for Option
  ([track height](track-height.md)).

## Decisions

- **The selection a header's menu takes.** A drag on a selected row's edge
  sets the rows a right-click on that header would act on, so the two never
  differ; the master is never among them, since Shift-click selects only
  tracks and groups.
- **A row in a folded group keeps its height.** It is not seen, so a drag
  that changed it would surprise when the group unfolds; the person can
  unfold and drag again.

## Limits

- A return cannot be Shift-clicked into the selection, so a drag sets
  returns together only with Option.

