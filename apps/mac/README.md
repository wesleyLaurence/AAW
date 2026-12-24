# Mac app

The native macOS app of [docs/archive/Rust-Swift-Update.md](../../docs/archive/Rust-Swift-Update.md),
through its last milestone, M9, and what was built since: it opens on a blank
project or on one it is given, shows its arrangement with each audio clip's
waveform and each note clip's notes, plays it with its effects and automation,
shows each change as it lands, whoever makes it, and lets the person edit the
mixer, the clips, the tracks and returns, each row's effects and its automation
lanes. An audio file dropped on the timeline is an
audio clip, which is moved, trimmed, faded and split there, and warped in
the clip panel. A key leaves a
marker where the song is playing, for the agent to read. A MIDI track's note
clips are made, moved, trimmed and copied, and their notes drawn and edited in a
piano roll; a MIDI file dropped on the timeline is a note clip, and a note clip
is exported as one. A browser finds
samples in the library's index and adds them to the song as audio clips and as
Samplers on MIDI tracks. An agent panel holds the project's conversations
with the person's own Claude Code, started in the project's folder, whose
`daw` commands land in the window. Save As… gives a project a
name and a place. The bundle holds `daw` and
the libraries it needs, and a menu item puts `daw` on the PATH.

The app holds no model logic. Opening a project makes the app its session host
([engine/README.md](../../engine/README.md)): the Rust core runs inside the app,
and `daw` commands from a terminal reach that same host, so the person and the
agent share one song, one transport and one undo history. An edit in the window
is a command to that host, as an agent's is. `daw status` shows `"host": true`
while a song is open, and lists what the person has selected.

## Build and run

It needs Xcode 16.2 (Swift 6), Rust and libsndfile, as the engine does, and
targets macOS 14.

```sh
./build.sh                          # build/AAW.app
open -a build/AAW.app               # a new Untitled project
open -a build/AAW.app path/to/project   # its .aaw, its folder, or the song.yaml in it
open "path/to/My Beat/My Beat.aaw"       # the same, by the app's own file type
./build.sh test                     # the Swift tests
./build.sh dist                     # build/AAW-0.1.0.zip, to share
```

To keep the app in the Dock, copy `build/AAW.app` to Applications and drag it
from there to the Dock, or, while it runs, choose Options › Keep in Dock from
its Dock icon. The Dock runs the copy it was given, so after a new build drag
the new one in, or copy it over the one in Applications. Its icon is
`AppIcon.png` beside this README, 1024 pixels with the corners transparent,
on Apple's grid: the shape 824 pixels wide, centered.

`build.sh` builds the Rust core as a static library, generates the Swift
bindings from it with UniFFI, wraps both as an XCFramework under `Generated/`,
builds the Swift package and `daw`, and assembles and signs the bundle.
Bindings and build output stay out of Git. After a first `build.sh`, `swift
build` is enough to compile Swift-only changes, and Xcode opens `Package.swift`
directly; the app to run is the one `build.sh` assembles.

