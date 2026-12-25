# Modulation: tremolo, auto-pan, phaser and flanger (implemented 2026-12-24)

Status: built in the pull request that closed the backlog's phaser item and
the modulation item of the person's mix skill, its third Tier 2 item. Before
it the only moving effect was the `chorus`. Tremolo and auto-pan were drawn
as lanes on a `utility`'s gain or a track's pan, which a tempo change or a
moved section leaves off the beat, and there was no phaser and no flanger.

## What

Three effect kinds that share one low-frequency oscillator, an LFO:

- **`tremolo`** turns the level down and up again each cycle, by
  `depth_percent`. With `stereo_phase_degrees: 180` the two sides move
  opposite, so the sound moves from side to side: that is the auto-pan. There
  is no separate `autopan` kind.
- **`phaser`** sweeps notches up and down the spectrum: the signal through a
  chain of first-order allpass `stages`, each turned to a frequency the LFO
  moves between `low_hz` and `high_hz`, mixed under the dry signal.
- **`flanger`** is a comb filter that sweeps: the signal through a short delay
  that the LFO moves from `delay_ms` to `delay_ms + depth_ms`, fed back by
  `feedback_percent` and mixed under the dry signal.

```yaml
tracks:
- id: rhodes
  effects:
  - {type: tremolo, rate_beats: 1/2, depth_percent: 60, stereo_phase_degrees: 180}
  - {type: phaser, rate_hz: 0.3, low_hz: 300, high_hz: 3000, mix_percent: 40}
- id: hats
  effects:
  - {type: flanger, rate_beats: 8, delay_ms: 0.5, depth_ms: 3, feedback_percent: 60}
```

The fields every one of the three has:

| Field | Range | Default | What it does |
|---|---|---|---|
| `rate_hz` | 0.01…40 | 4 tremolo, 0.5 phaser, 0.25 flanger | Cycles a second |
| `rate_beats` | more than 0, up to 64, or left out | none | One cycle in so many beats, locked to the song's beats, in place of `rate_hz` |
| `shape` | sine, triangle, saw, square, sample_hold | sine | The LFO's shape |
| `phase_percent` | 0…100 | 0 | Where in its cycle the left channel is at the start |
| `stereo_phase_degrees` | 0…360 | 0 tremolo, 90 phaser and flanger | How far the right channel's cycle is behind the left's |

Each kind's own:

| Kind | Field | Range | Default |
|---|---|---|---|
| tremolo | `depth_percent` | 0…100 | 50 |
| phaser | `low_hz`, `high_hz` | 20…20000 | 200, 4000 |
| phaser | `stages` | 2, 4, 6, 8, 10 or 12 | 4 |
| phaser | `feedback_percent` | −95…95 | 0 |
| phaser | `mix_percent` | 0…100 | 50 |
| flanger | `delay_ms` | 0.1…10 | 1 |
| flanger | `depth_ms` | 0…10 | 4 |
| flanger | `feedback_percent` | −95…95 | 50 |
| flanger | `mix_percent` | 0…100 | 50 |

`daw effect add SONG tracks.keys --type tremolo --rate-beats 1/4` adds one,
`daw set` reaches each field, and in the app Add Effect › Tremolo, Phaser or
Flanger puts a panel in the chain with its fields, drawn from `describe`.

The numbers that move smoothly are lane targets: `rate_hz` and, for each
kind, `depth_percent`; `low_hz`, `high_hz`, `feedback_percent` and
`mix_percent`; `delay_ms`, `depth_ms`, `feedback_percent` and `mix_percent`.
`rate_beats`, `shape`, `phase_percent` and `stereo_phase_degrees` change
without a fade and the LFO goes on from where it was; a phaser's `stages`
change what the device is, so a playing song fades through a change of it.

## Why

*Zen & the Art of Mixing* uses motion as an effect on a part that is dull:
chorus, flanger and phaser thin a dark Rhodes so that it cuts through, a
stereo tremolo goes on a mono Rhodes, and an auto-panner widens a minimalist
hip-hop track. The person's mix skill follows the book. A lane drawn on a
utility's gain makes a tremolo, but one cycle at a time, at one tempo: it
falls off the beat when the tempo or the section moves, and a square or a
random shape is many points to draw.

