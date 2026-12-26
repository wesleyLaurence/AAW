# Reverb spaces — implemented December 26, 2026

A reverb's `space` is the kind of response it makes: `diffuse` as every
reverb was before, or a `hall`, a `room`, a `chamber`, a `plate`, a
`spring` or a `gated` one.

```yaml
returns:
- id: plate
  effects:
  - {type: reverb, space: plate, decay_seconds: 1.8, predelay_ms: 20}
- id: room
  effects:
  - {type: reverb, space: room, decay_seconds: 0.6}
tracks:
- id: snare
  effects:
  - {type: reverb, space: gated, decay_seconds: 0.3, mix_percent: 30}
```

It came from the person's mix skill, written from *Zen & the Art of Mixing*.
The book has six kinds of reverb and picks one by going through halls,
rooms and plates until one sets the part off: a plate seems to become part
of the track, a spring is ratty by design, and a gated one is how an 80s
snare was made. AAW had one response, noise decaying from its first 3 ms,
which the skill had to call every one of them.

## What each is

Every space is still a synthetic response made from the reverb's `seed`,
so the same fields make the same tail. `decay_seconds`, `predelay_ms`,
`damping_hz`, `lowcut_hz`, `width_percent` and `mix_percent` do what they
did in every space, but for a gated one's `decay_seconds`, which is its
hold. `daw describe effects.reverb` says what each space is for.

| `space` | Early reflections | Tail | Decay at each frequency |
|---|---|---|---|
| `diffuse` (unless given) | none | from 3 ms | `decay_seconds` up to `damping_hz`, falling as 1/f above it |
| `hall` | 10, from 12 to 80 ms, 15% of the energy | rises over 60 ms | lows (under 250 Hz) 1.3 times as long |
| `room` | 18, from 1.5 to 30 ms, 40% of the energy | from 5 ms | as `diffuse` |
| `chamber` | 12, from 4 to 45 ms, 25% of the energy | rises over 20 ms | lows 0.8 times as long; damped at 0.7 times `damping_hz` |
| `plate` | none | from 0.5 ms | lows 0.6 times as long; damped at 1.6 times `damping_hz` |
| `spring` | none: echoes every 27 to 45 ms at 1 kHz | the coils' | `decay_seconds` in the lows; the middle 0.66 to 0.9 times as long, the top much shorter, by the loop's lowpass at `damping_hz`, 5 kHz at most |
| `gated` | none | from 2 ms | held for `decay_seconds` as it falls 6 dB, cut over 15 ms |

- **A hall, a room, a chamber and a plate** are the diffuse response's
  shaped noise with their own onset and their own decay time at each
  frequency: the decay time is `decay_seconds` times the damping's 1/f
  above it times `1 + (bass_ratio - 1) / (1 + (f / 250)^2)`. The response
  runs 1.5 times the longest decay time, so a hall's tail reaches -90 dB
  in the lows too.
- **The reflections** are taps at times drawn from the seed, later ones
  closer together (the times are `first + (last - first) * u^0.7`), each a
  random sign and level falling as the square root of its time, softened
  by a one-pole lowpass at the damping, and scaled to their share of the
  energy. They are drawn from their own generator, so the tail's noise is
  the same whatever they are. In a room the loudest of them in the first
  30 ms stands more than six times over the tail's level after 50 ms.