If the checkout lives in a synced folder, exclude `.build`, `build` and
`Generated` from syncing, as with the engine's `target`. For Dropbox: `xattr -w
com.dropbox.ignored 1 .build build Generated`.

## The bundle

| In `AAW.app/Contents` | Holds |
|---|---|
| `MacOS/AAW` | The app, with the Rust core linked into it |
| `Helpers/daw` | The `daw` binary, built as the tests build it |
| `Frameworks` | libsndfile and the seven libraries it links (Ogg, Vorbis and its encoder, FLAC, Opus, mpg123 and LAME), copied from Homebrew |
| `Resources/Licenses` | The licenses of those libraries |
| `Resources/AppIcon.icns` | The app's icon, made by `build.sh` from `AppIcon.png` at every size the Dock and the Finder draw it at |

The app and `daw` are signed with `AAW.entitlements`, which asks for the
microphone under the hardened runtime and for memory made executable at run
time, which wasmtime needs for a real-time device of the person's own, and `Info.plist` says why the app wants the microphone
and speech recognition, which the system shows when the agent panel's
microphone is first pressed.
The app and `daw` load the libraries from `Frameworks`, so the bundle runs from
any folder, and on a Mac without Homebrew. `build.sh` stops if anything in the
bundle still links outside it and the system, or was built for a newer macOS
than `Info.plist` says the app runs on, which Homebrew's libraries are when the
Mac that builds is newer than that. It then runs the bundle's `daw` once. The
bundle is for the kind of Mac that built it, Apple silicon or Intel, not both.

The sample library, sample analysis and perception are Python and are not in
the bundle. The bundle's `daw` and the app's browser run them in the `.venv` of
the checkout the bundle was built from, or the Python `AAW_PYTHON` names. On a
Mac with neither, `samples`, `reference`, `listen`, `compare`, `check`, `timeline`, `joins`, `export` and the browser say
that Python was not found, and every other command works.

## The command line tool

**AAW › Install Command Line Tool…** makes `/usr/local/bin/daw` a link to the
bundle's `daw`. That folder is on the PATH of every shell, so a terminal or an
agent can then run `daw` from any folder, and its commands for a song open in
the app reach the app. The folder belongs to the system, so macOS asks for an
administrator's password. The app says what it will change first:

| At `/usr/local/bin/daw` | The menu item |
|---|---|
| Nothing | Offers to make the link |
| A link to this app's `daw` | Says so, and offers to remove it |
| A link to anything else, such as a copy of the app that has moved | Says where it points, and offers to point it here |
| A file that is no link | Leaves it, and says to move it away |

The link is to where the app is, so moving the app breaks it: choose the item
again from the app's new place. A downloaded app that has not been moved out of
its folder is run by macOS from a temporary copy, and asks to be moved first.
To make the link by hand, or in a folder of your own:

```sh
ln -s "$PWD/build/AAW.app/Contents/Helpers/daw" ~/bin/daw
```

In this checkout, keep to `uv run daw`. It runs the engine as it was last
built, where the link runs the copy made when the app was last built.

## Sharing the app

```sh
AAW_SIGN_IDENTITY="Developer ID Application: NAME (TEAM)" AAW_NOTARY_PROFILE=aaw ./build.sh dist
```

| Variable | Does |
|---|---|
| `AAW_SIGN_IDENTITY` | Signs the libraries, `daw` and the app with this certificate, the hardened runtime and a timestamp. Without it they are signed ad hoc |
| `AAW_NOTARY_PROFILE` | In `dist`, has Apple notarize the zip and staples the ticket to the app. It names a keychain profile, made once with `xcrun notarytool store-credentials aaw --apple-id ID --team-id TEAM` |

`dist` writes `build/AAW-VERSION.zip`. A notarized app opens on another Mac
as any downloaded app does. An ad hoc one is refused there until its user
allows it under Privacy & Security in System Settings. The app is not for the
Mac App Store, whose sandbox would keep `daw` from the app's socket and the app
from songs in folders of the person's choosing.

Signing with a certificate and notarizing have not been run: the Mac this was
built on has no Developer ID. What was tried in their place is in the plan's
[progress](../../docs/archive/Rust-Swift-Update.md#progress). Three things to know
before sharing a build:

- An ad hoc signature cannot use the hardened runtime: macOS then refuses the
  bundle's libraries, which have no team to match the app's. A certificate
  gives every part the same team.
- The binaries hold paths of the Mac that built them: the checkout, where
  `daw` looks for Python, and Cargo's folders, in the text of error messages.
- The libraries' licenses are in the bundle; those of the Rust crates the
  engine uses are not gathered, among them Signalsmith Stretch (MIT), which
  the engine links for time stretching. The `rubberband` program a song can
  name instead is not in the bundle.

## Projects

A project is a folder with `song.yaml` in it and, beside it, a `.aaw` named for
the folder: the app's own file type, which a double-click in the Finder opens
with the app and which carries the project's ID. The Finder draws the file and
the project's folder with the app's icon.
[docs/features/new-and-untitled-projects.md](../../docs/features/new-and-untitled-projects.md)
and [docs/features/project-file.md](../../docs/features/project-file.md)
describe all of this; in short:

| | |
|---|---|
| Launch | Opens a blank project called Untitled, 120 BPM and eight bars long until something is put in it, kept in `Untitled/` of the app's data folder until it has a name, with a `SONG.md` for what the song is for and an `AGENTS.md` that hands it to an agent ([what every session is given](../../docs/features/agent-context.md)); the app shows neither. There is no welcome window, and closing the last window quits |
| File › New (⌘N) | Another Untitled project, in a window of its own |
| A `.aaw` double-clicked in the Finder, or `open NAME.aaw` | Opens the project, launching the app on it with no Untitled project shown on the way, or brings its window forward. A `.aaw` that does not read says why and names the song file to open instead |
| File › Open… (⌘O), Open Recent | A project's `.aaw` or its folder, opened while the app goes on answering: its window comes when the host has the song, and a panel with Cancel says so when that takes over half a second. Open Recent is the app's own index of the projects it knows: a project whose folder was moved is found again by its bookmark, or by its ID when it is opened at a path the index does not know, one that is gone is listed and cannot be chosen, and an Untitled project a crash left is there. A folder duplicated in the Finder is given an ID of its own when opened |
| File › Export Audio… (⇧⌘R) | Opens a sheet over the window with the name, Start and End as bar, beat and sixteenth, a decimal sixteenth between them (the selected beats, or what the selected clips sound over when clips are selected, an audio clip's lead included, else the whole song, with Whole Song to put it back), the format (WAV, AIFF, FLAC, AAC, MP3), the sample rate, the bit depth (16, 24, 32-bit float) or for AAC and MP3 the bitrate, the level (as rendered, a true peak, a loudness or a gain) and the ceiling; Export writes what is heard over the range with the bundle's `daw export` into the project's `exports` folder, asking before replacing a file there, or where a save panel says for an Untitled project, rendering first when the song has changed. A problem with the range or the name is said beside the buttons and keeps Export gray. The options, not the name or range, are offered next time. The transport bar says "Exporting NAME…" while it runs and the window stays usable; a banner then shows the range, length, loudness, true peak, gain and warnings with Show in Finder, or the command's reason when nothing was written. The song does not change ([export in the app](../../docs/features/export-in-app.md)) |
| File › Export MIDI Clip… (⇧⌘E) | With one note clip selected, asks for a name and a place and writes the notes that play as a MIDI file, as `daw midi export` does |
| File › Save As… (⇧⌘S) | Asks for a name and a place. An Untitled project moves there. A project that has a name is copied, and the window carries on in the copy. Undo, the selection and what is playing carry on, and `daw` commands sent to the old path still land in the window |
| Closing an Untitled project | One that holds nothing is deleted. One that holds something, a track or a line written in its `SONG.md`, asks: Save…, Delete or Cancel. Quitting asks about each in turn |

The data folder is `~/Library/Application Support/AAW`, or what `AAW_DATA_DIR`
names. `daw projects` lists the projects open in the app, with the window in
front first.

The file type is declared in `Info.plist` as `local.aaw.project`, and
`build.sh` registers the bundle it builds with Launch Services (`lsregister
-f`), so the build owns `.aaw` before it is launched. When a double-click opens
another copy of the app, or none, see which copies claim the type with

```sh
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -dump | grep -B 20 'local.aaw.project' | grep path:
```

and register the one wanted with `lsregister -f PATH/AAW.app`.

## The window

| Part | Shows |
|---|---|
| Transport bar | Stop, a square that stops and goes to the beginning, play, a triangle that is green while playing and stops as Space does, Record, red while a take runs and dim while no track is armed, loop, a metronome toggle, the position as bar.beat.sixteenth with the beat the time signature counts, tempo, the time signature, the timeline's grid as a note value with its menu, "Exporting NAME…" while File › Export Audio… writes a file, and "Agent editing" while an agent's changes land |
| Ruler | Five strips: the loop brace, the sections, the person's markers, each a yellow flag at its beat with what it says in it as far as the next marker leaves room, the bars, with the start position as an orange flag, labelled as finely as the zoom leaves room: bar numbers zoomed out, then `5.2` at each beat and `5.2.3` at each sixteenth in the meter's own beats, a triplet grid's thirds on one, the bar brighter than the beat and the beat than the sixteenth, ticks between down to 6 points apart ([ruler beats](../../docs/features/ruler-beats.md)), and the time from the song's start as a clock, `0:00`, `1:15`, `1:00:00` past an hour, at the session tempo or through each step of a tempo lane, its labels and ticks following the zoom as the bar numbers do, minutes zoomed out and tenths of a second zoomed in ([time-ruler.md](../../docs/features/time-ruler.md)). A marker has a faint line down the lanes under it |
| Headers | Each track's name, effect chain, record arm (a dot, red while armed, faint on a track that cannot be armed yet: an audio track with no input, a MIDI track with no instrument), mute, solo, volume and pan, and under a track unfolded with the mark by its name, its send to each return; a group as a row of the same kind above its tracks, which sit in from the edge under it, with a mark before its name that folds them away and shows them again; a group in a group set in once more, with everything under it; then the returns and the master. The lower edge of a track's, a group's or a return's header drags its height, from one line of its name, mute and solo to 400 points, every selected row's when the row is one of those selected with Shift-click ([selected rows' height](../../docs/features/selected-rows-height.md)), every row's with Option; a double-click puts it back, the selected rows' or with Option every row's. Heights are kept in the project's `.daw/rows.json`, not in the song ([track height](../../docs/features/track-height.md)) |
| Lanes | Audio clips as blocks named by their sample, with the file's waveform, their fades and the beats of the file's beat map, a warped clip's through its markers with a small mark at the top where each is; a MIDI track's note clips as blocks named by their ID, with each note a bar from the lowest pitch to the highest; a looped note clip or audio clip with ↻ after its name, a mark at each wrap and its notes or its waveform drawn again from each, one that starts into its loop from there. Clips of a muted track, or of a track in a muted group, are gray, and selected clips are outlined. A group's lane shows its tracks' clips small, a strip a track, folded or not |
| Automation | Under every row while A has shown them: a lane for each automated parameter, with its name and range in the header and its points on the timeline joined as the song plays them, a shaped segment as its curve; the master's Tempo lane as steps in BPM. An audio clip that plays its file at its own speed draws its waveform and its beat map's beats through the tempo's steps, as it plays |
| Detail panel | Under the arrangement, one of two editors, which the two marks at its top left change between. A row's header shows Devices and a clip shows the clip: Audio Clip for an audio clip, Notes for a note clip |
| Devices | The effect chain of the row last selected: a panel for each effect with a control for each of its fields, a fold mark in its title that turns it into a strip with its name along it and a click on the strip opening it out; a rack as a frame around its effects' panels, with strips between them, under a title bar with its name, bypass, a mark that folds them all, Save…, Unrack, the moves and ×, an effect of the chain dragged onto a rack's strip moving into it and one of the rack onto the chain's strip leaving it, Make Rack and Unrack in the effects' menus; an equalizer as one curve of its bands over the spectrum of what it puts out while the song plays, a numbered point for each band, and under the curve the selected band's fields and the equalizer's Output, a gain after the bands that the curve has in it ([eq output](../../docs/features/eq-output.md)); a compressor with a display beside its fields, in two columns, of the last four seconds of the level reaching it, filled, the level leaving it as a line and the gain it takes off from the top, its threshold a line dragged up and down, and a reduction meter; a limiter and a clipper with a meter of the level reaching them against the ceiling and the reduction beside it; the most taken off held as a number from a play until a click, and a folded compressor, limiter or clipper a thin reduction bar along its strip ([dynamics meters](../../docs/features/dynamics-meters.md)); an analyzer as a strip with the two channels' levels, the momentary loudness and the spectrum of what passes through it, and Open Window under them. A MIDI track's chain starts with its instrument: the Sampler, with its sample's waveform, the part of it the keys play, its root note and the pad's fields; the Synth, with a header naming its patch, a column for its own fields and an octave of keys, one for each oscillator with its wave or its table's cycle drawn, the filter with its response, each envelope drawn with its handles, each LFO with its shape, the macros, the matrix's entries with their amounts, a line under each control an entry moves, and one for each of the patch's own effects; the Drum Rack, a sampler flagged `drum_rack` or of several pads, as Ableton's: an overview of the 128 keys whose frame a click or a drag moves, a grid of 4 × 4 pads from the frame's first key at the bottom left, each with its pad's name or its key's, M, ▶ and S, a sample dropped on it played by its key and Remove in its menu, a list of the pads with each one's key, name, ▶, level, pan, M and S, and the selected pad's sample as the Sampler shows it, with its choke group, mono, source tempo and stretch beside; or No instrument |
| Audio Clip | The audio clip last selected: its gain, fades, fade curve, the file's tempo and how it is stretched; a line saying the part of the file it plays, the file's beat map and its warp markers, with Warp to Beats and Unwarp; and the warp editor, the file's waveform along the song's bars, the clip's part lit, the beat map's beats at its foot and the warp markers as flags over it ([warp markers in the app](../../docs/features/warp-in-app.md)) |
| Notes | The piano roll of the note clip last selected: a row for every MIDI note, 127 at the top, with each C named and a drum pad's note by its pad, or on a Drum Rack only the keys of its pads and of notes no pad plays, a row each by its pad's name, until Fold beside it is turned off, darker where the instrument plays nothing; the notes as bars by velocity, gray outside the clip, before its start or past its end, where they are kept and do not play, and past the end of a looped clip's loop, which is shaded with a mark at the wrap, and a mark where a looped clip that starts into its loop starts. Under the notes, a lane of each note's velocity as a stalk at its start. Beside it the clip's ID, its length, its loop in beats or off, the grid, Preview, and the selected note's pitch, place, length and velocity, or the velocity of several. While the clip plays, a line shows where |
| Settings window | AAW › Settings… (⌘,), its panes chosen in the toolbar and the last one shown opened again: Audio, with the output and input device, the song's sample rate, the bit depth of exported files and the output buffer as menus of what the Mac offers, kept across launches and given to every open song's host at once, and a line saying what plays through what and at which rate ([audio settings](../../docs/features/audio-settings.md)); Agent, with the size of the agent panel's text; ElevenLabs, with the key, pasted and saved through the bundle's `daw keys set`, which keeps it in the Keychain and checks it with the service, Remove…, the plan, its credits and when they renew, and the agent's daily budget as a menu, with what the agent and the person made today ([generated audio](../../docs/features/generated-audio.md)) |
| Analyzer window | A window of its own for each analyzer opened from its strip or with View › Analyzer Window (⌥⌘L), titled for the row and the song: the levels, the loudness with its history, the spectrum with its peaks held, the stereo field, and the last twenty seconds scrolling as a waveform of each channel and as a spectrogram, as panes in three columns, drawn at the display's rate while the window can be seen, resizing freely, going full screen with the green button and staying open whatever the song's window selects; closed when the effect goes or the project closes ([the analyzer](../../docs/features/analyzer.md)) |
| Samples | Left of the arrangement, when shown: the library's samples by search, category and kind, each with its length and what is known of its tempo, key and pitch |
| Agent | Right of the arrangement, when shown: the conversation's title at the top with `+` for a new one and a clock that lists the project's conversations, the one shown as it streams, the person's words in a bubble and the agent's in blocks with headings, lists and code, one live line at the foot while the agent works saying what it is doing, "Listening to the drop", with a small moving picture and light crossing the words, gone when its words come ([the agent at work](../../docs/features/agent-activity.md)), each request waiting for Allow or Refuse, the agent's questions with their options and a plan it proposes, and a field at the foot that grows as you type, with `+` at its left for a file or the selected clips, what you dropped, pasted, attached or recorded as chips above it, and a microphone that puts what you say into it. The agent is the person's own Claude Code, started in the project's folder with the checkout attached, so it has `SONG.md`, the project's skills and the person's instructions, taste and skills; its `daw` commands on the project run without asking and land in the window ([the agent panel](../../docs/features/agent-panel.md), [its look](../../docs/features/agent-panel-look.md)) |
| Activity | Each change with who made it (agent, you, or an edit of the file), newest first. A drag is one entry. Shown with Window › Activity (⌥⌘A) alone, hidden when a project opens; under the agent panel when both show |

| Input | Does |
|---|---|
| Click in the ruler or an empty lane | Sets the start position, on the grid; with ⌘, off it; past the song's end too. In the bar strip, on the labels and ticks shown when the grid is coarser than they are. While playing, playback jumps there |
| Click the metronome icon | Turns the beat click on or off. Yellow means on. It sounds during playback, including an empty project, follows BPM and loops, clicks on the note the time signature counts and accents the first beat of each bar. It starts off when a project opens and is excluded from renders and stems |
| Type in BPM | Sets the session tempo (20–400, decimals accepted). Return or leaving the field applies; Escape cancels. The edit saves and can be undone. In a song with a tempo lane the field shows the tempo at the playhead and sets the step the playhead is in ([tempo in the app](../../docs/features/tempo-in-app.md)) |
| Type a time signature | Sets the song's time signature, `3/4` or `6/8`: 1 to 32 beats over 1, 2, 4, 8 or 16. Return or leaving the field applies; Escape cancels. The bars, grid, rulers, position and metronome follow it; the edit saves and can be undone ([time signature](../../docs/features/time-signature.md)) |
| Space | Plays from the start position, or stops. Play rolls on past the song's end through empty bars, the metronome with it, and the view follows, until stopped |
| Return | Jumps back to the start position while playing |
| Home, the square left of play, or Transport › Go to Beginning | Stops, ending a take as Space does, and puts the start position at the song's very beginning, bar 1 and 0:00; the timeline scrolls there once play has stopped. Stopped, it only goes to the beginning |
| Drag in the ruler's top strip | Sets the loop |
| ⌘L or L, or Transport › Loop | Loops the selected beats or clips, as Ableton's Loop Selection; with none selected, turns the loop off, or on again: over its last region, else the section at the start position, else that bar, or the song's last bar when the start position is past the end |
| M, or Transport › Add Marker | Leaves a marker where the song is heard, to a thousandth of a beat, or at the start position while it is stopped, for the agent to read with `daw marker list`. The song plays on and the selection stays. In the arrangement and the piano roll alike ([listening markers](../../docs/features/listening-markers.md)) |
| ⇧M, or Transport › Add Marker and Name It | The same, and opens a field at the marker's flag to type what it says, "too busy": Return or a click elsewhere keeps it, Escape leaves the marker without text. The marker is where the song was when the key went down |
| Double-click in the clear of the marker strip | Leaves a marker there, on the grid or with ⌘ off it, and asks what it says |
| Click a marker; drag it | Selects it, in place of the clips, rows and points, and sets the start position to it; moves it to the grid line under the pointer, or with ⌘ anywhere, one undo step. Delete removes the selected marker |
| Double-click a marker, or ⌘R with one selected | Types what it says, where it is shown |
| Right-click or Control-click in the marker strip | On a marker, which it selects: Rename and Delete. In the clear: Add Marker Here. Delete All Markers either way, as Transport › Delete All Markers |
| Scroll, pinch, Command-scroll, ⌘=, ⌘-, ⌘0 | Scroll and zoom; ⌘0 fits the song. While the agent panel has the keys, ⌘=, ⌘- and ⌘0 size its text instead |
| The Grid menu in the transport bar, or View › Grid | Chooses the grid of the editor that has the keys, the timeline's from the transport bar: Follow Zoom, a size from 1 Bar to 1/64, ⌘1 finer, ⌘2 coarser, ⌘3 triplets, ⌘4 Snap to Grid. A chosen grid holds whatever the zoom; the transport bar names it, gray while it follows the zoom, `no snap` while snapping is off, when every click and drag lands where the pointer is and ⌘ snaps instead |
| Drag a volume, pan or send sideways | Changes it, heard as it moves; with Shift, ten times finer. Double-click sets volume to 0 dB and pan to center, and removes a send |
| Click M or S | Mutes or solos |
| Click the dot before a track's M | Arms the track to record, or disarms it: an audio track from its input, a MIDI track with an instrument the notes played through it from the typing keyboard, which comes on with the arm; on an audio track with no input, opens the Input menu to choose one, and on a MIDI track with no instrument says so. Red while armed |
| The piano icon in the transport bar, or Transport › Typing Keyboard (⇧⌘K) | Turns the typing keyboard on or off: the Mac's keys as a piano in Ableton's layout, A S D F G H J K L ; ' the white keys from C4 and W E T Y U O P the black keys, held and let go through the armed MIDI tracks, or the selected MIDI track when none is armed; Z and X move the octave, C and V the velocity by twenty, shown beside the icon as `C4 · 100`. Yellow while on, and on by itself when a MIDI track is armed, off again when the last one is disarmed unless it was turned on by hand. While it is on the note keys are the piano's, L, M and A among them; Space, Return, Home, R, Escape, Delete, the arrows and every key with ⌘ are as they were, and a text being typed has the keys |
| Input in a track's menu | Where the track records from: No Input, each input device the Mac has, mono or as its first two channels, the one chosen in Settings › Audio first as Input Device, the song's other tracks, its groups and the master, the choice in force checked. An edit of the song's `tracks[].input`; a MIDI track has none |
| R, Record in the transport bar, or Transport › Record | Records every armed track from the start position after the count-in, the metronome counting the bars in with the song standing still, then the song plays, an audio track taking its input and a MIDI track the notes played from the typing keyboard, which become one note clip from the start position, whole bars long; pressed again, ends the takes with the song playing on, and Space ends them with the song. Each take lands on its track as an audio clip of a new sample under `samples/`, one undo step. Transport › Count-In chooses None, 1 Bar, 2 Bars or 4 Bars, kept across launches ([recording](../../docs/features/recording.md)) |
| Click a clip; Shift-click | Selects it and shows its notes, or an audio clip's settings; adds it to the selection or takes it out. ⌘A selects every clip, Escape none |
| Double-click a clip | Opens its editor in the detail panel, shown if it was hidden: an audio clip's settings or a note clip's piano roll |
| Right-click or Control-click a clip | Selects it, or keeps a selection it is part of, and offers its editor, Cut, Copy, Duplicate, Split at Start Position, Join, Deactivate Clip, Loop Selection (⌘L), Color ▸ and Delete, each as the menus do them |
| Drag in the clear of the timeline; drag along the ruler; Shift-click in the clear | Selects the beats crossed, on the grid or with ⌘ off it, on the tracks and groups crossed, a group with every track under it, lit with the bar and time strips over them; along the ruler, on every track. The clips wholly inside are selected too, so a drag of one moves them. Shift-click reaches the selected beats to the pointer. The press sets the start position, and at the end it is the selection's start. A clip pressed, Escape, or a click in the clear selects something else ([time selection](../../docs/features/time-selection.md)) |
| Double-click an empty part of a MIDI track | Adds an empty note clip a bar long there, in the grid step under the pointer. An audio track takes its clips from files, so a double-click there adds nothing |
| Drag a clip | Moves the selected clips by grid steps, and to other tracks; with ⌘, off the grid; with Option, copies them there, outlined on the way, and leaves them, whichever part of the clip was pressed. An audio clip can pass the song's end, which grows with it |
| Point at a clip's edge | The pointer becomes the resize cursor where a drag trims instead of moving: a note clip's either edge, and an audio clip's edges and the handles at its top corners |
| Drag a note clip's start or end | Moves that edge, on the grid or with ⌘ off it. The notes stay where they are in the song: those an edge passes are kept outside the clip and do not play, and come back when it moves back. A looped clip's end sets how many times its loop plays |
| Drag an audio clip's edge | Trims it: the audio stays where it is and the clip shows more or less of it, as far as the file goes; with ⌘, off the grid. The start is where the sound starts, and a clip's lead comes with it |
| Drag the handle at an audio clip's top corner | Sets its fade in or its fade out. The clip still ends where it did: a longer fade out starts earlier |
| ⌘E | Splits the selected clips at the start position, note clips and audio clips alike, or with a track selected and no clip, that track's, and selects the later halves |
| ⌘J | Joins the selected clips, two or more on one track, into one that plays what they played, and selects it: note clips into one note clip from the first's start to the last's end, with every note that played where it played and a looped clip laid out as notes; audio clips only where they meet and are one music, the same file played on as a split left it, else refused with the reason. The first clip is the one kept |
| 0, or Edit › Deactivate Clip | Deactivates the selected clips, gray and silent where they are, or activates them when all are deactivated: one undo step. Ableton's key. The title says which; not in the piano roll |
| Color ▸ in a header's or a clip's menu | A grid of the song's 24 colors, white among them, the one in force ringed and named as the pointer passes: a click colors the row, or every selected row or clip, as one undo step, saved in the song. Automatic, Track Color or No Color takes the own color away: a clip then takes its track's, a track or a group one by its place in the song, and a return has none |
| Arrow keys | Move the selected clips a grid step, or to the next track |
| ⌘D, Delete | Copies the selected beats to right after them over what is there, on their rows, and selects the copy; empties them, moving nothing. Or copies the selected clips to right after them; deletes them, or else the selected track, group or return; a deleted group leaves its tracks. In the piano roll, the selected notes |
| ⌘C, ⌘X, ⌘V | Copies or cuts the selected beats, their clips cut at the edges, their empty beats and their lanes, and pastes them at the start position over their whole length, on the tracks they came from or from the track or group whose lane was clicked last down, selecting what was pasted. Copies or cuts the selected clips, and pastes them at the start position, on the track whose lane was clicked last or else the tracks they came from; the start position moves to their end. In the piano roll, notes, pasted where the clip was last clicked in the clear, or else right after themselves. A copy is its own: changing it changes nothing else |
| Click a header; drag it up or down | Selects the track, group or return; moves it among the others. A track or a group dropped among a group's rows, or right under its header, goes into that group; dropped above or below them, it leaves it, a group with everything under it. After a group's last row the pointer's distance from the left edge chooses: set in, that group; at the edge, the group over it or the master. The line says where it lands, set in as its row will be. A group is not dropped among its own rows. Shift-click on a track's or a group's header adds it to the selected rows, for ⌘G, a header's menu and a drag of their height |
| Click the mark before a group's name | Folds everything under the group away under its row, tracks and groups, or shows them again; with Option, every group. The fold is the window's, not the song's |
| ⌘G, ⇧⌘G | Groups the selected rows, tracks and groups, or the tracks of the selected clips, into a new group above them and asks for its name, when they are all in the same group or all in none, where the new group goes; takes the selected group, or the selected track's, away, leaving what was in it on the group's own group or the master |
| ⇧⌘F, or Freeze Track in a header's menu | Freezes the selected track: what its instrument, effects and their lanes make is rendered to a file that plays in their place, the header reads "frozen" before its devices, its clips are drawn iced and the device panel says so; its fader, pan, mute, solo and sends still work, and the host refuses a change to its clips or devices with a banner until Unfreeze Track, the same item on a frozen track |
| Double-click a header | Selects the row and shows its devices in the detail panel, shown if it was hidden |
| Right-click or Control-click a header | Selects the row and offers Rename, Mute, Solo, Input on an audio track, Freeze Track or Unfreeze Track on a track, Show Automation, Add Track, Add MIDI Track, Add Return, Move to Group ▸ on a track or a group (the song's groups set in as drawn, the one it is in checked, and New Group), Group Tracks or Remove from Group on a track, Ungroup on a group and Remove from Group on a group in a group, which takes it one group out, after the group it leaves, Color ▸, Apply Group Color to Tracks on a group, which gives every track under it, in the groups within it too, the color the group is drawn in as one undo step and is dimmed on a group with no tracks, and Delete, as the row allows: the master is not renamed, muted, colored or deleted, and a return has no solo. A right click on one of several selected rows keeps them, and Color ▸ colors them all |
| Rename in that menu, or ⌘R | Names the track, group or return where its name is, with any text up to 64 characters, spaces and punctuation among them: Return keeps the name, Escape drops it. The name is the row's `name` and its ID stays, so its sends, groups and lanes do not move; a name cleared shows the ID again. With a marker selected, ⌘R types what the marker says |
| ⌘T, ⇧⌘T, ⌥⌘T | Adds a track under the selected one, in its group, or after the tracks of the selected group, in it; a MIDI track with no instrument; or a return; and asks for its name |
| ⌘Z, ⇧⌘Z | Undo and redo, whoever made the change. The Edit menu names the step and whose it is |
| A, or View › Automation | Shows the automation lanes of every track, group, return and the master, with the strip that adds one, and hides them again, as Ableton's A; Show Automation in a header's menu does the same, and a lane added from a device's lane mark shows them. The lanes are the window's: a project opens with them hidden |
| Double-click in a lane | Adds a point there, on the grid; with ⌘, off it |
| Click a point; Shift-click; drag in the clear of a lane | Selects it; adds it to the selection or takes it out; selects the points a rectangle holds, in every lane it crosses |
| Drag a point | Moves the selected points in time, no further than the points of their lanes that stay, and up or down by as much of each lane, heard as they move, one undo step. They stop together at a lane's edge. The value shows beside the one point selected |
| Double-click a point, or Delete | Removes it, or Delete the selected points; a lane's last point takes the lane with it. Option-click changes whether it holds its value until the next |
| The master's Tempo lane | + Lane › Tempo shows it, one step at the song's tempo. A step is dragged up and down for its tempo, its BPM beside it, and along from bar line to bar line, ⌘ off them; a double-click adds one on the bar line nearest, as `daw tempo set` does. The opening step at beat 0 stays there and goes only with every other step, taking the lane and leaving the song its one tempo; a step always holds, so Option-click does not ramp it ([tempo in the app](../../docs/features/tempo-in-app.md)) |
| Drag a warp marker in the Audio Clip panel | Moves it along the editor's grid, or with ⌘ off it, with its second of the file: the audio stretches either side, as Ableton's warp marker moves; with Shift, slides the audio under it instead, pinning another second to its beat. Kept a sixty-fourth of a beat from its neighbors; one undo step |
| Double-click in the warp editor | On a marker, removes it, two staying; near a beat of the file's beat map, adds a marker pinning that beat where it plays now; elsewhere, one on the grid pinning what plays there. An unwarped clip is first given markers at its start and end, so nothing it plays changes. Click a marker and Delete removes it; a right click offers Delete Warp Marker or Add Warp Marker Here, Warp to Beats and Unwarp. Scroll moves along the file, ⌘-scroll or a pinch zooms |
| Warp ▸ Warp to Beats, Unwarp, in one audio clip's menu | Runs the bundle's `daw audio warp --to-beats` on the clip off the main thread, a marker on each of its file's downbeats pinned to a bar, in one undo step, and shows the clip; or takes its markers away. The same buttons are over the warp editor. Follow This Clip is dimmed on a warped clip |
| Tempo ▸ Follow This Clip, in one audio clip's menu | Runs the bundle's `daw tempo follow` on the clip off the main thread: its file's beats measured and the tempo lane written from them a step a bar, so a song played live plays on the click, in one undo step; the lanes are shown when it is done, and the command's reason is said when it writes nothing ([tempo follow](../../docs/features/tempo-follow.md)) |
| Point at the line between two points; drag it | The segment is lit in blue; a drag up or down bends it into the curve that passes under the pointer, writing the first point's `shape` from -1 to 1, heard as it bends, one undo step. A held or level segment, or one too short to take hold of, is not lit |
| Click × by a lane; + Lane | Removes the lane; offers the row's parameters that have none |
| Add Effect, in the device panel | Adds an effect to the end of the chain, with a place to start; on a MIDI track the MIDI effects follow the audio effects in the menu and go before the instrument |
| A MIDI effect's panel, before a MIDI track's instrument | An arpeggiator, a chord, a scale or a velocity that changes the notes as they play, the clips keeping them as written: its bypass, ◀ ▶ among the MIDI effects, × and a control for each field; no field takes a lane |
| Drag a bar in a device | Changes the field; with Shift, ten times finer. Double-click puts back the default. Levels and knobs are heard as they move; a field that reshapes the device, such as a delay's time or a reverb's decay, is sent when the drag ends |
| Click a bar's number | Opens a field over it with the number selected, as the tempo's: type a value, in the bar's unit or without it (`880`, `2.5k`, `-6 dB`), and Return or a click elsewhere applies it, held to the bar's range; Escape cancels. Every bar has it: an effect's fields, the Synth's knobs, a Sampler's pad, an audio clip's gain and a note's velocity |
| The marks in a device's title | Bypass, move earlier or later in the chain, remove; an equalizer also adds a band |
| Drag a point on an equalizer's curve | Moves the band's frequency across and its gain up and down, or for a highpass or lowpass band, whose point sits at its corner, its resonance; heard as it moves, one undo step. With Option, up narrows the band and down widens it, q doubling each 40 points. A click on a point or on a number under the curve selects the band, whose shape, frequency, q and gain or slope show there ([parametric EQ](../../docs/features/parametric-eq.md)) |
| Double-click an equalizer's curve | In the clear, adds a bell band at that frequency and gain, up to 16; on a point, removes its band, unless it is the last. The spectrum under the curve is the equalizer's output, read from the audio thread while the song plays and falling away once it stops |
| Drag a compressor's threshold line | Up and down its display sets `threshold_db`, to a tenth of a dB, heard as it moves and one undo step; not while a lane moves the threshold. A click elsewhere on the display, or on a limiter's or a clipper's meter, starts the most taken off again, as playing from a stop does |
| Click an effect's title | Selects the effect, outlined in the accent color, in place of the clips; the row stays selected. ⌘C, ⌘X, ⌘D and Delete then act on it while the devices show: a copy, a copy right after it with no id, or its removal. ⌘V pastes the copied effect on the selected row, or else the one whose devices show, after the selected effect of that row or last in its chain, and shows it. A copy has every field of the original, and its id where the chain has no effect of that name; a copy the host refuses, such as a compressor keyed from the track it lands on, is refused with the reason |
| Drag an effect's title | Along its chain in the device panel: moves the effect to the gap nearest the pointer, a line down that gap on the way, as the ◂ ▸ marks and `daw effect move` move it; over a rack's effects into the rack, over the chain out of it; the two gaps beside the effect light nothing. Onto another row of the timeline, a track's, a group's, a return's or the master's, its header or its lane: moves the effect to the end of that row's chain with the lanes on it, the row lit on the way, as `daw effect move --to` does, and shows that row's devices with it selected; a compressor is refused onto the track that keys it. With Option, copies it there instead, onto any row, its own too, or into a gap of the chain |
| Right-click or Control-click an effect's title | Selects it and offers Cut, Copy, Paste After, Duplicate, Bypass and Delete, each as the menus do them |
| The diamond by a field | Adds a lane for the field, or removes it; filled while a lane moves the field |
| ⌥⌘D, ⌥⌘P | Show the devices or the clip in the detail panel, or hide the panel when it shows them already. View › Devices and the item after it, named after the clip last selected, as its tab is |
| Double-click in the piano roll | Adds a note at the note under the pointer, on the step of the grid under it or with ⌘ where it is, a step long, and plays it. Double-click a note to remove it |
| Click a key, or drag along the keys | Plays the note through the track's instrument |
| Click a note; Shift-click; drag around notes | Selects it and plays it; adds it to the selection or takes it out; selects the notes the rectangle touches. ⌘A selects every note, Escape none. A click in the clear sets where notes are pasted |
| Drag a note; drag its end or its start | Moves the selected notes by whole steps of the grid and by notes, or with ⌘ by thousandths of a beat, playing the grabbed one at each pitch it reaches; with Option, copies them there and leaves them, as in Ableton. Its end makes them longer or shorter, ending the grabbed one on a line of the grid or with ⌘ anywhere; its start moves their starts the same way and leaves their ends. A note too short for both grips has its end only |
| Drag a stalk in the velocity lane | Selects its note, as a click on the note does, and changes the selected notes' velocities by as much, each within 1 to 127; the values show while it is dragged. The lane is under the notes when the panel is at least 150 points tall |
| Option-scroll, in the piano roll | Zooms up and down: the rows from 5 to 28 points, or as short as all 128 notes in view. Scroll, pinch and Command-scroll scroll and zoom across |
| The headphones beside the grid | Preview: whether a note is heard as it is drawn, clicked or moved, and as its key is pressed. On a Synth or a Sampler; a track with no instrument plays nothing |
| Arrow keys, in the piano roll | Move the selected notes a step earlier or later, or a note up or down, playing the first; with Shift, an octave |
| ⌘U, or Edit › Quantize | Moves the selected notes' starts onto the piano roll's grid, or every note of the clip when none is selected, leaving their lengths: one undo step. Ableton's key. Part of the way is the terminal's, `daw note quantize --strength` |
| Type a note, a place or a length; drag Velocity | Sets the selected note's pitch (C4 or 60, kept as 60), place and length (1.975, 1/3), and how hard it plays; Velocity sets several at once |
| Choose a grid | The steps the piano roll adds and moves notes on, named as note values: 1 Bar, 1/2 and 1/4 to 1/64, with triplets such as 1/8T; ⌘1, ⌘2 and ⌘3 step through them while the piano roll has the keys |
| ⌥⌘B, or the mark at the left of the transport bar | Shows or hides the browser |
| ⌥⌘C, View › Agent, or the sidebar mark at the right of the transport bar | Shows or hides the agent panel, at the right; kept between projects. The column's one mark: the mark is in the agent's color while it works, and the activity panel has none |
| ⌥⌘A, Window › Activity | Shows or hides the activity panel, under the agent panel or in its place; hidden when a project opens |
| Drag the line at the left edge of the agent and activity panels | Makes the column wider or narrower, 280 to 640 points, 320 to start; kept between projects |
| ⌘=, ⌘- and ⌘0 with the agent panel clicked or its field being typed in, View › Bigger Text and Smaller Text, or Settings › Agent | Makes the panel's text, the conversation, its cards and lists and the field, bigger or smaller, from 10 to 24 points, or puts it back to 13; kept across launches for every song. View › Zoom In and Zoom Out are named so while the panel has the keys; a click elsewhere in the window or Escape in the field gives them back to the timeline ([the text size](../../docs/features/agent-panel-look.md#the-text-size--added-december-10-2026)) |
| Type in the agent panel's field; Return | Sends the message to the conversation shown, with the start position, the loop, the selection and what you changed since the agent's last turn ahead of it, which the agent reads and the panel does not show; a new conversation starts with its first message, titled by its first line. The field grows to eight lines; Shift-Return starts a new line; Escape gives the keys back. While the agent works, or there is nothing to send, Send is gray and another message is refused |
| `/` in the field, first or after a space | Lists the skills the agent runs by name; the one chosen is a chip where it was typed, and the message runs it, sent with `/name` first; a skill typed out whole is a chip too, one a message, and a `/` after a letter or a digit is text ([skills as slash commands](../../docs/features/skill-commands.md), [anywhere in a message](../../docs/features/skill-commands-anywhere.md)) |
| `@` in the field | Lists the song's tracks, groups and returns, its clips by name, its samples, sections and markers, the references in the library and the project's files, filtered as you type; ↑ ↓ move, Return or Tab chooses, Escape closes. The one chosen is `@name` in the field, a chip in your color wherever it stands, taken whole by Backspace; a name typed in full is one too. Each thing the words name goes with the message as a line of the attachments list with the reference `daw` takes, `tracks.drums`, `@12`, `samples.kick`, `sections.verse`, `markers.m1`, a reference's name, a file by its path, and is a chip on the sent row ([`@` mentions](../../docs/features/agent-mentions.md)) |
| The microphone in the agent panel's field | Listens, after the microphone and speech-recognition questions the first time, and puts what you say into the field after what is typed, recognized on this Mac and never sent off it, the words still uncertain in the faint color; the symbol fills in your color with a ring at the microphone's level. A click, Return, typing or a pause of three seconds stops and keeps the words; Return then sends; Escape takes the spoken words out. Where this Mac has no language for on-device recognition, the transport bar says to turn on Dictation in System Settings › Keyboard, which downloads it ([speaking to the agent](../../docs/features/voice-input.md)) |
| Drop a file on the agent panel, paste one or an image with ⌘V in its field, or `+` at the field's left › Attach File… | Attaches it to the next message as a chip above the field: an image goes to the agent as a picture it sees, scaled to the API's limits, and a sound, a MIDI file, a document, a folder or a video by its path with what the app knows of it; a sample from the browser with its library ID; a patch or a rack by name. `+` › Attach Selected Clips attaches the selected clips by reference. `×` takes a chip off; a click shows its path and whether the file is still there; the chips stay on the sent message. The agent may read an attached file without a card ([files and clips in the conversation](../../docs/features/agent-attachments.md)) |
| `+` › Record Audio | Records from the input chosen in Settings › Audio, a strip above the field showing a red dot on the level and the seconds; Stop, Return or `+` › Stop Recording ends it and the sound, a WAV under the project's `.daw/attachments/`, is a chip for the next message, its line telling the agent the song's tempo and, when the song was playing, the bar and the beat it began at, so that a melody hummed or a rhythm beatboxed along is placed where you heard the song. Escape or the strip's × drops it ([a sound recorded into the conversation](../../docs/features/agent-record-audio.md)) |
| `+` at the panel's top; the clock | A new conversation; a popover of the project's conversations, most recent first, each with when it was last used: a click shows one where it stopped, resumed by the next message, and its `…` menu has Rename, in the row, and Delete, which takes it out of the project's list and leaves Claude Code's record alone. Refused while the agent works. A session started in a terminal in the project's folder is listed too |
| Stop | Interrupts the agent's turn; a request still waiting is refused |
| Allow or Refuse on a card | Answers a request the agent made for anything that is not `daw` on this project: another program, a path outside the project's folder, an edit of a file, `SONG.md` included. The card then says which, and the agent goes on |
| Copy at a code block's corner | Copies the block's text |
| An option of the agent's question; Other; Submit; Skip | Chooses it, one replacing the last, or several where the question allows, marked by a circle or a box; Other takes your own words, chosen by typing; Submit sends the answers once each question has one and the agent goes on from them; Skip, or Stop, tells the agent the question was not answered. Answered, the card keeps the choice marked, and a resumed conversation draws it so. Approve or Keep Planning answer a plan the same way ([the agent's questions](../../docs/features/agent-questions.md)) |
| Scroll up in the conversation; the ↓ pill | The panel stops following the stream until you are back at the bottom; the pill takes you there |
| Type in Search; choose a category or a kind | Finds samples: every word must be in the sample's path. A category lists the samples named for it and, once `daw samples analyze --all` has measured the library, those named for nothing that measure as it |
| Click a sample | Plays it, as its file is, and gives the samples the keys; the speaker mark turns the playing off |
| Add to Favorites, in the menu of a sample, a device kind, a patch, a rack or an instrument rack; Remove from Favorites when it is one | Puts it in the browser's Favorites, the first section, or takes it out, as `daw favorite add` and `remove` do; the row is listed there under its section's heading and does what it does here |
| Up and Down, in the samples | Move to the sample before or after and play it, as in the Finder, until a click elsewhere takes the keys back. The selected sample is drawn in the accent color while the samples have the keys, gray when they do not |
| Click + by a sample, or double-click it | Puts it where a drop on the selected row would: into a Sampler on the selected MIDI track, onto any other selected track as an audio clip at the start position, or with no track selected on a new MIDI track with a Sampler of it. The hint under the samples says which |
| The browser's Generate | A sound, a loop of a number of bars at the song's tempo, or a song, made by ElevenLabs from what is typed, at the person's key and not against the agent's budget: Generate (⌘↩) runs the bundle's `daw generate` off the main thread, the time so far shown, while the song keeps playing; Cancel stops it and nothing is added; the sample it adds to the song, the command's refusal or its notes are said under the form. Below, what this song has generated, then the rest of the generated folder, newest first, each played on a click, added by + or a double-click and dragged as a sample is, with Generate Again and Show Recipe in Finder in its menu; the search field narrows them. With no key, a line and Open Settings…, which opens Settings at ElevenLabs ([generated audio](../../docs/features/generated-audio.md)) |
| Drag a sample, or an audio file from the Finder, onto the timeline | An audio clip at the grid line nearest the pointer (with ⌘, off the grid): on the track under it, or under the tracks on a new track. The clip it would make is outlined while the file is dragged |
| Drag a MIDI file from the Finder onto the timeline | A note clip of its notes at the grid line nearest the pointer (with ⌘, off the grid): on a MIDI track's lane, on that track, and anywhere else on a new MIDI track with no instrument, named after the file. The clip is outlined at its length while the file is dragged, and the song grows to hold it. The file is read where it is, and must be of one part, as `daw midi import` reads; one that is not is refused with the reason. Not in the headers |
| Drag one onto the headers | On a MIDI track's header: its instrument, a Sampler that plays the sample at every note's pitch, as it is at middle C (C4), in place of the instrument it had; × in its device panel takes it off, and the notes stay as they are. On another track's header: an audio clip on it at the start position. Under the tracks: a new MIDI track named after the sample, with a Sampler of it, drawn as its header with the name and Sampler while the file is dragged. A sample dropped on a MIDI track's lane goes to a new track as an audio clip. Never a pad. A sample the browser measured a pitch of, shown as a note by it, starts Held; any other plays to its end |
| Drag one onto the Sampler in the device panel | Loads it: the keys play it at every note's pitch, as it is at middle C. Over a sample the Sampler has, it takes its place and keeps the pad's mode, level, pan, transpose, attack, release and reverse; the start and the end go back to the whole file. A MIDI track with no instrument gets a Sampler of it. One undo step |
| Drag a marker on the Sampler's waveform; type Start or End | Moves where in the file the keys play from or to, no further than the file or the other marker, heard when the drag ends. An empty End plays to the file's end |
| Type in Root; click Measure | Sets the note the sample is at, as C4 or 60, so the keys play it from there; empty plays it as it is at middle C. Measure sets it to the pitch `daw samples analyze` finds, and says so when the file has no one pitch |
| Choose a mode; drag Transpose, Attack, Release, Level or Pan; tick Reverse | Sets the Sampler's pad, as `daw pad set` does; each is heard when the drag ends, after a 10 ms dip |
| Drag Synth, or one of its patches, from the browser onto a MIDI track's row, its header or its lane, or its device panel, or under the tracks; + or a double-click on it | Attaches the plain saw in place of the track's instrument, or loads the patch into the track's Synth, or attaches a Synth with it; under the tracks, a new MIDI track, `synth-1` or named after the patch. The notes are kept. One undo step, as `daw synth add --patch` and `daw patch load` make |
| Drag a knob, choose a wave, a table or a mode, type a number or tick a box in the Synth's panel; click a field's diamond; drag an entry's amount or click × on it | Sets that field of the patch, as `daw synth set` does: a knob is heard as it is dragged, and a wave, a table, a unison count, a filter mode or a routing when chosen, after a 10 ms dip; the Table menu lists the built-in tables and the project's samples; the diamond adds a lane on the field under the track, or removes it; an entry's amount is set in the target's unit, and × takes it out of the matrix |
| ◂ ▸ in the Synth's header; its menu | Loads the patch before or after the current one in the browser's list, Factory then Mine; the menu loads any of them, and Save… writes the patch over the one of Mine it came from, or asks for a name as Save As… does: a name, a description and tags, over a patch of Mine only when ticked. As `daw patch load` and `daw patch save` |
| Drag a MIDI effect from the browser's MIDI Effects onto a MIDI track's row or its device panel; + or a double-click on it with a MIDI track selected | Adds it before the track's instrument, after the MIDI effects it has, one undo step, as `daw effect add tracks.T --type arpeggiator` makes; on any other row it is refused |
| Drag a rack from the browser's Audio Effects onto a row, its header or its lane, or the device panel's chain; + or a double-click on it | Adds the rack's effects to that row's chain, at the gap nearest the pointer or the end, one undo step, as `daw rack load` makes; an effect whose id the chain has is numbered, and a compressor's sidechain is kept only where the song allows it. Racks are listed under the effect kinds and searched by name, tag and kind |
| Drag a plugin from the browser's Audio Effects, listed under Plugins, onto a row or the device panel's chain; + or a double-click on it; or its name in Add Effect | Adds a device of the person's own to that row's chain, at the gap nearest the pointer or the end, with its manifest's defaults, as `daw effect add --type SLUG` makes; its panel is drawn from the manifest, titled as it names the device, with a line under the fields while the host computes its cache, when the run failed or when the device is not installed; a plugin goes in no rack. Plugins are the folders under the project's and the workspace's `devices/`, searched by name, slug, description and field; Audio Effects and Add Effect list the effects among them |
| Drag a MIDI effect plugin from the browser's MIDI Effects, listed under Plugins, onto a MIDI track's row or its device panel; + or a double-click on it; or its name in Add Effect on a MIDI track | Adds a MIDI effect of the person's own after the track's MIDI effects, before its instrument, with its manifest's defaults, as `daw effect add PROJECT tracks.T --type SLUG` makes. Its panel stands among the MIDI effects, titled as the manifest names it, its fields with no diamond, and a line while the host runs its code on the notes, when the run failed or when it is not installed; the notes pass through as written meanwhile |
| Drag an instrument plugin from the browser's Instruments, listed under Plugins, onto a MIDI track's row or its device panel, or under the tracks; + or a double-click on it | Plays the track's notes through an instrument of the person's own in place of the instrument it had, with its manifest's defaults, as `daw instrument set PROJECT TRACK SLUG` makes; under the tracks, or with no MIDI track selected, a new MIDI track named after it. One undo step. Its panel, first in the device panel, is its manifest's fields with a diamond for a lane on `instrument.fields.F`, and a line while the host computes an offline one's sound, when its code failed or when it is not installed. The piano roll's notes preview through a real-time one; an offline one plays only from the timeline |
| Save Rack… in the device panel's header | Asks for a name, a description and tags and writes the row's chain to the library, ~/Music/AAW/library/racks, over a rack of the name only when ticked, as `daw rack save` does; gray while the chain is empty. The browser lists it at once |
| Drag the filter's corner; drag an envelope's handle | Moves the cutoff across and the resonance up and down, heard as it moves, one undo step; a press elsewhere on the curve takes the cutoff alone. An envelope's handles set the attack, the decay with the sustain, and the release |
| Drag an envelope's, an LFO's or a macro's tab, or velocity, note or random in the Matrix column, onto a control | Adds a matrix entry from that source to the control's target, an oscillator's Semitones standing for its pitch, with an amount enough to hear. A control an entry moves shows its reach as a line under the bar |
| + in the Synth column; × on a column or a macro | Adds an oscillator, an envelope, an LFO or a macro under the next free name, or from its Add Effect submenu an effect at the end of the patch's own chain; takes one off. The last oscillator, amp and a part the matrix names are refused with the reason |
| The marks in an effect column of the Synth; its rows | Bypass, move the effect in the patch's chain or remove it with its lanes, as `daw effect bypass\|move\|remove` on the synth's path; each row sets a field of the effect and its diamond adds a lane on `instrument.effects.REF.FIELD` under the track |
| Drag an effect column's title in the Synth | Onto a strip before, between or after the patch's effect columns: moves the effect there in the patch's chain, the strip lit on the way, as the column's ◂ ▸ marks move it; the two strips beside it light nothing, and the chain's strips and the headers take nothing from it |
| Press a key under the Synth's fields; drag across the keys; ◂ ▸ by Keys | Plays the note now through the track, a beat long, softly at the top of the key and hard at the bottom, as `daw synth audition --play` does from a terminal; moves the octave |
| Drag the line above the detail panel | Makes the panel taller or shorter, 214 points the least, and it stays so between projects |
| Drag a bar or type a value in the Audio Clip panel | Sets the clip's gain, fades, fade curve, tempo or stretch |
| Open Window under an analyzer's strip, or ⌥⌘L | Opens the analyzer's window, or brings it to the front: the selected analyzer's, or else the first on the row whose devices show. A click on the strip starts its held peaks again |
| In an analyzer's window: drag the line between two panes; click the mark at a pane's top right; right-click; click the levels or the loudness | Sizes the panes; fills the window with the pane, or gives it its place back; shows or hides each pane, the last one staying, and offers a reset; starts the held peaks, the integrated loudness, the range and the history again, as playing from a stop does. The arrangement of panes is the app's, kept between projects, not the song's |

The grid is the finest of bars, beats, eighths and sixteenths that the zoom has
room to draw, until one is chosen in the Grid menu, which then holds whatever
the zoom: its lines are drawn once they have room, every second or fourth
where they do not. Clicks and drags snap to the grid, drawn or not. A dragged
clip moves by whole grid steps, so one that starts off the grid stays as far
off it. [docs/features/grid.md](../../docs/features/grid.md) has the menu.

A device panel is drawn from what the host says of the effect: each field's
label, unit, range, default and choices. No panel is made by hand for an
effect type, so a new field or effect in the engine shows up here by itself;
the equalizer alone has a drawing of its own, its curve, over the same fields.
A device of the person's own is drawn the same way from its manifest
(`SongObserver.devices` tells the panel what the host is doing with it), and
so is a track's instrument of the person's own, `TrackView.plugin`, whose
fields are set through `Edit.pluginInstrumentSet` and whose state comes by
its reference, `tracks.T.instrument`.

An audio clip's waveform is its file's, from where the clip starts in the file
and at the clip's gain, so it is there while an edge is dragged outward. The
host reads a file's peaks once. Its columns are a device pixel wide on the
view's own pixels, whatever the clip's start, each of at least four buckets of
the peaks and each bucket in one column, so it reads the same at every zoom
(D198). The clip is drawn from where its sound starts,
its lead before its beat, to where its sound ends, with its fades inside it,
and the ticks at its foot are the beats `daw samples beats` measured, when its
map is beside the file.
[docs/features/audio-clips-in-app.md](../../docs/features/audio-clips-in-app.md)
has the rest: what each drag writes to the song, and when the song grows.

A sample added to the song is copied into the project's `samples` folder first,
as `daw samples import` copies it; the library is never changed. An `.m4a` or
`.mp3` file dropped from the Finder is decoded to WAV there instead. A Sampler's
pad and a new track are named after the sample's category, or its file. A
sample with a measured pitch, unless its name says it is a drum, an effect or a
loop, starts Held in a Sampler; the pitch is not written as its root note. The
sample, the Sampler or the audio clip, a new track and a longer song are one
undo step.

The browser has Favorites, Samples, Instruments (the Sampler, the Synth and
its patches, the person's own instruments under Plugins and the instrument
racks under Racks), MIDI Effects (the four kinds, then the person's own MIDI
effects under Plugins), Audio Effects
(the effect kinds, then the person's own effects under Plugins and the saved
racks under Racks) and Folders, with search at its top. Favorites is what the person keeps at
hand: Add to Favorites in the menu of any sample, device kind, patch, rack or
instrument rack puts it there, grouped as the sections are and drawn, dragged
and added as they draw it, kept in `~/Music/AAW/library/favorites.yaml` in the
order added, which `daw favorite list|add|remove` reads and changes; what the
library no longer has is gray with why, and offers Remove from Favorites
([favorites](../../docs/features/favorites.md)). Add Folder… registers one or more directories for every project and the
agent. Check folder names to search within one or several; All folders searches
all sources. Refresh scans for changes, and a folder's context menu removes its
registration without touching audio files. Offline folders remain listed.

The shared index is `library.sqlite` in the app data folder (`AAW_DATA_DIR`, or
`~/Library/Application Support/AAW`); `AAW_LIBRARY` overrides it. Existing local
indexes can still be used through that override, or their folders added again.
Search and indexing run through Python off the UI thread. WAV, AIFF, FLAC, MP3
and M4A are searchable. The agent's `daw samples folders` and repeatable
`daw samples search --folder DIRECTORY` use the same sources.

Folders lists the checked folders, or all of them, as a tree: subfolders with
an arrow and a count, then the samples directly in each, read from the index
by `daw samples tree` only for the folders open, which are kept in the
`browser.openFolders` default. Up and Down walk it, Right opens a folder or
goes in, Left closes it or goes to its parent. A search, a category or a kind
lists the matches flat with the folder each is in ([browser
folders](../../docs/features/browser-folders.md)).

Drag an effect onto a track's, group's, return's or the master's row, its
header or its lane, to append it, the row lit on the way, or over the
device panel's chain to place it in the gap nearest the pointer. Instruments lists
Sampler and Synth, and under Synth its patches, Factory and Mine, which the
search field narrows by name and tag; Mine are the files `daw patch save`
writes to `~/Music/AAW/library/patches/`, read again when the window comes to
the front. Drag Sampler or Synth onto a MIDI track's row or instrument panel to
attach an empty sampler or the plain saw, or below the rows to make a MIDI
track; drag a patch onto a MIDI track's row or panel to load it into the track's
Synth, or attach a Synth with it, or below the rows for a track named after
it. Double-click or + adds to the selected row. Invalid destinations refuse
the drop. Each device addition is one undo step. See
[browser](../../docs/features/browser.md) and [the Synth](../../docs/features/synth.md).

An edit shows at once and goes to the host, whose song the window then follows.
A drag of a level is one undo step, however long, and the song is saved when it
pauses. An edit the host refuses, such as a change to a frozen track's clips,
is put back and the reason shown for a few seconds.

When a change lands, rows and clips ease to their new places and values. What a
change by the agent or an edit of the file touched lights up in that origin's
color for a moment. A
`song.yaml` edited outside the app that does not load is reported in a banner
and the last valid song stays open. `daw close PROJECT` closes the window.

## Checking the app without the screen

The app takes scripted input on its command line, queued for the window as the
events a person's click or key press makes, and can write a picture of the
window and quit. Points are in the window's content, from its top left.

```sh
AAW_DATA_DIR=/tmp/aaw-data build/AAW.app/Contents/MacOS/AAW song.yaml --size 1280x560 \
    --click 800,250 --key space --snapshot /tmp/window.png --after 1.5