## Design

- **One LFO for the three.** A cycle starts at the top of every shape: a sine
  and a triangle there are at their highest, a saw falls from its highest to
  its lowest, a square is high for the first half, and a sample-and-hold holds
  a value from −1 to 1 for each cycle, the same for the same cycle in every
  render. The top is loudest for a tremolo, the highest frequency for a
  phaser and the longest delay for a flanger. A square's, a saw's and a
  sample-and-hold's jumps are rounded by a one-pole smoother of 1 ms, so they
  do not click; the smoother is on every shape and takes 3 percent off a sine
  at 40 Hz.
- **A rate in beats is locked to the song's beats.** With `rate_beats` the
  LFO's place is the song's beat at that frame, divided by `rate_beats`: a
  cycle starts on beat 0 and on every `rate_beats` beats after it, through
  every tempo step, wherever the song is started from. With `rate_hz` the
  LFO runs free from the start of the render, as the chorus does. While the
  transport stands and a tail rings out, an LFO in beats stands too, and one
  in Hz goes on.
- **Tremolo.** Each channel's gain is `1 − depth × (1 − u)`, where `u` is the
  LFO from 0 at its lowest to 1 at its highest, so at depth 100 the bottom of
  the cycle is silence. The gain is linear, as an amplitude, so at 180 degrees
  and full depth the middle of a pan is 6 dB down on each side. At depth 0 it
  passes the signal bit for bit.
- **Phaser.** Each stage is `y = a·x + s`, `s = x − a·y`, with
  `a = (t − 1)/(t + 1)` and `t = tan(π f / rate)`, worked out every frame for
  each channel. The frequency moves on an octave scale: `f = low × (high /
  low)^u`, under 0.45 of the rate. `low_hz` over `high_hz` sweeps the other
  way. The feedback takes the last stage's output of the frame before back
  into the first. With `mix_percent` 50 a notch is complete where the stages
  turn the signal half a cycle; `stages` 4 makes two notches, 12 six.
- **Flanger.** The line is read `delay_ms + depth_ms × u` before the frame,
  between frames by a straight line, and written with the input plus the
  wet signal times the feedback. Negative feedback gives the hollow sound,
  positive the ringing one.
- **The dry signal is dry.** At `mix_percent` 0 a phaser or a flanger passes
  its input bit for bit. None of the three adds latency.
- **A rate in beats with the song's tempo steps** reads the beat from the
  tempo map's steps worked out when the effect is compiled: the step a frame
  falls in, its first frame and beat, and its beats per frame.

## What it does not do

- **An LFO on any effect's field.** The Synth has one inside its patch; an
  effect's fields are moved by lanes. A tremolo, a phaser and a flanger each
  have their own.
- **Chorus in beats.** The chorus keeps its sine at `rate_hz` and its quarter
  cycle between the sides.
- **A rotary speaker or a ring modulator.** The book names both as nice to
  have.
- **A through-zero flanger,** whose delay passes the dry signal's.

## Done when

- A tremolo at depth 0 and a phaser or flanger at mix 0 pass their input bit
  for bit; a tremolo in beats is loudest on each beat and quietest between,
  through a tempo step; 180 degrees moves the two sides opposite; a square is
  rounded and does not jump; a sample-and-hold is the same twice; a phaser at
  mix 50 nulls a tone at a frequency it holds; a flanger at mix 50 makes a
  comb with its notches where the delay puts them; each goes on from another's
  state and does not depend on blocks: held by the Rust suite.
- Through `daw render`, a tremolo in beats on generated audio is loud on the
  beat and quiet between, a lane moves its depth, and a flanger and a phaser
  change a noise's spectrum: held by the Python suite.
- `daw effect add --help` lists the three and `daw describe effects` says what
  each field does.
- The app draws their panels from `describe`.

## Open questions

- Whether an auto-pan wants an equal-power pan rather than the tremolo's
  linear gain.
- Whether the mix skill wants a chorus in beats.
