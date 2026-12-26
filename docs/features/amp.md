# The amp — implemented December 25, 2026

An `amp` is a guitar or bass amp and its speaker cabinet: the signal driven
through a voicing's gain stages, its bass, middle and treble, and a cabinet,
trimmed and mixed under the dry signal.

```yaml
tracks:
- id: bass
  effects:
  - {type: amp, voicing: bass, gain_db: 18, clean_below_hz: 100, output_db: -8}
- id: lead
  effects:
  - {type: amp, voicing: lead, gain_db: 12, mid_db: 3, cabinet: 2x12, output_db: -10}
```

It came from the person's mix skill, written from *Zen & the Art of Mixing*.
The book says to put a bass recorded straight in (DI) through an amp
simulator beside the DI, and to give a guitar recorded only DI an amp, so
the tone and the distortion are shaped in the mix. Before this the skill had
the `overdrive` and the `saturation`, which distort, and nothing with the
response of a speaker, which is most of what makes an amp sound like one.

## What it does

| Field | Range | Default | What it does |
|---|---|---|---|
| `voicing` | `clean`, `crunch`, `lead`, `bass` | `crunch` | The gain stages and the tone the knobs start from |
| `gain_db` | 0…60 | 12 | The gain into the first stage: how hard it is driven |
| `bass_db` | −12…12 | 0 | A low shelf at 100 Hz, 80 for `bass` |
| `mid_db` | −12…12 | 0 | A bell at the voicing's middle: 500, 700, 650 or 600 Hz |
| `treble_db` | −12…12 | 0 | A high shelf at 2.5 kHz, 2 kHz for `bass` |
| `cabinet` | `matched`, `none`, `1x12`, `2x12`, `4x12`, `8x10` | `matched` | The speaker it plays through |
| `clean_below_hz` | 20…500, or none | none | The dry signal below it and the amp above, through a crossover |
| `output_db` | −24…24 | 0 | The trim after the cabinet |
| `mix_percent` | 0…100 | 100 | How much of the amp is heard under the dry signal |

- **The voicings.** `clean` is one stage with headroom, its middle scooped
  3 dB and its top 2 dB bright. `crunch` is two stages, the second 12 dB
  hotter, that break up, with the middle pushed 2 dB. `lead` is three stages,
  6, 18 and 12 dB hot, with the lows cut at 100 Hz before them and 150 Hz
  between the first two so the distortion stays tight, and the middle
  scooped 4 dB. `bass` is one stage with the lows kept, down to 25 Hz.
- **A stage** is `tanh` moved off its middle, so one side bends sooner than
  the other and it adds even harmonics with the odd. It is scaled so that a
  small signal passes at its own level and its harder side tops out at full
  scale. Each stage turns the signal over, as a valve does, so the next
  bends it the other way round, and an odd count is turned back at the end:
  the amp keeps the signal's polarity. Between the stages a one-pole
  highpass takes off the offset the curve makes, and a one-pole lowpass
  softens the top.
- **Under its gain a signal comes through near its own level.** A 200 Hz
  tone at −12 dBFS through `clean` or `bass` at `gain_db` 0 comes out within
  about a dB of where it went in, before the cabinet. **Driven, the top is
  near full scale**: every voicing at `gain_db` 36 puts that tone's
  fundamental within 1.5 dB of 0 dBFS, so `output_db` sets about where it
  comes out. On a 200 Hz tone, `clean` at 0 dB gain has its 3rd harmonic
  more than 40 dB under the tone, and at 24 dB less than 16 dB under. `bass`
  at 12 dB has about as much 2nd as 3rd. `lead` with no gain is already as
  distorted as `clean` pushed hard.
- **The tone knobs** are equalizer bands after the stages. They shape the
  tone, not where the amp breaks up. At 0 dB a band passes the signal as it
  is. Each is a lane target.