```

Set `AAW_DATA_DIR` to a scratch folder for such a run. The app keeps its index
of projects there, and with no project on the command line it makes its
Untitled project there, so neither touches the person's own. A run that takes a
picture or measures asks nothing when it quits: an Untitled project that holds
something is left in that folder. A run that plays is heard on the output
device Settings › Audio chose, or the default; `AAW_OUTPUT_DEVICE=NAME` plays
through the output device whose name contains NAME when none was chosen, such
as a virtual device nobody hears, and is refused when there is none. A device
that does not offer the song's rate is opened at its own, the song resampled.
A take recorded in such a run, `--key r` with a track armed, and a sound
recorded into the agent panel with `--record-audio`, record from the input
device chosen in Settings › Audio, or the one `AAW_INPUT_DEVICE` names when
none is, such as the same virtual device.

`--measure JSON [--frames N]` in place of the picture, or before it, scrolls and
zooms the arrangement through the song for N frames (240 unless given) and
writes how long each took to draw, the time between frames, how long the
waveforms trailed the song's opening and its last change, and under `stalls`
every time from launch the main thread was held past a tenth of a second, with
its stacks, the app's own frames named by `atos`; `AAW_STALL_MS` lowers that to
look into shorter work. The app logs each stall in any run, under
`local.aaw.mac`, category `stall`. `./measure.sh OUT.json` runs one session on a
generated song of 30 tracks, a library of 50,000 samples and a long
conversation, the same steps before and after a change
([performance](../../docs/features/performance.md)).

These run in the order given, half a second apart; `--after` is the time
between the last of them and the picture:

| Argument | Does |
|---|---|
| `--click X,Y`, `--shift-click X,Y`, `--double-click X,Y` | Clicks |
| `--drag X1,Y1,X2,Y2` | Presses, moves in two steps and lets go; `--opt-drag` and `--cmd-drag` with Option or ⌘ held |
| `--key KEY` | Presses `space`, `return`, `delete`, `escape`, `left`, `right`, `up`, `down`, a letter, a digit, `;`, `'`, `=` or `-`, after any of `cmd+`, `shift+` and `opt+`: `--key shift+cmd+z`; with `up+`, lets the key go, which a note of the typing keyboard is held until: `--key a --wait 0.5 --key up+a` |
| `--type TEXT` | Types, as into a name |
| `--drop FILE,X,Y` | Lets an audio or MIDI file go at a point, as a drag from the Finder that ends there. In the detail panel, while it shows the devices of a MIDI track with a Sampler or no instrument, the file loads the Sampler |
| `--drop-device KIND,X,Y` | Lets a device of the browser's go at a point of the timeline or the device panel's chain, by kind (`compressor`, `sampler`), as a drag out of the browser that ends there: on the row under it, its header or its lane, an instrument under the tracks on a new track, or in the chain's gap nearest the point |
| `--drop-effect EFFECT,X,Y`, `--opt-drop-effect` | Lets an effect of the device panel's chain go at a point, by its id or else its kind, as a drag of its title that ends there, with Option for the second: in the chain's gap nearest the point, or on the row under it in the timeline |
| `--analyzer-click X,Y`, `--analyzer-drag X1,Y1,X2,Y2` | A click or a drag in the first analyzer window that is open, in its content, which the song window's clicks do not reach; `--key opt+cmd+l` opens it. `--snapshot NAME.png` also writes `NAME-analyzer.png` of each open analyzer window, `-analyzer-2` for a second, and `--measure` adds `analyzer`, the first open window's draw times through the run and, as `read_ms`, what each reading of the meter from the host took |
| `--wait SECONDS` | Leaves time, such as for a `daw` command from a terminal |
| `--ask TEXT` | Shows the agent panel and sends TEXT as a message to the project's most recent conversation, or a new one, a skill when it starts with `/name`; the picture waits for the agent's turn to end, up to ten minutes, or until a request waits for a person, which the picture then shows. `AAW_AGENT=PROGRAM` runs that program in Claude Code's place, speaking its stream-json lines, as the tests do. A click in the panel's field and `--type /` lists the skills in the picture, and `--type @` the song's things, since the list is a view in the window; `--ask` with `@name` in its text sends the thing named with the message |
| `--attach FILE`, `--attach-clips` | Attaches a file, or the selected clips, to the agent panel's next message, as a drop or `+` does; `--ask` after them sends it with the message |
| `--record-audio` | `+` › Record Audio in the agent panel: a sound starts recording for the next message, or the one recording stops and attaches; `--wait` between them gives it length, and `--ask` after sends it with the message |
| `--listen` | Presses the agent panel's microphone: listening starts, or stops. `AAW_SPEECH=FILE` puts a stand-in in the Mac's recognizer's place that gives the file's words a tenth of a second apart, so `--listen --wait 2` fills the field from it for the picture; without it the real recognizer asks the person for the microphone |
| `--settings`, `--settings-pane NAME` | Opens the Settings window, as AAW › Settings… (⌘,) does, at the pane named, `audio`, `agent` or `elevenlabs`, or the one shown last; `--snapshot NAME.png` then also writes `NAME-settings.png` of its content, without the toolbar. With `AAW_GENERATE_URL` naming a stand-in on this Mac and `AAW_TEST_GENERATE_KEY` set, the pane and the browser's Generate read that key and send there, as `daw` does |
| `--export PATH [--export-level LEVEL] [--export-range START-END]` | After the actions, writes what is heard as PATH, as File › Export Audio…'s Export does: the format is the extension's (`.wav`, `.aiff`, `.flac` 24-bit, `.m4a`, `.mp3`) at the song's rate, the level `peak=-1`, `lufs=-14`, `gain=-3` or `rendered`, as rendered unless given, and the range the one ⇧⌘R starts with, the selected clips' span or the whole song, unless `--export-range` gives beats. What the command reported is printed, then the picture is taken if one was asked for, with the banner in it, and the run quits; a file that is there is refused as the command refuses it, and a failed export says why on stderr and ends with status 1 |
| A sheet over the window | With a sheet open, such as Export Audio's from `--key cmd+shift+r`, `--snapshot NAME.png` also writes `NAME-sheet.png` of its content |

