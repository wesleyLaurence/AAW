# The exciter — implemented December 26, 2026

An `exciter` adds harmonics of a band of the signal to the signal: the
band above its frequency, for a top that is clearer and nearer without
being turned up, or with `band: below` the band under it, so that a bass
or an 808 is heard on a speaker that does not play its notes.

```yaml
tracks:
- id: vocal
  effects:
  - {type: exciter, frequency_hz: 4000, mix_percent: 40}
- id: bass
  effects:
  - {type: exciter, band: below, frequency_hz: 100, mix_percent: 100}
```

It came from the person's mix skill, written from *Zen & the Art of Mixing*.
The book uses exciters for clarity, presence and definition, at the top and
on a bass so that it is heard. Before this the skill had to build one on a
return from a highpass and a saturation kept low, which also distorts the
band itself and adds tones under it.

## What it does

| Field | Range | Default | What it does |
|---|---|---|---|
| `band` | `above`, `below` | `above` | Which side of the frequency the harmonics are made from |
| `frequency_hz` | 20…16000 | 3000 | Where the band starts or ends, and under which nothing is added |
| `harmonics` | `even`, `odd`, `both` | `both` | Which harmonics: a rectifier's, `tanh`'s, or the two added |
| `drive_db` | 0…24 | 12 | How full the series is, as a curve driven that hard makes it |
| `mix_percent` | 0…100 | 50 | How much of the harmonics is added |

- **The band** is taken by a Butterworth highpass of 24 dB per octave at
  `frequency_hz`, or with `band: below` the lowpass.
- **The harmonics are made, not bent out of the band.** A pair of allpass
  chains a quarter turn apart (Olli Niemitalo's, within a degree from 25 Hz
  to the top at 48 kHz) make the band an analytic signal: a point going
  round, whose distance from the middle is the band's level and whose angle
  is its phase. The kth harmonic is the angle times k at that level. Each,
  from the 2nd to the 8th, is as loud against the band as the curve
  `harmonics` names makes it from a sine driven by `drive_db`: even is
  `sqrt(1 + (g x)^2) / g`, a rectifier rounded at the bottom; odd is
  `tanh(g x) / tanh(g)`; both is the two added.
- **So the harmonics are a share of the band at any level.** A curve bends a
  quiet band less than a loud one; this adds harmonics the same distance
  under a note at -46 dBFS as at -6 (measured within 0.1 dB). And none of the
  rest of what a curve makes is there: no fundamental, which would turn the
  band itself up or down; no offset; no difference tones. Two notes at 3 and
  3.5 kHz get no 500 Hz, which a curve makes; measured under -80 dB.
- **What drive does.** The harmonics against the band, at `mix_percent` 100:

  | `drive_db` | even: 2nd, 4th, 6th | odd: 3rd, 5th, 7th |
  |---|---|---|
  | 0 | −13.7, −41, −62 dB | −22.9, −44.5, −66 dB |
  | 12 | −8.6, −25.4, −36 dB | −9.5, −17, −23.9 dB |
  | 24 | −7.6, −22, −29.8 dB | −7.6, −12.2, −15.5 dB |

  A low drive is mostly the 2nd; a high one is a full series. `both` adds the
  two, so it has every harmonic from the 2nd.
- **Nothing is added under the frequency.** The harmonics go through a
  highpass at `frequency_hz`, the same 24 dB per octave, so a note under it
  passes as it came. With `band: below` that keeps what is added over the
  bass's notes: an 808 at 50 Hz under a frequency of 100 gets its 3rd at
  150 Hz, its 4th at 200 and on, and its 2nd at 100 half taken. Heard
  together they say the 50 Hz note where a speaker does not play it. Even
  harmonics alone would say 100 Hz, an octave up, so keep `odd` or `both`
  for a bass.
- **`mix_percent` scales only what is added.** The output is the input and
  the harmonics times the mix: the input is never turned down, and at 0 the
  output is the input, late by the latency and made up for, bit for bit.
- **It is oversampled.** The harmonics are made at four times the song's
  rate, the analytic signal brought up through the clipper's interpolation
  kernel and the harmonics brought back through its decimation lowpass. The
  3rd of an 11 kHz note, 33 kHz, would fold back to 15 kHz at the song's
  rate; it is more than 50 dB under what it would be.
- **It is 16 frames late,** as the clipper and the amp are, and the renderer
  makes up for it. The dry signal is delayed with it, so the two line up.
- **The channels are their own:** a silent right channel stays silent under
  a loud left one.
- **Lanes:** `drive_db` and `mix_percent` glide. The drive's harmonics are a
  table at 0.25 dB steps, read between them. A change of `band`,
  `frequency_hz` or `harmonics` is another device, which the program fades
  to.
- **On BLITZ** (a scratch copy), `band: below` at 100 Hz and `mix_percent`
  100 on the 808: the sub under 60 Hz unchanged, 100 to 200 Hz up 8.7 dB and
  200 to 400 up 9.5. On the motif, a sample, above 4 kHz: at the defaults
  12 to 20 kHz up 1.1 dB and 8 to 12 kHz up 0.3; at `mix_percent` 100 and `drive_db` 24, 12 to
  20 kHz up 4.5 dB and 8 to 12 kHz up 1.3, nothing under 4 kHz changed.
- **The cost.** On this Mac, ten seconds of stereo at 48 kHz take 0.10 s.
- **The agent** adds one with `daw effect add SONG tracks.T --type
  exciter`; `daw describe effects.exciter` says what it does. The app's
  panel is drawn from `describe`.

## Decisions

- **An analytic signal, not a curve.** A curve on a highpassed band is how
  hardware exciters work, and it does three things this does not want: its
  share of harmonics grows with the level, so a quiet verse gets none; its
  odd harmonics come with a fundamental of their own, added to the band's,
  so the band itself is turned up or down as the drive moves; and two notes make tones under them, at their difference. Multiplying the
  analytic signal's angle makes only the harmonics, at a share set by the
  drive alone.
- **The curve kept as the measure of drive.** A table of harmonic levels
  would do the same, but "a curve driven so hard" is what a mixer means by
  drive, and it ties `harmonics: even` and `odd` to the tube and tape
  sounds they stand for.
- **Up to the 8th.** From a band at 3 kHz the 8th is at 24 kHz, half of
  48 kHz, so more would add to lower bands only, and the odd 9th driven
  hardest would be about 17 dB under the band.
- **The highpass after, in both bands.** Above, it keeps what the
  interpolation leaves near the frequency out; below, it is what leaves a
  bass's upper harmonics without doubling its notes.
- **`mix_percent` adds, unlike the other effects' blend.** An exciter's dry
  signal is always whole; a blend would turn it down as the harmonics came
  up. The default of 50 is after the BLITZ measurement: at 25 the motif's
  top moved 0.3 dB, too little to hear.
- **Not automated: the frequency.** Its filters would have to glide, and an
  exciter's frequency is set once for a part.

## Not done

- A frequency that a lane moves.
- A harmonic past the 8th, or a level for each.
- A shelf on the dry band, for a top turned up as well as made richer: an
  eq does that before it.