- **The cabinets** are equalizer bands: a resonant highpass under the
  speaker's resonance, the bump and the dip of its box, the cone's presence
  peak and a 24 dB/octave lowpass. Each is trimmed so its loudest frequency
  is at 0 dB, so a cabinet turns nothing up.

  | Cabinet | Lows cut under | Bump | Presence | Lowpass | Loudest |
  |---|---|---|---|---|---|
  | `1x12`, open at the back | 90 Hz | — | 2 kHz | 5.5 kHz | 2 kHz |
  | `2x12` | 80 Hz | 130 Hz | 2.5 kHz | 5 kHz | 120 Hz |
  | `4x12`, closed at the back | 75 Hz | 110 Hz | 2.8 kHz | 4.8 kHz | 2.9 kHz |
  | `8x10`, a bass cabinet | 45 Hz | 80 Hz | 1.8 kHz | 3.8 kHz | 67 Hz |

  Against its loudest frequency, each is 2 to 7 dB down at 1 kHz and more
  than 30 dB down at 12 kHz. The guitar cabinets are more than 10 dB down at
  40 Hz, and the `8x10` less than 5. `matched` is the voicing's own: a
  `1x12` for `clean`, a `4x12` for `crunch` and `lead`, an `8x10` for `bass`.
  `none` leaves the stages' fizz, which a cabinet takes off: on a driven
  110 Hz tone, what is over 6 kHz is a tenth or less of what it was.
- **It is oversampled.** The stages run at four times the song's rate, and
  `lead`'s at eight. The input is brought up through the clipper's
  interpolation kernel and the result back through its decimation lowpass,
  so the harmonics over half the rate fold back little. Driven at 24 dB, what
  folds back under 16 kHz is more than 55 dB under the note. That holds for a
  2777 Hz note through `clean`, `crunch` and `bass`, 4321 Hz through `crunch`,
  and 1234 and 4321 Hz through `lead`. At the song's rate a 2777 Hz note
  through `crunch` folds back louder than −25 dB.
- **It is 16 frames late,** at any rate and any factor, and the renderer
  makes up for it as for a clipper's. The dry signal is delayed with it.
  Without `clean_below_hz`, at `mix_percent` 0 the output is the input bit
  for bit, its latency made up for.
- **`clean_below_hz` keeps a clean low end.** A Linkwitz-Riley crossover of
  24 dB per octave, the utility's, passes the dry signal below it and the
  amp above, after `output_db`. The amp's highpasses turn its low end round
  near the crossover, a guitar voicing's by half a turn and more, so the dry
  signal is turned as far first, fitted when the amp is made to the phase of
  the amp's own filters over two octaves either side of the crossover. The
  fit is chosen among the turns of a highpass's lead: none, one first-order
  allpass with the polarity flipped, or two allpasses, their corners under
  four times the crossover. Each ends in phase high up, where the amp's own
  highpasses have stopped turning it too, so the dry signal blended with the
  amp above the crossover meets it as it would with no crossover. The two
  halves then sum flat: for every voicing through `matched`, `none`, `1x12`
  and `4x12`, with crossovers at 60, 100 and 200 Hz, a quiet tone comes out
  between the two halves' levels, within a dB, an octave either side. The
  fit takes the tone knobs as they are at the start of the song; a lane on
  `bass_db` moves the amp's phase near the crossover a little. The fit is
  part of the device's signature, so an edit of a knob that changes it fades
  to the new amp, as a change of voicing does, rather than gliding; the
  fourth review found the allpasses' state carried across another fit.
  Driven, a bass's low E at 41 Hz comes through within a dB of its
  level, its harmonics from the amp over it. This is how a DI bass and its
  amp are blended, and an 808's sub kept clean under grit. `mix_percent`
  then blends above the crossover only: from two octaves over it, at 1 and
  at 3 kHz, a mix of 50 or 0 is within a dB of the same mix with no
  crossover, for every voicing and cabinet above. At 0 the output is the
  input through the crossover, at its level at every frequency and its top
  the way up it went in, but with its low end's phase turned, not bit for
  bit. The fifth review found a fit free to choose its polarity ending half
  a turn round up top, which cut a mix of 50 by 6 dB at 3 kHz and turned a
  mix of 0 upside down there. Mixing the
  whole dry signal under the crossover's sum instead cancelled it at the
  crossover, where the sum is half a turn round; the second review found it.
  The third found that without the dry signal turned, the halves met out of
  phase through the guitar voicings and cabinets: a crossover at 100 Hz
  through `crunch` and its 4x12 dipped 14 dB.
  It changes the device's structure and is not a lane.
