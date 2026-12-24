# Dynamic EQ bands (implemented 2026-12-24)

Status: built in the pull request that closed the mix skill's dynamic EQ gap,
the second Tier 2 item, after the gate. Before it, a line that got harsh only
when the singer belted needed its own track with its own equalizer, or a lane
on a band's gain drawn by hand.

## What

A bell or a shelf of an `eq` can be dynamic: give it `dynamic_db`, and its
gain moves by up to that much when its own frequencies pass `threshold_db`.
With `dynamic_db` negative the band cuts while it is loud and lets go when it
is not; positive, it lifts.

```yaml
tracks:
- id: vocal
  effects:
  - type: eq
    bands:
    - {shape: highpass, freq_hz: 90}
    - {shape: bell, freq_hz: 2800, q: 2, dynamic_db: -6, threshold_db: -24}
- id: bass
  effects:
  - type: eq
    sidechain: kick
    release_ms: 80
    bands:
    - {shape: bell, freq_hz: 60, q: 1.4, dynamic_db: -8, threshold_db: -30}
```

A band's new fields:

| Field | Range | Default | What it does |
|---|---|---|---|
| `dynamic_db` | −24…24, or left out | none | How far the band's gain moves at most while what it hears is over the threshold; left out, the band is static |
| `threshold_db` | −60…0 | −30 | The level of what the band hears where it starts to move |

The equalizer's new fields, for all its dynamic bands:

| Field | Range | Default | What it does |
|---|---|---|---|
| `attack_ms` | 0…500 | 5 | How fast a band moves when it passes the threshold |
| `release_ms` | 1…5000 | 100 | How fast it comes back: the movement falls by a factor of e in this time |
| `sidechain` | a track, or left out | none | The track the dynamic bands hear in place of the equalizer's input |

A band's `threshold_db` is a lane target, `effects.REF.bands.N.threshold_db`,
as its frequency, gain and q are. `dynamic_db` is not, and an edit of it or of
the times while the song plays takes effect without a fade. Adding or
removing a band's `dynamic_db`, or the sidechain, changes what the device is,
so a playing song fades through it. `daw set` reaches each field. In the app,
under the curve, a band that is not a pass shows Dynamic and Threshold beside
its other fields. Once a band is dynamic, the equalizer's attack, release and
key show beside them.

The render's report, `daw listen` and `daw compare` list an equalizer with a
dynamic band among the devices that took something off. Its numbers are how
far its dynamic bands moved: `max_gain_reduction_db` is the most any band
moved, and `fraction_over_1db_reduction` the share of the time one moved more
than 1 dB, cut or lift alike.

## Why

*Zen & the Art of Mixing* softens a singer belting in the upper register with
compression and EQ, "especially dynamic EQ," so the energy stays and the
harshness goes. The person's mix skill follows the book. A static cut there
dulls the verses, where the voice is not harsh. Splitting the line onto its own
track works for one word, not a whole song. A keyed dynamic band also carves
the bass's fundamental only while the kick hits, where a keyed compressor
ducks the whole bass.

## Design

- **What a band hears is its own shape:** the input, or the key, through a
  second-order band-pass at the bell's frequency and q, with a peak of 0 dB;
  through a lowpass at a low shelf's frequency, or a highpass at a high
  shelf's. The level is the compressor's: the louder channel's sample peak.
- **It holds what it hears at the threshold.** What passes the threshold is
  how far the band moves, up to `|dynamic_db|`: a cut of a band 4 dB over is
  4 dB, as the de-esser holds its band. The movement is held with the release
  and smoothed with the attack, as the compressor's reduction is. The band's
  gain is `gain_db` plus the movement, signed as `dynamic_db` is. So a band
  with `gain_db: -2, dynamic_db: -6` is a cut of 2 dB that deepens to 8 while
  the singer belts.
- **A dynamic band runs after the static ones,** as its own trapezoidal
  state-variable section, retuned each frame its gain or a lane moves:
  Simper's, as the moving equalizer and the de-esser's shelf are, whose state
  stays near the signal's level as its gain moves. The static bands are as
  they were. A band that never passes its threshold is the same filter as
  the static band. It runs a different structure, so it matches the static
  band to within rounding, not bit for bit.
- **A pass band's `dynamic_db` is kept and ignored,** as its `gain_db` is,
  since it has no gain to move: a dynamic bell turned into a highpass is a
  static highpass, and turned back it is dynamic again. A band with
  `dynamic_db` of 0 never moves.
- **The key is the compressor's:** a track after its inserts, before its
  fader, with the same refusals. An equalizer keyed by a track it is on, on
  the master, or in a Synth patch is refused, as a compressor would be. A key
  on an equalizer with no dynamic band is allowed and does nothing.
- **No latency.**
- **`daw compare` matches an eq without an id by its path,** where other
  devices are matched by their place among their kind, since only an eq with
  a dynamic band is listed and its place among them moves when another eq
  gains or loses one.

## What it does not do

- **Show the movement on the curve.** The app draws the static curve. The
  report says how far the bands moved; a panel that draws the band moving
  while the song plays is left for later.
- **A ratio, or moving under the threshold.** The band is held at the
  threshold, which is what a cut of a harsh moment wants. A gentler ratio, and
  a band that lifts what falls under a threshold, are left until a mix asks
  for them.
- **Times for each band.** The attack and release are the equalizer's.

## Done when

- A band whose frequencies stay under its threshold matches the static band
  within rounding; a tone at a bell's frequency 4 dB over its threshold with
  `dynamic_db: -6` comes out 4 dB down, and 10 dB over, 6 down; a tone an
  octave and a half away is left as it was; a lift moves the other way; a
  low shelf hears its lows and a high shelf its highs; a key moves the band on
  a signal that never passes the threshold; it does not depend on block size
  and goes on from another equalizer's state: held by `aaw-dsp`.
- Through `daw render`: the same on generated audio, with a key; the report's
  and `daw listen`'s numbers; a pass band's `dynamic_db` ignored; a lane on
  a band's threshold: held by the Python suite.
- `daw describe effects` says what each field does.
- The app shows a band's dynamic fields, and the equalizer's times and key
  once a band is dynamic.

## Open questions

- Whether a ratio is wanted on a sung vocal.
- Whether the panel should draw each dynamic band's movement while the song
  plays, as the compressor's display draws its reduction.
