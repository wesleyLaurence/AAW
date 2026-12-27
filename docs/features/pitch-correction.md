# Pitch correction — implemented December 27, 2026

A `pitch_correction` hears one voice's pitch and moves it onto the nearest
note of a scale: hard and fast, the voice steps from note to note, the
tuning heard as an effect; slower, keeping its vibrato and some of its
wander, its notes are only brought onto pitch.

```yaml
tracks:
- id: vocal
  effects:
  - {type: pitch_correction, root: A, scale: minor}          # tuning not heard
  - {type: pitch_correction, speed_ms: 0, vibrato_percent: 0, drift_percent: 0}  # heard
```

It came from the person's mix skill, written from *Zen & the Art of
Mixing*. The book treats tuning as a job of its own that the mixer is
sometimes given: tuning meant to be heard is a voice snapped hard to the
notes with its vibrato and drift flattened, and tuning not meant to be heard
takes care, fixing only what pulls a listener out of the song. Before this
the skill could only report the notes that were off, by bar.

## What it does

| Field | Range | Default | What it does |
|---|---|---|---|
| `root` | `C` … `B` | `C` | The scale's root |
| `scale` | the MIDI `scale` effect's 14 | `chromatic` | Which notes the voice is moved to |
| `speed_ms` | 0…1000 | 20 | How fast the correction reaches the pitch: a time constant, at 0 at once |
| `vibrato_percent` | 0…100 | 100 | How much of the voice's vibrato is kept |
| `drift_percent` | 0…100 | 50 | How much of its slow wander around a note's centre is kept |