- **Without a crossover, a `mix_percent` under 100 does not keep the low end.** The amp's
  highpasses and the cabinet's turn the lowest notes round, so the dry signal
  mixed straight under them partly cancels them. At 50 through the `8x10`,
  41 Hz comes out 8 dB under the dry signal and 31 Hz 15 dB under, though
  each path alone is level. With no cabinet the blend holds. The review of the
  pull request found it. On a copy of the person's song BLITZ, its 808 through
  `voicing: bass` at 18 dB gain and `output_db` −6: blended at 50, the sub
  under 60 Hz lost 9.3 dB, about 3 more than the levels account for; over a
  crossover at 100 Hz it kept all but 0.1 dB, and 1 to 4 kHz rose 6 to 13 dB.
- **Lanes:** `gain_db`, `bass_db`, `mid_db`, `treble_db`, `output_db` and
  `mix_percent`. A change to `voicing`, `cabinet` or `clean_below_hz` changes
  the device's structure: an edit while playing fades to the new amp.
- **The cost.** On this Mac, ten seconds at 48 kHz take 0.18 s through
  `crunch` and 0.46 s through `lead`.
- **The agent** adds one with `daw effect add SONG TRACK --type amp` and
  sets it with `daw set`. `daw describe effects.amp` says what each voicing
  and cabinet does. **In the app** Add Effect › amp puts a panel in the chain
  from `describe`, with menus for the voicing and the cabinet.

## Decisions

- **Voicings and cabinets by kind, not by product.** Clean, crunch, lead and
  bass are the kinds of amp the book's advice needs; 1x12, 2x12, 4x12 and
  8x10 are the cabinets a guitar or bass is miked through. They are not
  emulations of a particular amp or speaker.
- **Cabinets built from filters, not impulse responses.** A recorded
  cabinet sounds more real, but it needs a way to load an audio file into an
  effect, which the reverb's impulse response on the backlog needs too. That
  is better built once for both. Filters need no file, and every song renders
  the same everywhere.
- **The tone stack after the stages, as equalizer bands.** A real tone stack
  sits between stages and its knobs interact. Bands are simpler to read and
  to automate. The cost is that the knobs do not change how the amp breaks
  up: the voicing's fixed filters before and between the stages do that.
- **No power amp stage.** The stages are the preamp. A power amp's
  compression and sag are left out until a mix needs them.
- **The cabinet turns nothing up.** Untrimmed, the first 4x12's bump put a
  driven 110 Hz note at +6.4 dBFS, and the render refused it. Trimmed to
  its loudest frequency, a driven signal comes out near full scale with
  `output_db` at 0, as the overdrive's does.
- **Eight times for `lead`.** At four times, a driven 4321 Hz note through
  `lead`'s three stages folded back 37 dB under it; at eight, 59. The others
  stay at four, where they fold back about 50 dB or more under notes up to
  7 kHz.
- **A crossover for the clean low end, not a phase-matched blend.** A dry
  signal mixed under the amp cancels where the amp's highpasses turn the
  phase, which is a real amp's problem too. A crossover is how bass and 808
  chains keep the low end clean, and it changes only the amps given one.
  There, the dry signal is turned to meet the amp only over the octaves the
  two halves share, which a fitted allpass does closely; turning it to meet
  the amp at every frequency, for a plain blend, cannot be done with an
  allpass. Its filters are the utility's `mono_below_hz`.
- **The kernels are the clipper's.** `clipper::kernels` builds the
  interpolation and decimation kernels for both, so they have one design.
  The clipper's own output is unchanged.

## Not done

- A cabinet from an impulse-response file, with the reverb's.
- A power amp stage with sag, a presence knob, and knobs that interact as a
  real tone stack does.
- A noise gate in front for high gain: the `gate` does it now, before the amp.
- Mic placement on the cabinet.

Nobody has heard it yet. It is checked on generated tones in the Rust and
Python tests.
