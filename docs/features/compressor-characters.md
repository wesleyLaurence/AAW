# Compressor characters — implemented December 25, 2026

The `compressor` takes a `character`: the kind of compressor it behaves as,
its detector, its curve, its release and its color.

```yaml
effects:
  - type: compressor
    id: vox
    threshold_db: -20
    ratio: 4
    attack_ms: 10
    release_ms: 80
    character: opto
```

It came from the person's mix skill, written from *Zen & the Art of Mixing*.
The book says that when unsure, try compressor types in turn until one works:
on a vocal an FET, then an opto, then a vari-mu. It says a valve compressor
driven hard with long attack and release gives piano and guitar a rich,
steady tone. Before this the skill could only get close to a valve compressor
with slow settings and a `saturation` after the clean one.

## What it does

`character` is one of `clean`, `vca`, `fet`, `opto` and `vari_mu`. It is
`clean` unless given, which the file leaves out. Every character keeps the
compressor's fields: threshold, ratio, attack, release, makeup, detector
highpass, mix and sidechain mean what they did. The one exception is
`vari_mu`, which has a curve of its own and does not use `knee_db`.

| Character | Detector | Curve | Release | Color |
|---|---|---|---|---|
| `clean` | the louder channel's sample peak | `ratio`, with a soft knee of `knee_db` | falls by a factor of e each `release_ms` | none |
| `vca` | RMS over 10 ms | as clean | as clean | none |
| `fet` | as clean | as clean | as clean | odd and even harmonics, more as it takes more off |
| `opto` | as clean | as clean | in two stages, the second slower the longer it compressed | a little even |
| `vari_mu` | as clean | a ratio that rises with the level | as clean | even, more as it takes more off |

- **`clean`** is the compressor as it was before characters. A song that has
  no character renders as it did, sample for sample: a section of BLITZ
  rendered by the engine before and after is the same byte for byte, its mix
  and its stems.
- **`vca`** reads each channel's mean square over 10 ms, and the louder of
  the two. It is scaled so that a steady sine reads at its peak, as the clean
  detector reads it, so a threshold set for one serves the other, and a wide
  stereo signal reads as either side does. A spike drives it less: a
  1 ms spike takes off about 6 dB where clean takes off 10. A dense part is
  compressed more evenly.
- **`fet`** adds odd and even harmonics to what it compresses. On a 1 kHz
  sine 12 dB over the threshold at 4:1, about 9 dB off, the 3rd harmonic is
  about 37 dB under the tone and the 2nd 39 dB under; at 18 dB off, 32 and
  34. 10 dB under the threshold, both are more than 50 dB under. Its odd
  harmonics take a little of the tone with them, which the reduction the
  report gives does not count: 0.4 dB at 9 dB off, 0.8 dB at 18. It suits an
  aggressive vocal or drums with a fast attack.
- **`opto`** releases in two stages. Half of what it takes off goes at
  `release_ms`, as clean. The other half is held by a slow stage that builds
  over about a second while it compresses and lets go 25 times slower than
  `release_ms`. After two seconds 9 dB off, 2.8 dB is still off a second
  later. After a 50 ms peak, less than half a dB is. Its color is a little
  even harmonic: the 2nd about 45 dB under the tone at 9 dB off. It suits a
  vocal or a bass that should sit steady.
- **`vari_mu`** starts gently at the threshold. Its ratio rises from 1:1
  there toward `ratio`: 63% of the way 4 dB over, 86% 8 dB over. A sine
  12 dB over at 4:1 loses 6 dB where clean takes 9. Its color is mostly even,
  the 2nd harmonic 36 dB under the tone at 6 dB off, more as it takes more
  off. It is for glue and for a valve's tone with slow times, driven hard.
- **The color is measured against the threshold**, after makeup, or against
  the compressed signal's own peak when that is higher, never against full
  scale. A track at −30 dBFS with its threshold at −40 is colored as one at
  −10 with its threshold at −20, so the color does not depend on the level a
  track sits at. Under the threshold it fades with the level. Over it, the
  harmonics depend on how much is taken off: driving it harder, by lowering
  the threshold, colors more. However far over the threshold the signal is,
  the curves never bend it past their top, so the color does not turn it
  down. With a `sidechain` the threshold is the key's: a quiet part ducked by
  a loud key is barely colored, and a loud part ducked by a quiet key is
  colored as a signal at its threshold, by what is taken off. On a copy of the
  person's song BLITZ, the synths group's compressor keyed by the drums at
  −16 dB, what `fet` changed from clean was 47 dB under the group's level.
  What `opto` and `vari_mu` changed was about 17 dB under it, since their
  release and curve change the reduction itself.
- **`mix_percent`** blends the colored signal with the input. At 0 the input
  comes out bit for bit.
- **It changes the device's structure.** An edit while playing fades to the
  new compressor, as `detector_highpass_hz` does, and it is not automated.
- **The agent** sets it with `daw set` or `daw effect add --type compressor`.
  `daw describe effects.compressor` says what each character does.
- **In the app** the compressor's panel has a Character menu. Its second
  column now starts there: Character, Detector HP, Mix and Sidechain.

## Decisions

- **One field on the compressor, not a kind per character, nor racks.** A
  character changes how the compressor's own fields behave, so it belongs to
  the compressor. Factory racks of a compressor and a saturation could not
  give an opto's release or a vari-mu's curve.
- **Character names, not product names.** These are the four kinds the book
  names, each a behavior. They are not emulations of a particular unit.
- **The color is harmonics of the compressed signal, from two smooth curves.**
  The even curve is `u²/(1+u²)`, its DC taken out by a 10 Hz one-pole
  highpass. The odd curve is `u − tanh u`. `u` is the compressed signal over
  the larger of the threshold's level and the signal's own peak, which rises
  at once and falls back over 150 ms, so `|u|` stays at 1 or under. Their
  amounts rise with the reduction, up to 20 dB. Against the threshold alone,
  a signal far over it, with a low ratio or loud under a quiet key, reached
  far up the odd curve and lost several dB the report did not count; the
  review of the pull request found it.
  It is not oversampled: at these amounts the aliasing is far under the
  harmonics, as with `saturation`.
- **The VCA is RMS and calibrated to the peak.** An RMS detector reading 3 dB
  under a sine's peak would have made a threshold mean something else in each
  character. Each channel has its own mean square: the mean of the louder
  sample read a wide stereo signal 2 dB over either side, which the second
  review found.
- **The opto's slow stage is half the reduction.** This is the two-stage
  release an optical cell is known for, fast for the first part and slow for
  the rest, slower after a long passage. Its share, build-up time and
  slowness are fixed. Fields for them can come if a mix needs them.
- **`clean` keeps its own code path,** so the renders of every song before
  this stay as they were.
- **A new fingerprint form.** A song saved before this has no `character`.
  `hash.rs` drops a `character` of `clean` to give the form earlier engines
  wrote, so their render reports still verify.

## Not done

- A feedback detector, which FET and opto units have in hardware: every
  character is feed-forward.
- An FET's "all buttons" ratio, an opto's program-dependent attack, a
  vari-mu's stepped time constants.
- Fields for a character's color amount or the opto's stages.
- No one has heard the characters yet: the numbers above are measured on
  sines.
