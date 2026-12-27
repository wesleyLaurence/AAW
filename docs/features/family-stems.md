# Stems by family — implemented December 26, 2026

`daw export SONG --stems [FAMILY,...]` writes a WAV of each family of the
song, a group with everything under it or a track, each with its share of the
returns and without the master chain, and checks that they sum to the mix.

## What

```sh
uv run daw export SONG --stems                          # each top group and each track in none
uv run daw export SONG --stems drums,bass,keys,vox      # families by ID or name
uv run daw export SONG --stems --to "Sync stems"        # exports/Sync stems/
uv run daw export SONG --stems --bits 32                # float: a peak over full scale kept
uv run daw export SONG --stems --gain -3                # every stem turned down together
uv run daw export SONG --stems --section chorus         # a range, as for one file
```

The folder is `exports/TITLE stems` unless `--to` names one; a name alone goes
in `exports/`. In it are `FAMILY.wav` for each family and `stems.json`, the
record: each file's hash, level and tracks, the format, the range, the gain,
the sum check, what is shared, what is left out, and the song's hash, without
local paths.

## Why

Stems for sync, a film or TV re-recording engineer's, are stereo submixes with
their effects that sum to the mix at unity and go out unlimited (the mix
skill's deliverables). A render's stems are per track and per group before the
master and without the returns' share, so they are not these. The mix skill
made them by hand: a family exported with the others muted, the master chain
bypassed, the sum checked by ear.

## Design

- **A family** is a group, with every track under it however deep, or a track.
  Unless named, each group at the top of the song and each track in no group.
  A track is in one family: two families that share one are refused. A return
  is never a family: its share of each family is in that family's stem.
- **Each stem** is the song rendered in memory with every track outside its
  family muted and the master chain taken out, its lanes on the chain with
  it; the master's gain and end fade stay, as in the mix. Only tracks are
  muted, so the groups and returns a family plays through run on its share
  alone: a reverb return fed by the snare and the keys rings with the snare
  in the drums' stem and with the keys in the keys'. A muted track still runs
  its chain, so a kick in another family still ducks the bass through a
  sidechain. The person's own mute and solo hold, since a stem is of what is
  heard. Devices of the person's own have their caches made from each
  family's song, so a device on a group is given the family alone.
- **The check** renders the song once more without the master chain and takes
  the stems from it. `sum.sums_to_mix` is true when what is left peaks at
  least 60 dB under the mix's peak; `difference_under_mix_db` says how far.
  The groups and returns two families share, with effects in them, are listed
  as `shared`: a compressor, a limiter, a gate or a saturator there is given
  each family alone in its stem and the whole together in the mix, so the sum
  parts from the mix, and the warning names them. Heard tracks in no family
  are `left_out`, warned of, and missing from the sum.
- **Format and level.** WAV, 24-bit unless `--bits 16` (dithered, as an
  export is, each stem from a seed of its family's name, so the stems'
  dither adds as noise when they are summed rather than in step) or
  `--bits 32` (float). `--sample-rate`, a range (`--start`,
  `--end`, `--bars`, `--section`) and `--gain` apply to every stem alike, so
  they still sum. A stem over full scale at 16 or 24 bits is refused before
  anything is written, naming it and its peak: `--gain` turns every stem down
  together, `--bits 32` keeps the peak. `--gain` is held under `--ceiling` by
  the loudest stem. A warning says when the master chain is left out, with
  its effects.
- **A folder with files** needs `--replace`. Every stem is written beside
  its place and moved there only when all are made, so a run that fails
  leaves the stems that were there; then the stems the old `stems.json`
  lists that this set lacks are removed, so none is left from families no
  longer asked for, any other file is kept, and the record is written last.
- The engine's hidden `daw families SONG --output DIR [--families A,B]`
  resolves the families, renders the songs and writes them as float WAVs;
  `export.py` cuts the range, resamples, sets the gain, checks the sum and
  writes the files.

## Decisions

- **Tracks muted, not groups.** Muting the other families' groups would cut
  the returns in them and the groups above, and a family's sends into a
  return in another family's group would vanish. Muting tracks keeps every
  bus running on the family's share.
- **No master chain, and no stand-in for it.** Stems go out unlimited; a
  master chain is a whole-mix process that no division of the mix survives.
  The check is against the mix without it, which the stems can equal. The
  master gain and end fade are a fader, not processing, and stay.
- **A shared nonlinear bus is reported, not refused.** Bus compression over
  two families is common and a person may accept the difference; the sum
  check measures it and names where it comes from.
- **WAV only.** Stems go to an engineer who takes PCM; AAC, MP3 and loudness
  targets are refused with `--stems`, as is `--render`, since a family's song
  is rendered for it, and `--save-version`.

The first review found the old stems removed before the new ones were
written, so a failure midway left neither; the second, an old stem whose
name differed from a new one only in case removed after the new one was
written over it, which on a Mac is the same file; the third, every stem
dithered with the same noise at 16 bits.

## Limits

Each family is a render of the whole song, so a song with six families takes
seven renders. Nobody listened to the stems; tests check the sum against
`daw render` of the song without its master chain, the reverb's share in two
stems, a muted key ducking the bass, a shared compressor named, the refusals,
the person's mute, the gain and depths, a range and `--replace`.
