# A stretch of sound as a picture — implemented December 17, 2026

`daw look` draws part of a render, or of any audio file, as one PNG for an agent
to open: the bars, and for the mix and each stem named, its clips and notes, its
waveform and its spectrogram. `daw listen` measures what is known to be worth
measuring; a picture shows what nobody thought to measure, such as a tail cut
off, a click at an edit, or a hit that is early against its note.

## Commands

```sh
uv run daw look projects/edit/renders/latest.json                            # the whole mix
uv run daw look RENDER --bars 19-21 --track drums --track bass               # or --track drums,bass
uv run daw look RENDER --beats 75.5-77 --track vocals                        # an edit's edge
uv run daw look RENDER --section drop --track mix,kick
uv run daw look SONG.wav --seconds 1:20-1:24 --picture /tmp/ending.png
```

`RENDER` is what `daw listen` takes: the render's folder, its `report.json`, its
`mix.wav`, or a pointer such as `renders/latest.json`. A preview of a section is
drawn on the song's own bars.

One range at a time, the whole without one:

- `--bars A-B`: from the start of bar A to the end of bar B, from 1, as the
  app's ruler and `daw map` count. `--bars 19` is one bar.
- `--beats A-B`: the song's beats from 0, as positions in the song are written;
  fractions too.
- `--seconds A-B`: seconds or `m:ss`.
- `--section ID`.

A range that runs past the audio is drawn as far as the audio goes. `--track`
names a track, group or return, or `mix`, up to six.

## The picture

- **The ruler**: bar numbers, beats as `19.2` where there are few enough, and
  the sections' names. Seconds run along the bottom.
- **Clips and notes**, for a track: each clip by its ID, or `audio.N` and its
  sample, sloped where it fades; under it what the track plays, a lane for each
  pad or pitch. A looped audio clip is there once each time round, and a clip
  that is switched off is not.
- **The waveform**, scaled to its own peak, which is written beside it. Green
  dashes are where clips start and end, orange lines where notes start (up to 64).
  Under about 75 ms it is the samples themselves.
- **The spectrogram**, 25 Hz to 20 kHz, evenly spaced in pitch, 80 dB deep. All
  rows share one scale, so a quiet stem is dark beside a loud one. A sine at
  full scale reads 0 dB. The two channels' powers are averaged, so sound that
  cancels in mono is still seen.

The reply has `picture`, the file's path; `from` and `to` in seconds, bars and
beats; and for each row its peak and RMS there, with a track's `clips` by the
path that edits them and how many `notes` it plays.

The PNG goes under `analysis/look/` in the render's folder, named for what it
shows. For an audio file, which may be in the person's library, it goes in the
Mac's temporary folder. `--picture OUT.png` names another place.

An audio file has bars where `daw samples beats` has kept a map beside it.
Without one it is drawn in seconds, and the reply says so.

## Limits

- The bass is read through a window of up to 170 ms, so in the spectrogram a
  low hit begins a little before it sounds. Read timing from the waveform. A
  shorter stretch has shorter windows.
- A picture is about 1200 columns whatever it covers: a bar or two for timing,
  under a beat for an edit's edge.
- What a Synth plays is drawn at the pitch of each of its oscillators, so one
  note can be two lanes.
- Clips are drawn from the render's snapshot and the sample files' lengths.
  Where a file is gone, the track's audio clips are left out and `no_clips`
  says why.

## Decisions

- **A picture is for finding what is wrong; text stays the way to read and edit
  the song.** Screenshots of the app were rejected: what the window shows is in
  `daw map` and `daw get` exactly, and a position read off pixels is a guess.
- **A command of its own**, not a flag of `daw listen`, which measures the whole
  render each time and prints a long report. A look is a few seconds and a
  short reply, to be asked for again closer in.
- **Three windows by pitch** instead of one. One long enough to tell bass notes
  apart smears a click, and one short enough for a click cannot see the bass,
  which `overview.png` shows as blocks under 100 Hz.
- **The loudest moment in each column**, not the mean, so that a click of one
  sample still shows in a picture of minutes.
- **Nothing is enlarged past −72 dBFS**, so the last bits of a tail do not look
  like sound.

## What was checked

Tests on generated audio: sines from 50 Hz to 9 kHz at their pitch and level; a
click of one sample in stretches of half a second to two minutes; channels of
opposite polarity; each way to name a range, in 3/4 and through a tempo change;
previews; clips looped, crossfaded and switched off. The agent also looked at
pictures of a real beat, where each note's line stood on its hit and the 808
could be seen ducking under the kick and snare, and at a crossfade in a clean
edit. No music session has used it yet.
