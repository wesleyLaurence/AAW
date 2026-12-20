import XCTest
@testable import AAWApp

/// What the live line says for a tool: the model's description in "-ing",
/// else words from the command, and the kind of work from the command.
final class AgentActivityTests: XCTestCase {
    private func bash(_ command: String, _ description: String? = nil) -> AgentActivity.Step {
        var input: [String: Any] = ["command": command]
        if let description { input["description"] = description }
        return AgentActivity.step(name: "Bash", input: input)
    }

    func testDescriptionsReadInIng() {
        XCTAssertEqual(AgentActivity.phrase("Render the drop."), "Rendering the drop")
        XCTAssertEqual(AgentActivity.phrase("Set the 808's level"), "Setting the 808's level")
        XCTAssertEqual(AgentActivity.phrase("Render and measure the 808's gain reduction"), "Rendering and measuring the 808's gain reduction")
        XCTAssertEqual(AgentActivity.phrase("Read stack and bass clips"), "Reading stack and bass clips")
        XCTAssertEqual(AgentActivity.phrase("List render files and listen options"), "Listing render files and listen options")
        XCTAssertEqual(AgentActivity.phrase("Import the growl and swell"), "Importing the growl and swell")
        XCTAssertEqual(AgentActivity.phrase("Set tempo, add tracks"), "Setting tempo, adding tracks")
        // Long: the first clause alone.
        XCTAssertEqual(AgentActivity.phrase("Set the lead's level, add EQ and limiter, render and measure"), "Setting the lead's level")
        // Already "-ing", or not a verb the panel knows: as written.
        XCTAssertEqual(AgentActivity.phrase("Shaping the layout"), "Shaping the layout")
        XCTAssertEqual(AgentActivity.phrase("Song map and markers"), "Song map and markers")
        XCTAssertEqual(AgentActivity.phrase("  "), nil)
        XCTAssertEqual(AgentActivity.gerund("Make"), "Making")
        XCTAssertEqual(AgentActivity.gerund("cut"), "cutting")
        XCTAssertEqual(AgentActivity.gerund("tie"), nil)
        XCTAssertEqual(AgentActivity.gerund("see"), nil)
        XCTAssertEqual(AgentActivity.gerund("free"), nil)
    }

    func testTheDescriptionSaysTheCommandChoosesThePicture() {
        XCTAssertEqual(bash("daw render . --section drop", "Render the drop"), .init(kind: .rendering, label: "Rendering the drop"))
        XCTAssertEqual(bash("daw render .", ""), .init(kind: .rendering, label: "Rendering"))
    }

    func testCommandsWithoutADescription() {
        XCTAssertEqual(bash("daw listen renders/latest.json 2>&1 | python3 -c 'import json'"), .init(kind: .listening, label: "Listening"))
        XCTAssertEqual(bash("daw set . tracks.808.gain_db -2"), .init(kind: .levels, label: "Setting levels"))
        XCTAssertEqual(bash("daw set . session.bpm 140"), .init(kind: .tempo, label: "Setting the tempo"))
        XCTAssertEqual(bash("daw effect add . tracks.drums compressor"), .init(kind: .sound, label: "Adding an effect"))
        XCTAssertEqual(bash("daw samples search kick"), .init(kind: .searching, label: "Finding sounds"))
        XCTAssertEqual(bash("daw samples import ~/a.wav"), .init(kind: .importing, label: "Bringing in a sound"))
        XCTAssertEqual(bash("daw samples beats samples.x"), .init(kind: .beats, label: "Hearing the beats"))
        XCTAssertEqual(bash("daw describe batch"), .init(kind: .lookingUp, label: "Looking it up"))
        XCTAssertEqual(bash("daw export . --help"), .init(kind: .lookingUp, label: "Looking it up"))
        XCTAssertEqual(bash("daw section --help"), .init(kind: .lookingUp, label: "Looking it up"))
        XCTAssertEqual(bash("daw batch . --label \"Drop the drums at bar 17\" ops.json"), .init(kind: .arranging, label: "Dropping the drums at bar 17"))
        // The slowest of a chain says it, `cd` first or `uv run` before.
        XCTAssertEqual(bash("cd \"/a b/song\" && daw set . tracks.x.gain_db -1 && daw render . && daw listen renders/latest.json"), .init(kind: .rendering, label: "Rendering"))
        XCTAssertEqual(bash("uv run daw map ."), .init(kind: .reading, label: "Reading the song"))
        // No `daw`: by the program.
        XCTAssertEqual(bash("python3 - <<'EOF'\nimport json\nEOF"), .init(kind: .working, label: "Working it out"))
        XCTAssertEqual(bash("cd \"/a b\" && ls renders"), .init(kind: .files, label: "Looking through files"))
        XCTAssertEqual(bash("S=/tmp/x; ffmpeg -i a.wav b.mp3"), .init(kind: .rendering, label: "Converting audio"))
        XCTAssertEqual(bash("yt-dlp -x url"), .init(kind: .downloading, label: "Downloading"))
        XCTAssertEqual(bash("~/.local/share/uv/tools/mlx-whisper/bin/python run.py"), .init(kind: .transcribing, label: "Hearing the words"))
        XCTAssertEqual(bash("sleep 5"), .init(kind: .waiting, label: "Waiting"))
        XCTAssertEqual(bash("frobnicate"), .init(kind: .working, label: "Working"))
    }

