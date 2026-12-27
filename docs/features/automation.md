# Automation — implemented September 22, 2026

Automation lanes change mix and effect parameters over time: a filter that opens
into a drop, a rhythm part turned down 1.5 dB for the second chorus, a delay
throw on one phrase, a reverb that swells at the end of a section. A lane is part
of the project document, so it can be inspected, edited, diffed and rendered like
everything else. Values use the parameter's own units. Positions are beats, like
every other position.

Run `uv run daw describe automation` for the generated schema, the parameters that
can be automated and the semantics below.

## Authoring

```yaml
tracks:
- id: chords
  gain_db: -4
  pads:
    stab: {sample: stab}
  clips:
  - {pattern: stabs, at: 0, repeats: 8}
  effects:
  - {type: filter, id: sweep, mode: lowpass, cutoff_hz: 18000, slope_db_per_octave: 24}
  sends:
  - {to: echo, gain_db: -96}
  automation:
  - param: effects.sweep.cutoff_hz
    points:
    - {at: 48, value: 300}
    - {at: 64, value: 18000}
  - param: gain_db
    points:
    - {at: 64, value: -4, curve: hold}
    - {at: 96, value: -5.5, curve: hold}
    - {at: 112, value: -4}
  - param: sends.echo.gain_db
    points:
    - {at: 79, value: -96}
    - {at: 79, value: -10, curve: hold}
    - {at: 80, value: -96}
returns:
- id: echo
  effects:
  - {type: delay, time_beats: 3/4, feedback_percent: 45}
master:
  automation:
  - param: gain_db
    points:
    - {at: 120, value: -6}
    - {at: 128, value: -30}
```

`tracks[].automation`, `returns[].automation` and `master.automation` are lists of
lanes. Each lane has a `param` and at least one point. A point is
`{at, value, curve, shape}` and points are listed in time order.

## What can be automated

| Owner | `param` |
|---|---|
| track | `gain_db`, `pan`, `sends.RETURN.gain_db`, `effects.REF.FIELD`, and on a MIDI track with a Synth `instrument.FIELD`, including the patch's own effects as `instrument.effects.REF.FIELD` ([synth.md](synth.md)) |
| return | `gain_db`, `pan`, `effects.REF.FIELD` |
| master | `gain_db` (replaces `session.master_gain_db`), `tempo` (the song's tempo, steps only: [tempo changes](tempo-changes.md)), `effects.REF.FIELD` |

`REF` is an effect's `id` or its zero-based index in the chain. Any effect accepts
an optional `id`, unique within its chain. Prefer ids: inserting an effect earlier
in the chain shifts indexes but not ids. EQ fields are addressed per band, e.g.
`effects.tone.bands.1.gain_db`.

| Effect | Automatable fields | Interpolation |
|---|---|---|
| `filter` | `cutoff_hz` | log |
| `eq` | `bands.N.freq_hz`, `bands.N.q` / `bands.N.gain_db` (nothing on a pass band, which ignores its gain) | log / linear |
| `compressor` | `threshold_db`, `makeup_db` | linear |
| `clipper` | `ceiling_db`, `drive_db`, `knee_db` | linear |
| `delay` | `feedback_percent`, `mix_percent` | linear |
| `reverb` | `mix_percent` | linear |
| `chorus` | `rate_hz` / `depth_ms`, `delay_ms`, `mix_percent` | log / linear |
| `tremolo` | `rate_hz` / `depth_percent` | log / linear |
| `phaser` | `rate_hz`, `low_hz`, `high_hz` / `feedback_percent`, `mix_percent` | log / linear |
| `flanger` | `rate_hz` / `delay_ms`, `depth_ms`, `feedback_percent`, `mix_percent` | log / linear |
| `saturation` | `drive_db`, `output_db`, `mix_percent` | linear |
| `overdrive` | `tone_hz` / `drive_db`, `output_db`, `mix_percent` | log / linear |
| `amp` | `gain_db`, `bass_db`, `mid_db`, `treble_db`, `output_db`, `mix_percent` | linear |
| `exciter` | `drive_db`, `mix_percent` | linear |
| `pitch_correction` | `speed_ms`, `vibrato_percent`, `drift_percent` | linear |
| `utility` | `gain_db`, `pan`, `width_percent` | linear |

Everything else is rejected: switches such as `mode`, `slope_db_per_octave`,
`ping_pong`, `oversample` and `bypass`, and parameters whose change would
rebuild a device's state, such as `time_beats`, `decay_seconds`,
`lookahead_ms` and the limiter's ceiling. Values must lie within the limits
the static parameter accepts.

## Semantics

- **Override**: a lane replaces the parameter's static value for the whole song.
  Before its first point the lane holds the first value; after its last point it
  holds the last value. A lane whose points all share one value, such as a
  one-point lane, is a constant and renders exactly as that static value. There
  is one lane per parameter; an id and an index naming the same effect count as
  the same lane.
- **Curves**: a point's `curve` shapes the segment after it. `linear` (the
  default) moves at a constant rate in the parameter's domain. dB, pan and
  percent move linearly. Frequencies and `q` move in equal ratios per beat, so a
  sweep from 200 Hz to 12.8 kHz over six beats rises one octave per beat. `hold`
  keeps the value until the next point.
