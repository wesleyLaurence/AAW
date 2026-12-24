# Versions: implemented December 24, 2026

A version is the whole song kept under a name, such as the bounce it was
exported as, to go back to exactly. Near the end of a mix the person saves
often under names like "Mix 1", "Notes 1", "Notes 1a". Any of them can be
reopened if the mix goes too far.

## What

```sh
uv run daw version save SONG "Mix 1"                   # the song as it is now
uv run daw version save SONG "Mix 1" --replace         # over one of that name
uv run daw version list SONG                           # oldest first, which is current
uv run daw version restore SONG "Mix 1"                # the song becomes it, one undo step
uv run daw export SONG --to "Notes 1.wav" --save-version          # a bounce and its version
uv run daw export SONG --to "Notes 1a.mp3" --save-version "Notes 1a"
```

In the app, File › Save Version… asks for a name, offering "Mix" and the next
number, and asks before replacing a version of the same name. File › Revert To
lists the versions oldest first, with the current one checked. Each item's tip
says when the version was saved and which file it was exported as. Choosing one
restores it.

## Why

*Zen & the Art of Mixing* asks for a saved session for every bounce, named
like the bounce, so that any stage of the mix can be returned to. Before
versions, `renders/` kept only the newest three renders, undo went back only
step by step and only while a host ran, and the mix skill had to ask how mix
states should be kept.

## Design

**Files.** A version is two files in the project's `versions/` folder:
`NAME.yaml`, the song in canonical form as `save` writes it, and `NAME.json`,
its record:

- `saved`, the time it was saved;
- `project_sha256`, the song's fingerprint;
- `render_id` and `export` (the file's name and hash) when it was saved with
  a bounce;
- `frozen`, the hash of each frozen track's file.

The folder is part of the project, so Save As carries the versions with it. A
song put in the folder by hand is listed too, without a record.

**Names.** A name is what a person calls a bounce and is also a file name. It
is trimmed, and is refused when it is empty, has a slash or a colon, starts
with a dot or is longer than 120 characters. An existing name is kept unless
`--replace` is given.

**Commands.** These are host commands, so a running host, the app included,
answers for its song as it is in memory:

- `version.save` is a host command. It does not change the song and is not
  an undo step.
- `version.list` is a read.
- `version.restore` is an edit. Like `apply`, it replaces the whole song, so a
  batch cannot hold it.

With no host, the same commands work on the file.

**Restore.**
- The version's song comes back exactly as it was saved: it is validated, but
  its length is not fitted again as an ordinary edit's is, just as a song is
  not when it is opened. It becomes one undo step labelled "Restore version
  NAME".
- If the song as it was matches no saved version, it is first saved as
  "Before NAME" ("Before NAME 2" and so on when that name is taken, the name
  cut short to stay within 120 characters), and the reply's `saved_before`
  names it. With no host there is no undo, so without
  this a restore would lose the song for good.
- Restoring the version the song already is changes nothing.
- Samples are checked as every edit checks them: a missing or changed sample
  is refused by name.

**Frozen tracks.** A frozen track's file, `frozen/TRACK.wav`, is overwritten
when the track is frozen again, so a version records each file's hash. A
version saved from a render takes the hashes of the files the render played,
which its report keeps as `frozen_sha256`. A render from before reports kept
them gives none, and a file that is missing gives none either. A track with
no hash comes back unfrozen. A
track whose file is unchanged comes back frozen, even at a tempo the song no
longer has, which an ordinary edit would refuse. A track whose file is
missing or has been frozen again comes back unfrozen, playing its devices
(what its file was made of), and the reply's `also` says so.

**A bounce.**
- `daw export --save-version [NAME]` also saves the song the file was cut
  from, named for the file unless NAME is given. The song is taken from the
  render's `song.snapshot.yaml`, so the version is the song as it was
  rendered.
- The version records the render's ID and the file's name and hash, and the
  export's record gains `version`.
- A name already saved, compared regardless of case as the Mac's disk
  compares file names, is refused before anything is rendered or written,
  unless `--replace`, which replaces the file and the version together. If
  the engine refuses the version after all, the file is removed too.
- `daw version save --render DIR` saves a render's song by itself.

## Decisions

- **Whole copies, not a history of changes.** A song is a few hundred
  kilobytes of YAML, and a copy can be read and restored without anything
  else. Diffs against the song would save little and break if one is lost.
- **Samples are not copied.** A project's samples are only ever added: an
  edit never deletes one. Copying them would multiply a project's size by its
  versions. A missing sample is refused by name on restore.
- **Frozen files are checked rather than copied.** An unfrozen track plays
  what its file was made of, so restoring it unfrozen gives the same sound
  without a copy of every frozen file in every version.
- **The song as it was is saved before a restore.** This replaces a
  confirmation. Undo takes the restore back while a host runs, and the
  "Before" version keeps the song when no host runs or after the app has
  closed.
- **Opt-in from export.** A version with every export would fill the folder
  with the clean edits and stingers that are exported for other reasons. The
  mix and master skills pass `--save-version` for each bounce.
- **File › Revert To, not a panel.** Mac document apps put saved versions
  under File › Revert To. Save Version… sits beside Save As….

## What it does not do

- Flipping between versions on the loop to compare them by ear.
- Removing a version: delete its two files.
- Saving a version from the export sheet in the app.
- Showing the differences between two versions.