- **Hearing the pitch.** Every 5 ms the voice's period is found by YIN (de
  Cheveigné and Kawahara's difference function, normalized by its running
  mean) on the sum of the channels brought down to about 12 kHz, from 40 to
  1500 Hz, then refined at the song's rate around the lag found and between
  frames. A window under -60 dBFS, or one whose best lag is not clearly a
  period, is unvoiced: a breath, a consonant, a rest. These pass as they
  came. A pitch more than 2 semitones from the median around it is taken to
  be a mishearing, and the median stands for it, when no 5 ms beside it
  agree with it, or when it is an octave, a twelfth or two octaves away
  (YIN's half or double period) for under 25 ms; longer, it is a note, as
  in an octave bass line. Where the notes change, about 15 ms on either
  side is heard as no pitch and keeps the correction before it: in a run
  of short notes moved different ways, a few cents of each.
- **Looking ahead.** The pitch is heard 100 ms ahead of the frame being
  played, so the decision for a frame sees as far after it as before. The
  note is the scale's nearest to the median pitch over that span, of the
  pitches within 0.9 semitones of the one sung: a median keeps the edge of
  a change of note where it is, a span of about a vibrato's cycle takes the
  vibrato out, and a short note between two others, all of whose pitches
  are a semitone or more from it, is a note of its own (a 60 ms D between
  two Cs stays a D). A note switches only when the
  median is past 60% of the way to the next (a semitone step sung 30 cents
  flat is the next note), so a voice between two notes holds the one it
  took.
- **What it is moved to.** Within a note the pitch is three parts: its
  centre, the mean of the note's pitches since it began, over at most
  0.4 s and up to 100 ms ahead; its drift, the mean of the 100 ms either
  side less the centre; and its vibrato, the rest. The centre goes onto the
  note, `drift_percent` of the drift and `vibrato_percent` of the vibrato
  stay, and `speed_ms` smooths the correction toward that. A note's own
  pitches are those within 0.9 semitones of the one sung, however far that
  is from the note it is moved to, so the next note is not averaged into
  this one; its centre counts those within 0.45, so a slide into a note is
  not counted in where it sits (3 cents after a slide of two semitones).
- **Moving it.** The input goes through a delay read faster or slower than
  it is written; read faster, its pitch goes up and the delay shrinks. When
  the delay has moved a period (at least 4 ms) from where it rests, it
  jumps back by a whole number of periods, adjusted by up to 5% to where
  the two readings line up best, between frames, over a crossfade a period
  long (4 ms at least), lined up on what each reading is about to play.
  For a voice the join is a period repeated or left out. Between frames the input is read through a 16-tap Kaiser-windowed
  sinc. Sines from 110 to 1320 Hz, 20 to 45 cents off, come out on their
  notes within 0.1 cent, with what else there is more than 60 dB under the
  note in every 50 ms, joins and all.
- **The formants move with the pitch,** as on a tape run faster: 6% for a
  semitone. A correction of a quarter tone is not heard as a change of
  voice; one of two semitones is.
- **It is 130 ms late** (6260 frames at 48 kHz), the span ahead and the
  window heard, and the renderer makes up for it. The delay rests there.
  While the voice sounds, it jumps by whole periods toward rest whenever
  it is more than 0.6 of a period (and 4 ms) away, so it stays within
  that: 4 ms for a voice at 250 Hz, 14 ms for a bass's low E. Nearer rest
  than that it cannot come while the note goes on, since only a whole
  period is a join not heard. A join is found among the lags at about
  12 kHz, then frame by frame up to the best near that, then between
  frames: a bass's costs a few periods of work, not a whole search's. A
  period an octave or two under the last keeps that multiple of it for
  the joins, a whole number of the voice's periods whichever was right.
  When the voice stops, the correction lets go within 30 ms whatever
  `speed_ms` is, and the delay jumps no more: breaths and consonants pass
  at the song's pitch, as late as the delay was. When all that the fade
  would play from either reading is under -60 dBFS, both channels at full
  band, it fades back to rest over 4 ms, a jump not heard in silence;
  from there, silence or a click is the input that late, bit for bit, as is
  all of it with nothing ever corrected. A recording whose floor is over
  -60 dBFS stays within that 0.6 of a period until it is quiet. A new device reads
  silence until its delay has filled.
- **One voice.** The channels are heard as one and moved together: a
  stereo lead is moved as one, a silent channel stays silent. Chords, a
  choir or a mix have no one period, and come out with their notes moved
  together or not at all.
- **Bypassed, it stays in the chain** as its input late by its latency,
  still hearing the voice: the song's alignment does not move when it is
  turned off, and turned back on while playing it carries on, where a new
  one would read silence for 130 ms, its correction coming in at
  `speed_ms` as at a note's start. Turned off in the middle of a note it
  lets go of the correction at once and goes back toward rest by whole
  periods while the note goes on, the rest of the way at the next quiet.
  A render of it bypassed from the start is the input as it came, and its
  report says `bypass: true`.
- **Lanes:** `speed_ms`, `vibrato_percent` and `drift_percent` glide,
  read at the time of what is played, so a change is heard where it is
  drawn and not 130 ms before. A
  change of `root` or `scale` while the song plays carries on with what was
  heard and the delay as it was, the new notes from the next 5 ms on: a new
  device would read silence for its first 130 ms. Its `id` is part of what
  it is, so of two in one chain each carries on only from itself.
- **Measured on 30 seconds of a sung acapella** (a scratch copy), made 35
  cents sharp throughout. The pitch's median distance from the nearest
  semitone went from +30 cents to +3 with the defaults and +1.7 hard
  (`speed_ms` 0, `vibrato_percent` 0, `drift_percent` 0). Its level moved
  under 0.01 dB, and what is above 4, 8 and 12 kHz under 0.1 dB. Nobody
  has listened to it yet.
- **The cost.** On this Mac the 30 seconds rendered in 2 s, the song and
  its track included.
- **The agent** adds one with `daw effect add SONG tracks.T --type
  pitch_correction`; `daw describe effects.pitch_correction` says what it
  does. The app's panel is drawn from `describe`.

## Decisions

- **A delay read at another speed, not a phase vocoder or PSOLA.** A
  vocoder smears the transients a voice's consonants are made of. PSOLA keeps the
  formants, but needs each period's mark, and a wrong mark is a click. The
  delay keeps the sound whole between joins, and the joins fall a whole
  period apart where the voice repeats itself. The formants moving with
  the pitch is the cost, small for the corrections tuning makes.
- **Joins found between frames, by a cosine.** At first a jump was a
  whole number of frames, and a sine at 880 Hz, 54.5 frames a period, was
  joined up to half a frame out of phase. Between frames by a parabola
  through the correlation's top, a short period was still off by a few
  thousandths of a frame: at 1318 Hz, 36 frames a period, each join left
  something 56 dB under the note. A cosine of the period through the same
  three points is exact for a sine, and leaves it more than 63 dB under.
  The period itself is refined the same way.
- **A sinc between frames, not a cubic.** The delay is read between frames
  nearly always, and a cubic's loss in the top end changes with where
  between them: on the acapella it took 0.4 dB off what is above 8 kHz.
  The sinc's is under 0.1.
- **Looking ahead 100 ms.** At first the note was decided from the pitch
  so far, and a voice between two notes with a vibrato flipped between
  them on each cycle. Telling a vibrato from a change of note from the
  past alone takes a smoothing, and a smoothing slow enough would hold
  each new note back toward the last for as long. Hearing ahead lets a
  median decide at the change itself. The latency is compensated, as a limiter's look-ahead is; it
  would only be felt by someone singing into it while recording.
- **Root and scale as the MIDI `scale` effect's.** The same names and the
  same 14 scales, so a song tuned to A minor names it once the same way.
  The default is `chromatic`, which needs no root.
- **The defaults keep the vibrato and half the drift.** The book's
  unheard tuning: notes brought onto pitch with the voice's own movement
  left. The heard effect is three fields set to 0, which `describe` says.

- **Found in review** (four, all fixed with tests that fail without the
  fix): a new device's first 130 ms repeated its first frame, a position
  before the ring's start stopping at its first frame rather than wrapping
  into its silence; a change of root or scale made a new device, silent
  for 130 ms; after a correction the delay stayed up to a period from rest
  for good, the part early or late against the song; and two in one chain
  could take over each other's input, without the id in the signature.
  The second review found six: a note shorter than the 200 ms span was
  pulled onto the notes around it; a note sung over 0.75 semitones from its
  target, possible on a scale with gaps, lost its vibrato, since only
  pitches that near the target were counted; joins were lined up on what
  had played rather than what the fade would play; after a phrase the
  correction let go at `speed_ms`, seconds at a slow speed, resampling and
  jumping through the breaths after it; the delay went back to rest under
  any unvoiced sound, not only silence, a jump heard in a tail; and an
  effect added during play in front of another of its kind took that one's
  state, the one already there starting silent. The engine now lines a
  new chain up with the old one by the longest run of signatures they
  share, for every kind of device. The third found three: two of a kind
  side by side are the same signatures whether one was added after the
  other or in front, so the first goes on (now said, and tested; ids tell
  them apart); a short note more than 2 semitones from the notes around
  it was taken for a mishearing, which now needs the hops either side to
  disagree with it; and turning bypass off while playing made a new
  device, silent for 130 ms, where now a bypassed one stays. The fourth
  found three: an octave misheard for more than one hop passed as a note,
  its half period then used for the joins, where now a pitch an octave, a
  twelfth or two octaves from the span is a mishearing however long it
  lasts; bypassed in the middle of a note, it went back to rest by a jump
  not lined up on the voice, heard as a comb (a sine came out 15 dB over
  what was left, now more than 50 under); and on a recording never under
  -60 dBFS the delay could stay a whole period from rest, where now joins
  bring it within 0.6 of one while the voice sounds. The fifth found five:
  lanes were read 130 ms early; an octave held as a note (an octave bass
  line's short notes) was always taken for a mishearing and moved the
  other note's way, where now only one under 25 ms is; the fade back to
  rest could play input past what was found quiet, and the quiet was
  measured on the low, summed analysis signal, so out-of-phase or
  high-only sound passed as silence, where now every hop the fade would
  play is measured as heard; and a join on a low note searched frame by
  frame over its whole reach, 144 thousand multiplies in one frame at
  41 Hz and 16 times that at 192 kHz, where now it searches at the
  analysis rate first. The sixth found one: the period for the joins
  carried on from the note before, so a new note's first join could be by
  a period not its own; it is now let go when the voice stops, and no join
  is made until the new note has one. The seventh found one: turned back
  on in a note, the whole correction came in within 5 ms whatever the
  speed, since it went on being reached while bypassed; bypassed, none is
  applied now. The eighth found two: a step of a semitone needed the voice
  three quarters of the way across, so one sung 30 cents flat was pulled
  back to the note before, where now past 60% of the way is the next; and
  a change of the session's rate while playing took over what was heard
  at the old rate, counted in its frames, where now it starts afresh.

## Not done

- A note's pitch edited by hand: one sung note moved, its drift or its
  vibrato straightened, its timing moved, offline in the way of Melodyne.
- Formants kept where they are while the pitch moves.
- The notes taken from a MIDI clip in place of a scale, so a melody known in
  advance is what the voice is moved to.
- A reference other than A at 440 Hz.