Run `daw` commands against the song meanwhile to see them land in the picture.
A click is queued and a key is sent at once, so a click that follows a typed
name or marker can land after the key that follows it: leave `--wait 1`
after such a click. Each action makes the window key first and a key goes to
the window itself, so a run works while another app, or another AAW, is in
front.
A key that plays is heard on the speakers. Headers are 212 points wide and rows
start 109 points down, under a ruler whose marker strip is from 75 to 91 points
down: 46 for each track, more while its sends or lanes show
(46 for each lane). The detail panel is the bottom 214 points until the line
above it is dragged (`--drag 700,384,700,204` on a window 600 high makes it
394), its devices from x = 212. While the samples show, everything else is
361 points further right.
A menu, such as Add Effect, a choice in a device, + Lane or a header's or a
clip's context menu, waits for a person
and cannot be scripted, and neither can a drag from the samples or the Finder:
`--drop` does what a drag from the Finder does when it ends, without the
outline shown on the way, and the + by a sample or a `daw` command does the
rest. The piano roll's notes start 96 points right of the panel's left, at
x = 308, under a 16-point ruler; a note is 10 points high, and the
clip opens fitted to the width with its notes in the middle of the height, so
read a picture to find a note's place. The velocity lane is the panel's bottom
56 points, a note's stalk a point right of its start. The selected note's fields are at the
panel's left: Note, At and Length, and Velocity, 21 points apart. A clip's title strip is 14 points high, with its notes or its waveform under it; an
audio clip's fade handles are in the top third of the waveform, at the corners
until it has fades. Install
Command Line Tool asks in an alert, which also waits for a person, and so do
Save As… and the question about an Untitled project: `daw move` and `daw copy`
do what Save As… does. A MIDI track's Sampler panel starts 8 points into the
devices, at x = 220, with its title strip 24 points high; its waveform is
204 by 92 points from 6 points inside the panel, so a marker at the file's
start is at x = 226 and one at its end at x = 430, and Root's Measure button
is at the panel's right, about x = 640 in the first row. The Synth's panel
starts at x = 220 too, its header 24 points high; its first column holds the
keys under six fields, from about y = 258 into the panel at its least
height, and a column's drawing is right under its title, 34 points high for a
wave or an LFO and 56 for the filter or an envelope. A key pressed by
`--click` plays through the speakers. An equalizer's panel is 440 points
wide; its curve starts 6 points in and 6 under its title strip and runs to
43 points above the panel's foot, 20 Hz at its left edge and 20 kHz at its
right in equal ratios, +30 dB at its top and −30 at its foot, so at the least
height a band's point at 1 kHz and 0 dB on the first device is about
(464, 483), and at +6 dB (464, 472): read a picture to find a point before
dragging it. A `--drag` from a point sets its band, as a person's drag does.
The Audio Clip panel's warp editor starts 10 points right of the panel's
header column, at x = 222, under a line 18 points high; at the least height
on a 720-high window its ruler is y ≈ 534 to 550, its marker strip 550 to
564 and its waveform from there to about 712, the clip fitted across it when
first shown. A marker's x is read from a picture; a `--drag` from it along
the strip moves it, and a `--double-click` on the waveform adds one.

