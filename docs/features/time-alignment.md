# Time alignment and polarity (implemented 2026-12-26)

Status: built in the pull request that took the last of Tier 2 in the gap
analysis of *Zen & the Art of Mixing*. Before it a track could be flipped
with a utility's `invert`, and nudged only by moving its clips by hand, and
whether two tracks were out of phase was a guess from the low bands of
`daw compare`.

## What

```sh
daw align SONG close room            # measure, then line room up to close
daw align SONG kick-in kick-out --dry-run
daw align SONG snare-top snare-bottom --section verse --max-ms 10
```

`daw align PROJECT A B` lines up two tracks of one source: two microphones
on a drum, a close one and the overheads, a bass's DI and its amp. It
renders the song as it plays, reads the two tracks' stems, and measures how
far B trails A and whether it is A's polarity flipped. Then, as one undo
step, it holds back whichever is earlier by a utility of id `align` at the
head of its chain, with `delay_ms`, and flips B in its `align` utility when
the two are of opposite polarity.

```json
{
  "a": "close", "b": "room", "section": null,
  "measured": {"offset_ms": 3.43, "offset_frames": 164.63, "polarity": "inverted",
               "correlation": -0.956, "correlation_now": -0.095, "clarity": 6.96},
  "align": {"close": {"delay_ms": 3.438, "invert": "none"},
            "room": {"delay_ms": 0.0, "invert": "both"}},
  "clear": true, "changed": true, "project_sha256": "…"
}
```

- `offset_ms` and `offset_frames`: how far B trails A as the song plays now,
  negative when it leads, to a fraction of a frame.
- `polarity`: `same`, or `inverted` when the two are each other flipped,
  or `unclear` when their correlation at the offset is under 0.2 either way:
  they sum about as well flipped or not, B's polarity is left as it is, and
  a `note` says the low bands of the two together decide it.
- `correlation`: how alike the two are at that offset, −1 to 1; under 0 for
  `inverted`. `correlation_now` is the same at no offset: how they sum now.
- `clarity`: how far the offset's peak stands over every other offset in the
  window. Two takes of one source score several times; unrelated parts, or
  a steady tone, whose every period is a peak, score under 2, and align then
  refuses and changes nothing (`--dry-run` reports it with `clear: false`).
  It refuses too when the best offset is at the window's edge, where the
  two may be further apart than `--max-ms` looks, and when the peak's lobe
  fills the window, leaving nothing to stand over (clarity 0).
- `align`: each track's `align` utility as it will be, or is.

`--section` measures over one section, where the two play together.
`--max-ms`, 30 unless given and 100 at most, is how far apart they are
looked for: 30 ms is ten metres of air. `--dry-run` measures and says what
would change, and changes nothing.

The utility has a new field for it:

| Field | Range | Default | What it does |
|---|---|---|---|
| `delay_ms` | 0…100 | 0 | Holds the signal back, the nearest whole frame at the song's rate |

A utility's delay is not latency: the engine does not make it up, which is
the point of it. Set by hand, it is a track's delay as other DAWs have one.

## Why

The book puts phase coherency first on drums: snare top and bottom, kick in
and out, overheads against the close mics, a DI against its amp, a piano's
mics and every stereo pair. Flip the polarity first, then time-align what is
left with a tool made for it. Two tracks of one source a few milliseconds
apart cancel each other at a comb of frequencies; 3.4 ms apart, the first
notch is at 147 Hz, in a kick's body. By ear an agent cannot hear it, and by
trial flips it can only find the polarity.

## Design

- **The song as it plays.** Both tracks are rendered in one pass of the
  whole song (`aaw_engine::offline::stems`), their stems kept in memory
  before the master's gain and end fade, which are the same in both, and
  with mute and solo left out, a track's, a group's, a return's and a
  Sampler pad's: they are how a person listens, so a muted
  track, or one another's solo silences, is measured as it would sound.
  The caches of devices of the person's own are made from that song too,
  so a device's input is as it would sound, and is the cache a render of
  the song unsoloed finds. The
  chains are in it, so an equalizer's phase is measured with the track,
  and so is an `align` utility already there: a second run reads what is
  left, which is nothing, and changes nothing.
