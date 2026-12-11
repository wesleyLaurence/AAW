# The agent at work, in words — implemented December 11, 2026

While the agent works, the panel says what it is doing on one line at the
conversation's foot, in a musician's words, "Listening to the drop", then
"Setting the 808's level", with a small picture that moves the way the
work does and light crossing the words. The line is only there while the
work is: when the agent's words come it goes, and nothing of the commands
stays in the conversation. Asked for by the person after using the panel,
who never opened "Ran 5 commands", read the shell lines under it or wanted
the red cross a failed command left, and treats the agent's work as a
black box they like to watch. A mockup that moves is on the canvas "Agent
panel — activity line"; its trail after the turn was not built (below).

## The line

The conversation ends in the live line while the agent works and no words
stream: a 14-point picture in the agent's color, then the step at 12
points, medium, in the dim text color, with a band of near-white crossing
it left to right. A new step rises in from below as the last rises out, in
a little over a quarter second; a step stays at least 0.6 seconds, so a
burst of quick commands does not flicker, and the latest of a burst is the
one shown after. The line shows:

| When | The line |
|---|---|
| The agent is not working | Nothing |
| Its words are streaming | Nothing; the blinking bar at their end says it works |
| A request, a question or a plan waits for the person | Nothing; the card is there |
| The last thing in the turn is a tool, running or returned | That tool's step, held until the next thing comes |
| The person's message, the agent's words that ended, an answered card | Thinking |

Tools are no rows of the conversation, whether they returned, failed or
came from a resumed thread's record; the panel keeps them in its entries
for the requests that answer them. A failed command has no mark anywhere:
the agent works past it, and when it cannot do what was asked its words
say so. Claude Code failing is still the bar above the field. The header's
spinner is gone, the line saying the agent works; Stop stays.

The band crosses once a bar of four beats at the song's tempo, halved or
doubled until a pass takes 1.2 to 2.4 seconds: 1.71 seconds at 140 BPM,
1.46 at 82. With Reduce Motion the words and the picture hold still, and a
new step fades in without rising. VoiceOver reads the step, and the line
is marked as updating often.

## The words

`AgentActivity` in `AgentActivity.swift`, pure and tested, gives a tool's
step: the words, and the kind of work that chooses the picture.