## Layout

| Path | Holds |
|---|---|
| `Sources/AAWCore` | The generated bindings (not in Git) |
| `Sources/AAWApp/SongModel.swift` | A song open in the app: what the host reports, the selection, and the edits and transport commands sent to the host |
| `Sources/AAWApp/ArrangementView.swift` | The timeline and headers, an AppKit view drawn with Core Graphics, the mouse and keys that edit them, and what a dropped sample lands on |
| `Sources/AAWApp/AudioClipLayout.swift` | An audio clip as it is drawn and dragged: its parts under the pointer, how far an edge or a fade goes, and the curve of a shaped automation segment, tested in `Tests` |
| `Sources/AAWApp/Waveform.swift` | The peaks the host sends for each track and each file, and the columns a clip draws from them, tested in `Tests` |
| `Sources/AAWApp/TextLines.swift` | Lines of text laid out once and drawn many times |
| `Sources/AAWApp/TimelineLayout.swift` | Zoom, scroll, the grid, the ruler's strips, a marker's flag and what a click or drag means, tested in `Tests` |
| `Sources/AAWApp/TempoMap.swift` | The song's tempo steps from the host: a beat's second and back, the tempo at a beat and a span cut at the steps, for the time strip, the tempo field and the export sheet; `WarpMap`, a clip's warp markers, a stretch at a time, and a marker dragged or slid within its neighbors; `ClipTime`, the second of an audio clip's file at a beat, through the steps for a clip at its own speed or through its markers for a warped one, which its waveform is drawn by |
| `Sources/AAWApp/WarpEditor.swift` | The Audio Clip panel's warp editor, an AppKit view: the file's waveform along the song's bars, its beat map and its warp markers, dragged, slid, added and removed, with its menu and keys; and the line over it |
| `Sources/AAWApp/WarpLayout.swift` | The warp editor's geometry: its fit to the clip, zoom, scroll, grid and the marker under a press, tested in `Tests` |
| `Sources/AAWApp/Grid.swift` | The grid values, their names as note values and the steps the Grid menu takes through them, tested in `Tests` |
| `Sources/AAWApp/HeaderLayout.swift` | Where a header's controls and a row's lanes are, how a level reads a drag and how a lane or a knob maps its range, tested in `Tests` |
| `Sources/AAWApp/Recording.swift` | The count-in kept across launches and the words of Record and the arm, tested in `Tests` |
| `Sources/AAWApp/TypingKeyboard.swift` | The typing keyboard's layout, Ableton's, and its octave and velocity, tested in `Tests`; the window takes its keys in `App.swift`, the model holds the notes down in `SongModel.swift` |
| `Sources/AAWApp/ContextMenus.swift` | What a right click on a header, a clip, an effect or the marker strip offers, as lists the views make menus from, tested in `Tests` |
| `Sources/AAWApp/DeviceView.swift` | The detail panel, its devices and an audio clip's settings: a row's chain, a panel for each effect drawn from its fields, the equalizer's curve as an AppKit view where its points are dragged and its spectrum read, a MIDI track's instrument, and the bar a number is dragged with |
| `Sources/AAWApp/AnalyzerWindow.swift` | An analyzer's window and its panes, an AppKit view drawn at the display's rate, with the dividers, the fill marks and the menu of panes; the analyzer's strip in the device panel |
| `Sources/AAWApp/AnalyzerLayout.swift` | The arrangement of an analyzer's panes in three columns, kept in the app's defaults, the rects it gives them, what a drag on a divider means, the scales the meters, the history and the vectorscope are drawn on, and how the spectrogram's and the waveform's textures scroll and take a reading's new columns, tested in `Tests` |
| `Sources/AAWApp/AnalyzerTexture.swift` | A texture that scrolls with time: a bitmap a column is written to for each moment measured, drawn as an image over its own pixels, for the spectrogram and the waveform |
| `Sources/AAWApp/DynamicsView.swift` | The compressor's display, the limiter's, the clipper's, the de-esser's and the gate's meters and a folded device's reduction bar, read from the audio thread each frame drawn, and the threshold's drag |
| `Sources/AAWApp/DynamicsLayout.swift` | Where those draw a level and a reduction, the hops folded into columns, what a drag of the threshold sets and the most held, tested in `Tests` |
| `Sources/AAWApp/EqLayout.swift` | Where the equalizer's panel puts its points and what a drag means: each band's response as the engine's sections give it, the curve they make, a point's band and what a point dragged to a place sets, and the spectrum's columns, tested in `Tests` |
| `Sources/AAWApp/SamplerPanel.swift` | The Sampler device: its waveform with the markers for the part the keys play, an AppKit view, the root note and Measure, the pad's fields, and what a drop on it loads |
| `Sources/AAWApp/DrumRackPanel.swift` | The Drum Rack: its overview, its grid of pads with what a drop on one loads, its list of pads, and the selected pad as the Sampler's panel with the fields only a Drum Rack's pad shows |
| `Sources/AAWApp/DrumRackLayout.swift` | Which keys the Drum Rack's grid shows, where the overview draws each key and its frame, and where a click moves it, tested in `Tests` |
| `Sources/AAWApp/SamplerLayout.swift` | Where the Sampler's markers are on its waveform, which one a point takes hold of and how far a drag goes, tested in `Tests` |
| `Sources/AAWApp/SynthPanel.swift` | The Synth: its header with the patch and the menu that saves and loads, a column of controls for each part of the patch drawn from its fields, the wave, filter, envelope and LFO drawings as AppKit views where they are dragged, the keys, the matrix's entries, the source tabs and their drops, and the lane mark beside a field |
| `Sources/AAWApp/SynthLayout.swift` | Where the Synth's drawings put things and what a drag means: the filter's response and its corner, an envelope's handles, a wave or an LFO over a cycle, the keys and an entry's reach, tested in `Tests` |
| `Sources/AAWApp/NoteEditor.swift` | The piano roll, an AppKit view, and the fields beside it |
| `Sources/AAWApp/PianoRollLayout.swift` | Where a note clip's notes are in the piano roll, and how the grid and a drag move them, tested in `Tests` |
| `Sources/AAWApp/BrowserView.swift` | The browser: favorites, shared folders, sample search, the device lists, the Synth's patches and the effect racks |
| `Sources/AAWApp/SongView.swift` | The window's SwiftUI: transport bar, banners, activity panel |
| `Sources/AAWApp/CommandLineTool.swift` | The bundle's `daw` and its link on the PATH: what is there now, the commands that make and remove it, and what the menu item asks, tested in `Tests` |
| `Sources/AAWApp/Export.swift` | File › Export Audio…: the sheet's choices and range as the arguments of the bundle's `daw export`, a range as bars and beats in the meter, the command's result as the banner reads it, and the process that runs it off the main thread, tested in `Tests` |
| `Sources/AAWApp/AgentPanel.swift` | The agent panel's model: the project's threads, the conversation shown and its rows, the events read from the process, the requests waiting for the person, and what each message carries ahead of the person's words, tested in `Tests` over a stand-in program |
| `Sources/AAWApp/AgentPanelView.swift` | The agent panel's SwiftUI: the header and the popover of threads, the rows as they stream, the bubble, the blocks, the cards, the scrolling and the well the field sits in |
| `Sources/AAWApp/AgentActivity.swift` | What the live line says for a tool: Claude Code's description of a command turned to "-ing", else words from the command, the slowest `daw` verb of a chain, and the kind of work that chooses its picture; how long a step holds and how fast the light crosses at a tempo, tested in `Tests` |
| `Sources/AAWApp/AgentActivityLine.swift` | The live line's SwiftUI: each kind's moving picture, drawn on a 14-point square, the light crossing the words, a step rising in as the last rises out |
| `Sources/AAWApp/AgentComposer.swift` | The field the person types to the agent in, an AppKit text view that grows with its text and reads Return, Shift-Return, Escape and a paste of files or an image, tested in `Tests` |
| `Sources/AAWApp/AgentSpeech.swift` | Speech into the field: the transcriber the panel listens through, the Mac's recognizer on the device over the microphone and a stand-in that reads a file's words, what firms up between two hypotheses, tested in `Tests` |
| `Sources/AAWApp/AgentAttachments.swift` | What goes with a message: a file read by its kind, an image scaled and encoded, a sound's length, a MIDI file's tracks and notes, a sound recorded in the panel with the song's tempo and beat, a clip by reference, the list in the message and its reading back, tested in `Tests` |
| `Sources/AAWApp/AgentMentions.swift` | What `@` names in the field: the song's rows, clips, samples, sections and markers, the library's references and the project's files as candidates, their groups and filter, where `@name` stands in a text and which things a text names, tested in `Tests` |
| `Sources/AAWApp/MarkdownBlocks.swift` | The agent's text cut into blocks, paragraphs, headings, lists, fences, quotes, rules and tables, for the panel to draw each as itself, tested in `Tests` |
| `Sources/AAWApp/AgentSession.swift` | Finding the person's Claude Code through their shell, the arguments and the prompt a conversation is started with, the workspace, and the process read as lines of JSON, tested in `Tests` |
| `Sources/AAWApp/AgentQuestions.swift` | The agent's questions with choices: read from `AskUserQuestion`'s input, one or several options and Other chosen, the answers in the words the tool takes, and an answer marked again, tested in `Tests` |
| `Sources/AAWApp/AgentApproval.swift` | What the agent may do without asking: a shell line read as its commands, `daw` on the project allowed, the rest asked, tested in `Tests` |
| `Sources/AAWApp/AgentThreads.swift` | `.daw/threads.json`, the context wrapped ahead of a message, and Claude Code's own record of sessions read for a folder's list and a resumed thread's earlier messages, tested in `Tests` |
| `Sources/AAWApp/ExportSheet.swift` | The Export Audio sheet: the name, the range's bar, beat and sixteenth fields with what they say, a place off the grid as the nearest sixteenth and milliseconds, the format, rate, depth or bitrate, level and ceiling |
| `Sources/AAWApp/Projects.swift` | The index of the projects the app knows, and what closing a project does, tested in `Tests` |
| `Sources/AAWApp/App.swift` | The app delegate, menus, windows, launch, opening a project off the main thread, Save As…, closing and the command line |
| `Sources/AAWApp/OpeningPanel.swift` | The panel that says a project is opening, with Cancel, when its host takes over half a second |
| `Sources/AAWApp/Stalls.swift` | The watch on the main thread: each piece of work over a tenth of a second, with its stacks, logged and reported by `--measure`, tested in `Tests` |
| `Sources/AAW` | The executable's entry point |