- **The offset from the phase transform.** The two mono sums are cut into
  blocks of 16384 frames or more under a Hann window, half a block apart,
  each zero-padded to twice its length. Their cross-spectra are summed and
  each bin divided by its magnitude to the power 0.8 (GCC-PHAT, short of
  the whole phase transform). Every band the two share then says where the
  offset is, a kick's lows no more than a snare's crack, and the peak is a
  few frames wide rather than a low note's period. A parabola through the
  peak and its neighbours gives the fraction of a frame.
- **The polarity from the plain correlation.** At that offset, the plain
  correlation, which the lows weigh most in, as they do in a sum. Its sign
  is the polarity.
- **Clarity, and a refusal.** The peak's lobe runs out to where it stops
  falling on each side; clarity is its height over the highest of the
  correlation outside it. In the tests, two takes of one drum score 7, a
  bass DI against its clipped amp 3.2, unrelated drums or noise 1.0 to 1.2
  and a steady sine 1.6. Under 2 nothing is written.
- **The earlier one held back.** A track can only be delayed, so the one
  that arrives first waits for the other, as the close mics wait for the
  overheads. What both `align` utilities hold back now is counted, and B is
  the one changed: A keeps its delay, so a kit lined up a pair at a time to
  one track (`daw align SONG overheads kik`, then `overheads snare`, or
  `close room` then `close top`) stays lined up. Only when B would have to
  play early does it hold nothing and A wait for it instead. A track lined
  up before may have been lined up to either of them, and align keeps no
  record of to which: so whenever A's or B's delay or polarity changes and
  other tracks hold an `align` of their own, a `note` names them all, to be
  lined up again to the track they were lined up to. A bypassed
  `align` utility is heard as nothing, as the render skips it: it counts as
  no delay and no flip, and is written whole and switched on when the two
  need it, or left as it is when they do not; one bypassed with gain, pan,
  width, mono or lanes of its own is refused, as switching it on would
  sound them. What a utility holds back is counted as the render plays it,
  in whole frames, so a delay set by hand to a fraction of one counts as
  the frames it plays.
- **The delay in whole frames.** `delay_ms` is rounded to the nearest frame
  at the song's rate, and align writes it to a thousandth of a millisecond,
  which rounds back to the same frame at any rate up to 192 kHz. Half a frame
  left over at 48 kHz is 10 µs, 2 dB down at 20 kHz in the sum of two
  identical takes, and real takes differ more than that up there. Under
  three quarters of a frame left, half a frame and a quarter for how finely
  a lag is read, the delays are kept: two takes half a frame apart would
  otherwise gain a frame on one run and give it back on the next.
- **A delay changed while the song plays.** Every utility keeps the last
  100 ms of its input, a delay or none, which it leaves out of its output
  at 0. The delay is not part of the utility's signature, so a changed one
  keeps the song's structure: the new utility takes over the old one's
  input and crossfades from the old delay's tap to its own over 20 ms, as
  the delay effect's time does, with no silence while it fills. The input is
  handed on by swapping the two rings, not copying them; a crossfade still
  going when another edit lands goes on where it was, and one interrupted
  by another delay goes on under the new crossfade, which fades from it as
  a whole; only a third delay within one crossfade takes the first as the
  tap heard more of it. The utility's id is in
  its signature, so a new `align` utility takes over only an `align`
  utility's input, never another utility's further down the chain. A utility
  added, switched on, or with its polarity or mono changed is another
  device: the song fades through silence, as for any such edit, and a delay
  in it starts afresh, silent for its length on that track.
