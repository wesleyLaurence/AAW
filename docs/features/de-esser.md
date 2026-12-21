# The de-esser (implemented 2026-12-21)

Status: built in the pull request that closed the backlog's de-esser item,
the first Tier 1 item of the person's mix skill, after the compressor's mix
and detector. Before it, the way to de-ess was a compressor on the vocal keyed
by an equalized copy of it, which ducks the whole vocal and not only its top,
or clip gain on the worst esses.

## What

A `de_esser` is an effect kind like any other, in a track's, a group's, a
return's, the master's or a Synth patch's chain: what the vocal has over
`frequency_hz` heard against `threshold_db`, and what passes the threshold
turned down, by `range_db` at most.

```yaml
tracks:
- id: vocal
  effects:
  - {type: compressor, threshold_db: -24, ratio: 4}
  - {type: de_esser, id: ess, frequency_hz: 6500, threshold_db: -20, range_db: 8}
```

| Field | Range | Default | What it does |
|---|---|---|---|
| `frequency_hz` | 2000…16000 | 6000 | Where the band its detector hears starts, and the middle of the shelf a split de-esser turns down |
| `threshold_db` | −60…0 | −30 | The level of that band it holds the band at |
| `range_db` | 0…24 | 6 | The most it takes off |
| `mode` | split, wide | split | The top alone, or the whole signal |
| `listen` | true, false | false | Play what the detector hears in place of the output |

`threshold_db` and `range_db` are lane targets and glide over 5 ms when edited
while the song plays; `frequency_hz`, `mode` and `listen` change what the
device is, so a playing song fades through a change of any of them. `daw
effect add SONG tracks.vocal --type de_esser --threshold-db -20` adds one,
`daw set` reaches each field, and in the app Add Effect › De-esser puts a panel
in the chain with its five fields and a meter. The meter shows what the detector
hears, with the threshold marked, and what it takes off.

The render's report, `daw listen` and `daw compare` say what it took off, as
they do for a compressor: `max_gain_reduction_db`,
`mean_gain_reduction_db` and `fraction_over_1db_reduction`, over the song and
by section.

## Why

*Zen & the Art of Mixing* de-esses every vocal, and aggressively: one
de-esser, sometimes two, after the vocal's compressors, since compression
brings the esses up. An occasional lisp is better than being "cut by a
thousand esses". The person's mix skill follows the book. Its stand-in, the
keyed compressor, turns the whole vocal down on every ess, so the words duck
where only their top should. AAW's compressor could not hear the top alone
before the detector highpass of the last pull request, and still turns the
whole signal down.

## Design

- **The detector hears the band through a fourth-order Butterworth
  highpass,** 24 dB per octave, at `frequency_hz`. It is the compressor's
  stereo-linked sample-peak detector: the louder channel's level, held with a
  release, with an attack pole. The detector's attack is 1 ms and its release
  30 ms, fixed, not fields: fast enough for an ess's first milliseconds, and
  back within a few tens of milliseconds so the vowel after the ess keeps its
  top. A release of 60 ms was tried first; on esses 12 dB over the threshold it
  kept 1 dB or more off for 150 ms after each one.
- **Threshold and range, no ratio.** What the band has over the threshold is
  taken off, so the band is held at the threshold until the range runs out,
  as a ratio of infinity with a ceiling on the reduction. That is a de-esser's
  usual pair of knobs.
- **Split is a high shelf whose gain follows the reduction.** Its middle is
  `frequency_hz`: half the reduction in decibels there, nearly all of it an
  octave above, and under half the frequency less than a tenth. It is
  Simper's trapezoidal state-variable shelf, the equalizer's moving form,
  tuned each sample the reduction changes. Its two states stay near the
  signal's level as the gain moves, and at 0 dB its output is its input
  whatever its state, so a vocal whose top never reaches the threshold passes
  bit for bit. Crossfading the signal with a lowpassed copy of itself was
  worked out first and dropped. Through a second-order lowpass, the cut dipped
  up to 3 dB past its depth an octave above the frequency. Through a
  fourth-order or Linkwitz-Riley lowpass, the two paths cancelled near the
  frequency into a notch 17 dB deep where 6 dB was meant.
- **Wide is the whole signal's gain,** as the keyed compressor was, for a
  voice whose esses want the whole word down, or to compare.
- **Listen plays the band,** the detector's highpass output, to find where a
  voice's esses are by ear. A render with it on is the band, so leave it off
  to render.
- **No latency.** There is no look-ahead: the attack of 1 ms lets an ess's
  first millisecond through.
- **On a real vocal.** On 40 seconds of a rap acapella peaking at −4 dBFS, the
  band over 6 kHz peaked at −22 dB or more in a tenth of its 10 ms moments.
  With the threshold at −18 and a range of 8, split, the de-esser took
  1 dB or more off 8% of the time. It took 3 dB or more off 1.2% of the top's
  10 ms moments, and 2.1 dB off the top's loudest hundredth. The top's median
  moment and everything under 3 kHz came out as they went in. Wide took the
  same off the top and 0.2 dB off the body's loudest moments. At −30 it worked
  39% of the time, which is the voice's top and not its esses.
  `daw describe effects` turns this into its advice: start the threshold
  about 15 dB under the peak of what reaches it, and read
  `fraction_over_1db_reduction`: a few percent to a tenth of the time is the
  esses.

## What it does not do

- **Read a tone near a quarter of the rate at its crests.** The detector reads
  the samples, and a steady tone whose samples walk slowly past its crests,
  as one near 12 kHz at 48 kHz does, reads up to 3 dB under them between
  crests. Esses are noise, whose samples reach the crests all the time; a
  tone of 13,337 Hz read within tenths of a decibel.
- **Find the esses for the agent.** Nothing in `daw listen` reads sibilance by
  time yet; the reduction the report gives is how the agent sees whether the
  threshold catches the esses and little else.

## Done when

- A band under the threshold passes bit for bit, split and wide; a top 12 dB
  over the threshold with a range of 24 comes out 12 dB down an octave over
  the frequency, the low tone under it as it was in split and 12 dB down in
  wide; a range of 6 stops at 6; listening, the low tone is gone and the top
  passes; esses come and go within the release; in every block size, and going
  on from another de-esser's state: held by `crates/aaw-dsp/src/dynamics.rs`.
- Through `daw render`, the same on generated audio with the report's
  reduction, the defaults left out of the song, a lane on the threshold, a
  refused mode and the de-esser in `daw listen`'s effects: held by the Python
  suite.
- `daw effect add --help` lists its fields and `daw describe effects` says
  what each does and where to set the threshold.
- The app draws its panel and meter from `describe`.

## Open questions

- Whether the 30 ms release is right by ear on a sung vocal, where esses are
  longer than in rap, or wants to be a field.
- Whether a sibilance reading by time in `daw listen`, from the gaps the mix
  skill found, would let the agent set the threshold without a trial render.
- Whether a band with an upper edge, for a voice whose air should stay, is
  worth a field beside the shelf.