## Limits

- The playhead is drawn where the output is: the audio thread's position less
  the song's latency and the delay the output device reports.
- A take is not heard through the track's chain while it records: the input
  is monitored by the Mac or the interface, not the app. The input's level is
  not drawn ([recording](../../docs/features/recording.md)).
- Track colors are given out in the order tracks are first seen and are not
  saved; the song format has no color.
- A sample added from the browser plays at its own tempo: a loop in a Sampler
  is fitted to the song with `daw pad set SONG TRACK PAD --source-bpm BPM`,
  and an audio clip with the Tempo in its panel.
- Audio clips that overlap on a track both play, and nothing crossfades them. A
  clip's lead is drawn but set with `daw`. The window does not zoom out when the
  song grows.
- A trim or a fade out of a long file at another sample rate than the song's
  takes the engine a moment: about half a second for two minutes of audio.
- A sample on a MIDI track's header or its Sampler makes a sampler of one pad
  on every note, played as it is at middle C whatever its pitch until Root is
  set; a kit of pads on notes is made with `daw instrument map`. The Sampler
  has no note range, glide, sustain loop or filter, and is not played from a
  keyboard. Its root note is the sample's, so every pad of that file follows.
- The Synth's keys play a note a beat long, which cannot be held or let go
  early, and play nothing through a Sampler. The panel renames no part and
  no macro; `daw synth set` does. An effect dragged from the browser onto a
  MIDI track lands on its inserts; the patch's own chain takes effects from
  the + menu. The patches the header and the browser
  list are read when they are shown and when the window comes to the front,
  not while a terminal saves one in front of them.