- **One undo step.** A utility added at index 0, or the fields of the one
  there, set in one `batch`, labelled "Align B to A", refused unless the
  song is the one measured, the `project_sha256` of the song read from
  disk: a render takes seconds, and the person may edit the song meanwhile,
  or have an edit the host has not saved yet. An `--expect` must be that one
  too.

Measured, in the tests: a drum and its room take, 163 frames later, flipped,
dulled by a 6 kHz lowpass and under a noise of its own, read as 164.6 frames
(the lowpass holds the lows back 1.7), inverted, correlation −0.96; after,
the two stems correlate over 0.9 at no offset and the close one is the same
165 frames later. A half-frame offset is read within 0.15 of a frame. On
BLITZ, its drums against a copy of their own stem 2.5 ms later and flipped
read 2.5 ms, inverted, correlation −1.0, clarity 16.8; its drums against its
bass, clarity 1.01, refused. One run takes about as long as a render of the
song: 1.8 s for BLITZ.

## Decisions

- **The earlier one delayed, not the later one advanced.** Moving the later
  track's clips earlier would keep the earlier one where it is, but a clip
  is placed in beats, may be warped or looped, and a MIDI track has none to
  move. A delay at the head of a chain works on any track.
- **On the utility, not a field of the track.** The utility already holds
  the polarity, and a delay beside it is the pair a time-alignment plugin
  is. A track's delay field would be another place for the same thing.
- **The phase transform short of whole.** Divided out entirely, the bins the
  two barely share count as much as those they do; with a power of 0.8 a
  bass's DI against its distorted amp reads right, and a drum against its
  room take as sharply.
- **What is not a reading.** The review found three ways a guess got
  written: a bypassed `align` utility counted as if it were heard, so its
  delay was added twice once switched on; a lobe that filled a short window,
  whose clarity came out infinite; and an offset past the window, clipped to
  its edge. Each now counts as nothing or is refused. The second found four
  more: a third track lined up to an aligned one reset that one's delay,
  breaking its first pair, so B is now the one changed; a bypassed utility
  switched on sounded its own gain or mono, so such a one is refused; a
  polarity was flipped on a correlation near 0, so under 0.2 it is left; and
  the batch did not check that the song was the one measured. The third
  found that a delay changing from none, or B's changing, broke pairs lined
  up to them without a word, and that an `--expect` of the host's unsaved
  song stood in for the measured one: the note now names every track lined
  up before whenever either track moves, and `--expect` must be the song
  measured. The fourth found lanes on a bypassed utility and a fraction of a
  frame set by hand; the fifth, a pair half a frame apart that a second run
  moved a frame, which the three quarters of a frame now keeps; the sixth, a
  delay changed while playing that fell silent until it filled, and a lane
  naming the utility by its place in the chain; the seventh, that the engine
  hands a device's state on only to one of the same signature, which the
  delay was part of, so the input kept was never handed on; the eighth, a
  crossfade restarted by any edit, another utility's input taken over, the
  rings copied on the audio thread, and the legacy fingerprint dropping
  every `delay_ms` at 0, a chorus's and a flanger's too, rather than a
  utility's alone; the ninth, a second delay mid-crossfade snapping to one
  tap; the tenth, a track soloed or muted to listen reported silent; the
  eleventh, devices' caches still made from the song soloed; the twelfth, a
  pad's own mute and solo still counted, and a reading that was not a
  number, which a device that blew up could leave, passing the refusal. A
  stem with samples that are not numbers is now refused before it is
  measured.
- **Windowed blocks.** With square blocks, the edges every block shares in
  both signals are a peak at no offset: a bass DI against its amp read 0
  frames instead of 60.

## Not done

- A fraction of a frame applied: the delay is whole frames.
- A group or a return lined up; align takes two tracks.
- A two-track correlation reading in `daw listen` for every pair of stems;
  `daw align --dry-run` reads one pair.
- Alignment that changes over the song, as a moving player's microphones'.