- **A spring** is two coils for each channel, round trips at 1 kHz near
  29 and 37 ms on the left and 33 and 43 ms on the right, each moved up to
  2 ms by the seed. A coil is a loop: a delay line, a chain of 100
  first-order allpasses, each turning a quarter round at 3.2 kHz, and a
  one-pole lowpass at the damping. Under 3.2 kHz a section delays about
  0.1 ms and far over it hardly at all, so each trip's 300 Hz comes about
  7 ms after its 3 kHz, at any rate, since the corner is in Hz. The line is
  the trip less what the chain and the lowpass delay at 1 kHz, so a trip
  there takes the trip's time. The feedback is set by the loop's period at
  0 Hz, where the lowpass passes all of it, so the lows fall 60 dB in
  `decay_seconds`; each trip the lowpass takes a little off the middle and
  more off the top, so they fall sooner, as the damping makes every space's
  top fall. Each echo is spread more than the last, as a spring's are. A
  hiss of noise at a tenth of the coils' energy, falling at each frequency
  as the coils do (the decay and the lowpass's loss over a trip of 35 ms),
  then a band from 150 Hz to the damping (5 kHz at most) through
  Butterworth filters of 12 dB per octave.
- **A gated one** is noise through a Butterworth lowpass of 12 dB per
  octave at the damping, rising over 2 ms, held for `decay_seconds` as it
  falls 6 dB, then cut by a raised cosine over 15 ms; nothing follows.
- **Every space** then has the width, the low cut, the energy
  normalization and the predelay that every reverb had, in that order.
  White noise in still gives a wet level equal to the input's.

## What was measured

In the reverb's tests, at 48 kHz:

- Each space but a gated one decays in its `decay_seconds` between 700 and
  1400 Hz, within 20%, read from the backward-integrated energy as the
  diffuse one's is.
- A room has over 40% of its energy in its first 30 ms; a hall under 0.3%
  in its first 10 and a plate over three times a hall's there.
- A hall's lows (100 to 200 Hz) last over 1.15 times as long as its
  middle; a plate's under 0.8 times; a diffuse one's within 12% of it.
- A plate's top (6 to 9 kHz) lasts over 1.3 times as long as a chamber's
  at the same damping.
- A gated response at 0.3 s is 0.3 s and 15 ms long, every 50 ms of its
  hold within 7 dB of its first.
- A coil of 30 ms brings its 800 to 1250 Hz round in 30.7 ms, and its 200
  to 400 Hz 7.0 ms after its 2.5 to 4 kHz, at 44.1, 48 and 96 kHz alike
  (within 1.5 ms and between 6 and 10 ms in the test). A spring has under a
  tenth of its first echoes' energy before 15 ms, before the highs of its
  shortest trip; at the lowest damping and a 4 s decay it dies away. At a
  decay of 1, 4 and 8 s, a spring's 150 to 400 Hz fall in 0.98, 3.92 and
  7.46 s, its 700 to 1400 Hz in 0.90, 3.05 and 5.31 s, and its 3 to 4.5 kHz
  in 0.55, 1.22 and 1.63 s.
- Each is the same for the same seed and another for another, each
  channel's energy is 1, and the channels are their own.
- A song whose reverb has no `space` renders bit for bit as before: the
  diffuse response is made by the same code, and the spaces add only a
  field that is left out at its default.

## What it costs

A response is made when the reverb is compiled and kept between compiles,
as before. On this Mac in a release build, a 1.5 s response takes 4 to 13
ms in every space but a spring, which runs its coils a frame at a time:
0.12 s at 1.5 s, and 0.96 s at the longest decay, 12 s. The convolution
costs what it did, by the response's length.

## Decisions

- **`space`, not `type`.** `type` names the effect kind. A space is what
  the book's six reverbs are.
- **Synthetic, from the seed.** The response stays something the fields
  make, the same in every render, with nothing to ship. A response read
  from a file is the next step, in the backlog.
- **The fields keep their meaning in every space,** so a `hall` at 2.5 s
  and a `room` at 0.6 s are set as any reverb was; only a gated one's
  decay is its hold, since a gate holds rather than decays.
- **Reflections and onsets by kind, not by measured rooms.** The numbers
  are typical of each: a room's reflections early and strong, a hall's
  late and sparse under a tail that builds, a plate dense at once. They
  are a start a mix can hear and change by the fields.
- **A spring from a loop, not a recorded tank.** The allpass chain in a
  feedback loop is how spring reverbs are modelled; it gives the echoes
  that come round and spread, which is what makes one ratty.
- **The loop timed at 1 kHz.** The review of the first version found the
  chain's delay left out of the loop: a 29 ms coil took about 39 ms a trip,
  its lows rang about a third longer than `decay_seconds`, and its spread
  was set in frames, half as long at 96 kHz. The line now gives up what the
  chain delays at 1 kHz and the corner is in Hz; before, the coil's 1 kHz
  came round at 40 ms and its spread at 96 kHz was 3.4 ms. That fix first
  raised the feedback to make up the lowpass's loss at 1 kHz, so the middle
  would fall in `decay_seconds`; the fourth review found that it raised the
  lows' feedback with it, so a long spring's lows rang far past the
  response's end (at 8 s, 200 Hz took about 36 s). The feedback is now the
  lows', which the lowpass leaves alone, and the middle falls a little
  sooner. Its hiss, which fell at the full decay up to the damping, now
  falls as the coils do, or it outlasted their top.
- **A spring's coils made left and right, then given as middle and
  side.** Every space's two channels are a middle and a side that the width
  makes left and right of. The first version gave the spring's two pairs
  of coils as those, so at full width both sides had all four and at
  `width_percent` 0 the right's pair was gone. Now the left's pair and the
  right's are summed and differenced first: at full width each side is its
  own two coils, and narrowed all four sound in the middle (the third
  review's finding; the test reads the 43 ms coil's first echo in each).
- **Two columns in the app.** With `space`, a reverb has eight fields, one
  more than the shortest device panel holds in a column. Every effect with
  more than seven now lays them out in two, half in each, as the
  compressor's and the gate's are: the reverb, and the phaser, the flanger
  and the amp, which had overflowed the shortest panel since they came.

## Not done

- An impulse response read from a file, which an amp's cabinet could load
  too.
- A modulated tail, as some halls and plates have.
- A space's own default decay: `decay_seconds` is 1.5 unless given in
  every space, so a room or a gated one should be given a shorter one.