    func testOtherTools() {
        XCTAssertEqual(AgentActivity.step(name: "Read", input: ["file_path": "/p/SONG.md"]), .init(kind: .files, label: "Reading the song's notes"))
        XCTAssertEqual(AgentActivity.step(name: "Edit", input: ["file_path": "/p/SONG.md"]), .init(kind: .writing, label: "Updating the song's notes"))
        XCTAssertEqual(AgentActivity.step(name: "Write", input: ["file_path": "/p/plan.txt"]), .init(kind: .writing, label: "Writing plan.txt"))
        XCTAssertEqual(AgentActivity.step(name: "Skill", input: ["skill": "mashup"]), .init(kind: .working, label: "Following the mashup skill"))
        XCTAssertEqual(AgentActivity.step(name: "Agent", input: ["description": "Study the reference"]), .init(kind: .working, label: "Studying the reference"))
        XCTAssertEqual(AgentActivity.step(name: "Something", input: [:]), .init(kind: .working, label: "Working"))
    }

    /// Every `daw` verb has words of its own, so a new one is not "Working".
    func testEveryDawVerbIsNamed() {
        let verbs = ["describe", "init", "projects", "move", "copy", "inspect", "map", "get", "status", "changes", "timeline",
                     "schedule", "check", "key", "model", "set", "toggle", "remove", "apply", "batch", "undo", "redo", "fmt",
                     "track", "group", "return", "clip", "audio", "note", "pad", "midi", "instrument", "synth", "effect", "send",
                     "lane", "tempo", "section", "marker", "range", "play", "stop", "locate", "loop", "record", "render",
                     "listen", "look", "compare", "joins", "export", "samples", "reference", "separate", "transcribe", "generate",
                     "patch", "rack"]
        for verb in verbs {
            XCTAssertNotEqual(AgentActivity.daw(verb, [], label: nil).step.label, "Working", verb)
        }
    }

    func testHoldAndPeriod() {
        let now = Date()
        XCTAssertEqual(AgentActivity.wait(shownAt: now.addingTimeInterval(-0.2), now: now), 0.4, accuracy: 1e-3)
        XCTAssertEqual(AgentActivity.wait(shownAt: now.addingTimeInterval(-2), now: now), 0)
        XCTAssertEqual(AgentActivity.period(tempo: 140), 240 / 140, accuracy: 1e-9)
        XCTAssertEqual(AgentActivity.period(tempo: 82), 120 / 82, accuracy: 1e-9)
        XCTAssertEqual(AgentActivity.period(tempo: 200), 1.2, accuracy: 1e-9)
        XCTAssertEqual(AgentActivity.period(tempo: 60), 2, accuracy: 1e-9)
        XCTAssertEqual(AgentActivity.period(tempo: 0), 1.7)
    }
}