- What Copy took is kept in the window, not on the system's clipboard, and is
  pasted into the same song. A copied effect comes without the lanes that
  automated it, and an effect of a Synth's own chain is not copied, dragged
  or duplicated; the patch's + menu adds one. An effect is not moved to
  another row by dragging.
- A sample is played from its file by the system, not through the song's
  engine, so it is heard at its own level, pitch and tempo.
- Names are IDs: letters, digits, `-` and `_`, starting with a letter.
- A drag in the clear of the timeline selects clips, not a range of time.
  Automation points are not copied.
- A lane shows levels from -60 to +6 dB (sends to 0), as the faders do; a point
  outside that is drawn at the edge, and a drag brings it inside.
- An effect's ID is set with `daw set`; the panel shows it.
- An effect added, removed, bypassed or moved while the song plays is heard
  after a 10 ms dip, and so is a change to a field that reshapes a device.
- A marker is a point with a few words: it has no length, color or kind, and
  several are not selected, moved or copied together. The marker strip is
  there whether or not the song has markers.
- Save As… does not replace a folder that is already there.
- Which groups are folded is kept by the window, not saved with the project.
- The analyzer's panes are arranged by hand each time rather than from a
  saved set; the agent cannot read its numbers.
- The agent panel drives the person's own Claude Code, found through their
  interactive login shell or, when that gives no answer within 15 seconds,
  the newest copy a plain login shell and the usual places hold, and says so
  when it is missing or signed out; no other agent
  and no sign-in in the app. One conversation of a project runs at a time.
  It runs in Claude Code's auto mode, so most actions need no approval;
  what auto mode would ask about is a card, unless it is `daw` on the
  project. The mode is not chosen in the panel.
  Deleting a thread leaves Claude Code's record of it where it was. The
  approval card's request was taken from the Agent SDK's documentation;
  a question's and a plan's, the same request, were seen from a real
  session, an Allow card's has not been ([the agent
  panel](../../docs/features/agent-panel.md)). Tables in the agent's text
  are drawn as their lines in monospace, and images as links.
- The app has no icon, and the Python tools are not in its bundle, so Export
  Audio… needs the Python the bundle's `daw` finds, and says so where there is
  none. It exports the whole mix only, one file at a time, and the transport
  bar cannot tell the render from the writing: it says "Exporting" through
  both.
