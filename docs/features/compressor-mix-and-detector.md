# The compressor's mix and detector highpass — implemented December 19, 2026

The `compressor` takes two more fields: `mix_percent`, the compressed signal
blended with the input, and `detector_highpass_hz`, a highpass on what its
detector hears.

```yaml
effects:
  - type: compressor
    id: glue
    threshold_db: -24
    ratio: 4
    detector_highpass_hz: 100
    mix_percent: 40
```

They came from the person's mix and master skills, written from *Zen & the
Art of Mixing*. The book uses parallel compression everywhere (kiks, drum
loops, New York drums, 2-bus glue) and names a compressor's mix knob as one
way to do it. For the 2-bus compressor it recommends a sidechain filter, so the
low end does not drive the threshold. Before these fields the skill sent the
`all` group to a return holding a second compressor for parallel glue, and
had no way to keep the low end from pumping a master compressor, which takes
no key.

## What it does

- **`mix_percent`** runs from 0 to 100 and is 100 unless given, which the file
  leaves out. The compressed signal, makeup included, is summed with the
  input. The compressor has no latency, so the sum is one gain,
  `1 − m + m × gain`: at 100 exactly the gain as before, at 0 the input bit
  for bit. The detector and the reduction a render reports do not depend on
  it. It can be automated as `effects.REF.mix_percent`, a linear lane.
- **`detector_highpass_hz`** runs from 20 to 500 Hz, or is left out for none. It
  is a second-order Butterworth highpass, 12 dB per octave, on what the
  detector hears: the key when the compressor has a `sidechain`, else its own
  input. The audio is not filtered. It works with no key, so a master's or a
  group's glue compressor has it. It changes the device's structure: an edit
  while playing fades to the new compressor, as a utility's `mono_below_hz`
  does, and it is not automated.
- **The agent** sets them with `daw set` or `daw effect add --type
  compressor`; `daw describe effects.compressor` says what each does.
- **In the app** the compressor's panel is one column wider, its fields in two
  columns beside the display: threshold to makeup, then Detector HP, Mix and
  Sidechain. Nine rows in one column did not fit the shortest device panel.

## Decisions

- **`detector_highpass_hz`, not `sidechain_highpass_hz`.** In AAW `sidechain`
  names a key track, and this filter works without one. "Detector" is the
  word `daw describe` already uses for what a compressor hears.
- **The mix is a gain, not a second path.** Keeping a dry copy and summing it
  after the makeup was rejected: with no latency and one gain on both
  channels, the sum is that gain, and the gauge, the take-over and the
  reduction report stay as they were.
- **The filter is fixed at 12 dB per octave.** A slope field was left out: the
  book asks only that the low end not drive the threshold, which a gentle
  slope does. One can be added if a mix needs it.
- **Two columns in the app, not a scrolling list.** Every other panel shows
  all its fields at once; a scrolling list in one panel would be the
  exception.