**The model's description first.** Claude Code has the model write a short
`description` with each shell command; 3,185 of the 3,211 shell commands
run in the person's song folders and Untitled projects by December 11,
2026 had one. The line says it in "-ing": the first word, and a verb after
"and" or "then" that ends the clause or is followed by a word such as
"the", turned when it is one of about 200 verbs the panel knows ("Render
and measure the drop" reads "Rendering and measuring the drop"; "the hats
and pad sounds" is left alone). A description of several clauses longer
than 52 characters keeps its first ("Set the lead's level, add EQ
and limiter, render and measure" reads "Setting the lead's level").
One already in "-ing", or starting with a word the panel does not know as
a verb, is said as written. A batch's `--label` is read the same way. The
panel's prompt tells the agent that the person sees these descriptions and
never its commands, and to write them as a musician would, a few words in
"-ing" naming the song's own parts, with no path, flag, file or tool name.

**The command's words without one,** from the `daw` verb, or the program
when the line has no `daw`:

| Kind | Words | From |
|---|---|---|
| Reading | Reading the song; Reading your markers | `daw get`, `inspect`, `map`, `status`, `timeline`, `changes`, `key`, `schedule`, `check`, `model`, `projects`; `marker list` |
| Looking up | Looking it up | `daw describe`, any `daw` verb with `--help` |
| Listening | Listening; Comparing; Recording; Playing; Auditioning a sound | `daw listen`, `joins`; `compare`; `record`; `play`, `stop`, `locate`, `loop`; `samples audition` |
| Rendering | Rendering; Converting audio | `daw render`; `ffmpeg`, `sox`, `afconvert` |
| Levels | Setting levels; Switching a setting | `daw set` on a gain, pan, volume, level or send; `daw toggle` |
| Tempo | Setting the tempo | `daw tempo`, `daw set` on a tempo |
| Sound | Adding an effect; Shaping the sound | `daw effect add`; `effect`, `synth`, `patch`, `instrument`, `rack` |
| Notes | Writing notes | `daw clip`, `note`, `midi`, `pad` |
| Arranging | Arranging; Editing the song; Undoing; Taking something out; Placing a marker | `daw track`, `group`, `return`, `section`, `range`, `audio`, `send`; `set`, `batch`, `apply`; `undo`, `redo`; `remove`; `marker` |
| Automation | Drawing automation | `daw lane` |
| Searching | Finding sounds | `daw samples search` and the rest of `samples` |
| Importing | Bringing in a sound | `daw samples import` |
| Beats | Hearing the beats; Studying a sound; Studying a reference | `daw samples beats`, `hits`; `form`, `chords`, `sound`, `study`, `analyze`, `key`, `inspect`; `reference` |
| Stems, Transcribing, Exporting, Generating | Separating the stems; Transcribing; Hearing the words; Exporting; Generating a sound | `daw separate`; `transcribe`; whisper; `export`; `generate` |
| Files | Looking through files; Tidying files; Setting up the project | `ls`, `cat`, `find`, `grep`, `head`, `sed` and the like; `mkdir`, `cp`, `mv`, `rm`; `daw init`, `move`, `copy`, `fmt` |
| Downloading | Downloading | `yt-dlp`, `curl`, `wget` |
| Waiting | Waiting | `sleep`, `until` |
| Working | Working it out; Working | `python3`, `jq`, `awk` with no `daw` in the line; anything else |

Of several `daw` commands in one line, the slowest says it, the one the
person waits on: separating, transcribing and generating, then rendering
and exporting, then listening and measuring, then edits, then reads. So
`daw set … && daw render … && daw listen …` is Rendering, and `daw listen …
| python3 …` is Listening. A `cd` and variables set first, and `uv run`
before `daw`, are skipped.

**The kind is always the command's,** even when the words are the
model's, so the picture never rests on what the model wrote. Other tools:
Read is Reading NAME, or the song's notes for `SONG.md`; Edit and Write are
Writing NAME, or Updating the song's notes; Grep and Glob are Searching
files; a skill is Following the NAME skill; WebSearch and WebFetch search
and read the web; TodoWrite is Planning; Monitor is Waiting; anything else
says its description, or Working.

## The pictures

`ActivityGlyph` in `AgentActivityLine.swift` draws each kind on a
14-point square in a SwiftUI canvas, moving with the clock: three dots
breathing in turn for Thinking and Working; a page with a line scanning it
for Reading, Looking up and Files; five bars rising in turn for Listening;
a waveform drawing itself for Rendering; three faders moving for Levels; a
dial's pointer turning for Sound; three notes lighting up a step at a time
for Notes; a block sliding into place for Arranging; a curve drawing for
Automation; a metronome's pendulum swinging at the song's tempo for Tempo;
a magnifier circling for Searching; an arrow landing in a tray for
Importing and Downloading and rising out of it for Exporting; four onsets
ticking on the song's beats for Beats; two bars parting for Stems; a note
pulsing over a wave for Transcribing; a spark growing for Generating; a pen
moving for Writing; a clock's hand turning for Waiting.

## Tests

`AgentActivityTests`: descriptions in "-ing", clauses cut, words left as
written; the description over the command's words with the command's
kind; the command's words for `daw` verbs, a chain, `cd` and `uv run`
first, `--help`, a batch's label and programs with no `daw`; other tools;
every `daw` verb with words of its own; the hold and the period.
`AgentPanelTests`: the line over a turn's entries (idle, streaming, a card
waiting or answered, a tool running and returned, words ended), tools
being no rows, and a stand-in's command keeping its description as its
step. A scripted run of the debug build over a stand-in that spoke,
failed a command and spoke again pictured the two replies with no tool
row, mark or spinner between them, and every kind's picture and the band
were rendered in three frames a third of a second apart; the line
mid-turn in the window was not pictured, since `--ask` pictures a turn
once it ends.

### Decisions

- **Nothing stays after the turn.** The design proposed a faint trail of
  what changed, "Listened · set the 808's level · rendered", that opened
  into the steps; the person never looks at the steps, wants the window
  kept to their words and the agent's, and has seen the steps as only
  temporary in the apps they use. The tools' results stay in the panel's
  entries; Claude Code's record keeps them all.
- **The model's description, not a fixed label.** The design had the
  live words fixed per kind, short and never wrong; the person wanted
  the high-level sentence other apps show, "Shaping the layout", which is
  this description. It names the song's parts, which a fixed label could
  only guess from paths. The fixed words stay for a command without one.
- **"-ing" in the panel and in the prompt.** Claude Code asks the model
  for descriptions in the imperative; the prompt asks for "-ing", and the
  panel turns an imperative one in case the model keeps to Claude Code's
  form. Turning only the verbs it knows keeps a noun phrase from becoming
  "Songing map".
- **The command chooses the picture.** A picture from the description
  would move with the model's wording; from the command it is always the
  work that ran.
- **The slowest command of a chain,** not the first or the last: the
  person sees the step they wait on.
- **The line holds a returned tool's step** until the next thing comes,
  rather than going back to Thinking, so it does not flick between a step
  and Thinking while the model reads what came back.
- **The band at the song's tempo,** so the line moves with the music; a
  pass kept between 1.2 and 2.4 seconds, as the light in other apps moves.
- **Approvals are as they were.** The design led the card with the
  description as a question; the person asked only about the tools, and
  the card shows what is allowed.
