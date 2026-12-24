# The gate (implemented 2026-12-24)

Status: built in the pull request that closed the backlog's gate item, the
first Tier 2 item of the person's mix skill. Before it, the way to take bleed
out between a drum's hits was to split the audio clip and delete what was
between, and there was no gated reverb and no gate keyed by another track.

## What

A `gate` is an effect kind like any other, in a track's, a group's, a
return's, the master's or a Synth patch's chain. It opens when what its
detector hears reaches `threshold_db` and turns the signal down by `range_db`
when that falls away. Its detector hears the track's own audio or, with
`sidechain`, another track's.

```yaml
tracks:
- id: tom
  effects:
  - {type: gate, threshold_db: -30, hold_ms: 40, release_ms: 150, detector_highpass_hz: 80}
returns:
- id: gated-verb
  effects:
  - {type: reverb, decay_seconds: 3, mix_percent: 100}
  - {type: gate, threshold_db: -24, range_db: 80, hold_ms: 250, release_ms: 30, sidechain: snare}
```

| Field | Range | Default | What it does |
|---|---|---|---|
| `threshold_db` | −60…0 | −40 | The level that opens it |
| `range_db` | 0…80 | 40 | How far down it turns the signal when closed |
| `attack_ms` | 0…100 | 0.5 | The time it takes to open fully |
| `hold_ms` | 0…2000 | 20 | How long the level must stay under before it starts to close |
| `release_ms` | 1…4000 | 100 | The time it takes to close fully |
| `hysteresis_db` | 0…24 | 3 | How far under the threshold the level must fall before the hold starts |
| `detector_highpass_hz` | 20…20000, or left out | none | A highpass on what the detector hears |
| `detector_lowpass_hz` | 20…20000, or left out | none | A lowpass on what the detector hears |
| `sidechain` | a track, or left out | none | The track the detector hears in place of the gate's input |

`threshold_db` and `range_db` are lane targets and glide over 5 ms when edited
while the song plays. The times and the hysteresis change without a fade, and
the gate goes on from where it was. The detector's filters and the sidechain
change what the device is, so a playing song fades through a change of any of
them. `daw effect add SONG tracks.tom --type gate --threshold-db -30` adds
one, `daw set` reaches each field, and in the app Add Effect › Gate puts a
panel in the chain with its fields and a meter. The meter shows what the
detector hears, with the threshold marked, and what the gate takes off.

The render's report, `daw listen` and `daw compare` say what it took off, as
they do for a compressor. For a gate, `fraction_over_1db_reduction` is about
the share of the time it was closed or closing. `keyed_by` names the track its
sidechain names.

## Why

*Zen & the Art of Mixing* names gating for a close mic's bleed and a tom's
ring, though its author prefers editing between the hits. It keys a gate on a
pad from a hi-hat for a pulsing pad, and gated reverb is one of its six reverb
types. The person's mix skill follows the book. Splitting a clip edits the
bleed out but cannot follow a part that keeps changing, and cannot make a pad
pulse with a hat or cut a reverb's tail off on each snare.

## Design

- **The detector is the compressor's:** the louder channel's sample peak, of
  the key or of the input, through a second-order Butterworth highpass and
  lowpass when they are given. The audio is not filtered. The filters let a
  snare's gate ignore the kick's bleed, or a kick's ignore the hats.
- **Open, hold, close.** The gate opens when the level reaches the threshold.
  Once open it stays open while the level stays within `hysteresis_db` under
  the threshold. When the level falls further and stays there for `hold_ms`,
  the gate closes. A level that reaches the threshold again opens it, even
  while it is closing. The hysteresis keeps a sound that hovers near the
  threshold from opening and closing on every cycle. The hold keeps it open
  through a low note's zero crossings, where the sample peak falls to nothing
  twice a cycle: 20 ms covers a tone down to 25 Hz.
- **One openness, moved at a constant rate in decibels.** How open it is goes
  from 0 to 1, and the gain is `−range_db × (1 − openness)` in dB. Opening, it
  rises by the attack's share each frame; closing, it falls by the release's.
  So `attack_ms` and `release_ms` are the times to open and close all the way,
  whatever the range, and a close is a fade at a constant rate in dB, as a
  sound decays. Fully open the gain is 0 dB exactly and the gate passes its
  input bit for bit. A `range_db` moved by a lane moves the gain with it.
- **It starts closed.** A render, or a song played from a stop, starts with
  the gate closed, so bleed before the first hit stays down. The first hit
  opens it within the attack.
- **No look-ahead and no latency.** A hit's first `attack_ms` is turned up
  from the range as the gate opens. At 0.5 ms that is 24 frames at 48 kHz. An
  attack of 0 opens it on the frame the level reaches the threshold.
- **A sidechain works as the compressor's.** The key is the named track after
  its own inserts, before its gain, pan, mute and solo, so a muted hat still
  keys the pad. Cycles, a gate keyed by its own track and a master gate with a
  sidechain are refused, as for a compressor. A group's and a return's gate
  may be keyed by a track, which is how gated reverb is made.
- **A highpass over its lowpass is refused,** since the detector would hear
  next to nothing and the gate would stay closed.

## What it does not do

- **Look ahead.** A gate that opens before the hit needs latency, which the
  engine compensates for a limiter. It is left for when a hit's first
  half-millisecond turned down is heard.
- **Duck.** Opening on a quiet key and closing on a loud one is a keyed
  compressor's job; a gate does not flip.
- **Let the detector be heard.** The de-esser's `listen` has no twin here.
  The meter shows what the detector hears against the threshold.

## Done when

- A signal over the threshold passes bit for bit once open; one under it
  comes out `range_db` down; the hold keeps it open for `hold_ms`; the release
  closes it in `release_ms` and the attack opens it in `attack_ms`; the
  hysteresis keeps it open just under the threshold; a low tone keeps it open
  through its zero crossings; the detector's filters keep a tone out of the
  key; a key opens it on a signal that never reaches the threshold; it goes on
  from another gate's state, in every block size: held by
  `crates/aaw-dsp/src/dynamics.rs`.
- Through `daw render`, the same on generated audio, with a sidechain, a lane
  on the threshold, the report's reduction and the gate in `daw listen`'s
  effects, and a highpass over the lowpass refused: held by the Python suite.
- `daw effect add --help` lists its fields and `daw describe effects` says
  what each does.
- The app draws its panel and meter from `describe`.

## Open questions

- Whether a look-ahead is wanted on drums.
- Whether the 40 dB default range is right for the book's uses, or whether
  the mix skill should always set it.