- **Shape**: a point's `shape`, from -1 to 1, bends the linear segment after it.
  Above zero the segment starts slowly and finishes fast: its progress is raised
  to the power 4 to the `shape`, so at 0.5 it goes as the square and at 1 as the
  fourth power. Below zero it is the mirror, fast and then slow. Zero is straight
  and renders exactly as before. The bend is in the parameter's domain, so a
  frequency sweep with `shape: 0.5` has risen a quarter of its octaves by halfway.
  A sweep that holds back and then opens takes two points:
  `[{at: 56, value: 40, shape: 0.6}, {at: 64, value: 2000}]`. A `hold` has no
  shape.
- **Jumps**: two points at the same `at` jump from the first value to the second
  at that position. At most two points may share a position. The example's send
  lane opens the echo for one beat, from beat 79 to 80.
- **Positions**: points may lie anywhere from 0 to the session length.
- **Timing**: values are evaluated at every audio frame of the timeline and the
  chain's latency compensation includes them, so a change at beat 16 lands on
  beat 16 even after a look-ahead limiter. `gain_db`, `pan`, send
  levels, compressor thresholds and makeup, delay feedback and mix, and reverb mix
  change every frame. Filter and EQ coefficients are recomputed every 64 frames,
  counted from the start of the song even after upstream latency, from the value
  at the first frame of each period. Each filter section keeps its
  state-variable state across updates.
- **No smoothing**: a `hold` step or jump on a level changes it within one frame.
  On sustained material that can click; ramp over a few milliseconds instead
  (1/64 beat is 3.9 ms at 240 BPM and 7.8 ms at 120 BPM). A step on a filter
  cutoff or EQ band changes tone within one 64-frame period without a burst. A
  highpass dropping far in one step, such as 20 kHz to 10 Hz, leaves a low thump
  that decays over tens of milliseconds, up to about three times the input peak on
  noise; a 1/64 beat ramp halves it.
- **Fades**: `gain_db` moves linearly in dB, so the audible part of a fade to
  −96 dB is over early. Fading to about −40 to −60 dB and letting the session's
  end fade finish usually sounds more even.
- **Sidechains**: a sidechain key is the source track after its inserts and
  before its fader. Automating the source's `gain_db`, `pan` or sends does not
  change ducking; automating its effects does.
- **Master gain**: a master `gain_db` lane replaces `session.master_gain_db` and
  scales stems as well as the mix. Stems still sum to the mix when there are no
  master effects.
- **Bypass**: a lane on a bypassed effect does nothing. `daw check` warns about
  it.

## Stems, previews and reports

Stems, track and return previews and section previews include automation exactly
as the full mix does: every lane is evaluated on the whole timeline before the
section is sliced. `report.json` lists each track's and return's lane params
under `tracks.ID.automation`, the master's under `master_automation`, and each
automated effect lists its fields under `automated`. `daw inspect` lists lane
params per track and return and under `master_automation`. The report's
`automation_policy` summarizes the semantics.

## Implementation and verification

Lanes are validated by the model (`engine/crates/aaw-model`): the target must
exist and be automatable, values must be in bounds, points in order and inside
the session. `aaw-dsp` evaluates a lane at any timeline frame, and over a run of
consecutive frames by filling each segment in place, without allocating; the
engine reads each moving level, pan and send lane for the frames of the block it
is processing. A constant lane is its static value: the engine reads it as a
number, and effects are built from their spec with the lane's value in place, so
they run the static device. Effects receive the envelopes of their moving lanes
and each device reads the value for the frames it is processing, on the timeline,
whatever latency sits before it. Automated filters and EQs compute trapezoidal
state-variable filter parameters (Simper's formulas) for every 64-frame period,
so each section's response matches the static Butterworth section or RBJ band.
Each run of equal coefficients runs as the equivalent direct form II biquad.
When coefficients change, the direct form's history is converted so the SVF's
integrator states carry over; those stay near signal level, so a jump does not
burst as a carried direct-form state does. Unautomated effects take the static
path, so projects without automation render as they did before lanes existed,
and so do projects whose lanes are all constant.

Automation in the document is exact in playback as in a render. Only a value
changed by a live edit glides, over 5 ms, from what was playing to what the
document now says (decision D44).

Tests use generated audio. In Rust they cover envelope holds, interpolation,
`hold`, jumps and log-domain ratios, that evaluating a run of frames matches
evaluating each frame, that the state-variable path matches static filters and
EQs, and that a sweep does not depend on blocks. Through `daw render` the Python
suite checks that constant lanes render exactly as static values on filters, EQs,
compressors, delays, reverbs and track gain, and that cutoff and EQ jumps stay
bounded. It also checks filter sweeps and EQ ramps, and block-partition
invariance of a chain where every automatable device is automated. Further tests
cover changes and filter updates landing on the timeline after latency
compensation, track gain ramps measured in stems, pan, send and return lanes, and
master gain in stems and mix. The rest cover section previews, block-size
invariance of whole renders, validation errors, a lane's limits matching its
field's, id and index collisions, round-trip formatting, `inspect`, `check` and
`describe`.

A moving lane costs little. A minute of continuous change on a 48 dB filter or
an EQ band adds less than a tenth of a second to a render on an M2.

The Mac app draws a shaped segment as the curve it plays, and a drag of the
segment between two points bends it, writing the first point's `shape`: the
segment under the pointer is lit, and the drag gives it the shape whose curve
passes under the pointer, in the parameter's domain as the engine bends it
(`shapeThrough` in the app is the inverse of `shapedProgress`). The edit is
`point.set` with `shape`, one gesture a drag, so one undo step.

Not yet implemented: smoothing options and curves other than a bent line and a
hold. Also missing are LFOs and other modulation, automation of switches and
device-rebuilding parameters, automation of pad or sampler parameters, and tempo
automation.
