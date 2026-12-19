import Foundation

/// What the agent is doing, as the panel's live line says it: a short
/// phrase a musician reads at a glance, and the kind of work it is, which
/// chooses the picture beside it. The phrase is the description Claude Code
/// has the model write with each command, turned to "-ing" ("Render the
/// drop" reads "Rendering the drop"); without one it is said from the
/// command itself. The kind is always read from the command, so the picture
/// never depends on the model's words. Pure, for the tests.
enum AgentActivity {
    /// The kinds of work, each with its own picture.
    enum Kind: String, CaseIterable, Sendable {
        case thinking, reading, lookingUp, listening, rendering, levels, sound, notes, arranging,
             automation, tempo, searching, importing, beats, stems, transcribing, exporting,
             generating, writing, files, waiting, downloading, working
    }

    struct Step: Equatable, Hashable, Sendable {
        var kind: Kind
        var label: String
    }

    /// Before the first command, and while the model decides the next.
    static let thinking = Step(kind: .thinking, label: "Thinking")

    /// A tool's step, from its name and what it was given.
    static func step(name: String, input: [String: Any]) -> Step {
        let description = (input["description"] as? String).flatMap(phrase)
        func string(_ key: String) -> String { input[key] as? String ?? "" }
        switch name {
        case "Bash":
            let said = command(string("command"))
            return Step(kind: said.kind, label: description ?? said.label)
        case "Read":
            let file = (string("file_path") as NSString).lastPathComponent
            return Step(kind: .files, label: file == "SONG.md" ? "Reading the song's notes" : file.isEmpty ? "Reading a file" : "Reading \(file)")
        case "Edit", "Write", "MultiEdit", "NotebookEdit":
            let file = (string("file_path") as NSString).lastPathComponent
            return Step(kind: .writing, label: file == "SONG.md" ? "Updating the song's notes" : file.isEmpty ? "Writing a file" : "Writing \(file)")
        case "Grep", "Glob":
            return Step(kind: .files, label: "Searching files")
        case "WebSearch":
            return Step(kind: .searching, label: "Searching the web")
        case "WebFetch":
            return Step(kind: .downloading, label: "Reading a web page")
        case "Skill":
            let skill = string("skill")
            return Step(kind: .working, label: skill.isEmpty ? "Following a skill" : "Following the \(skill) skill")
        case "TodoWrite":
            return Step(kind: .thinking, label: "Planning")
        case "ToolSearch":
            return Step(kind: .thinking, label: "Getting ready")
        case "Monitor":
            return Step(kind: .waiting, label: description ?? "Waiting")
        default:
            return Step(kind: .working, label: description ?? "Working")
        }
    }

    // MARK: A shell command

    /// A shell command's kind and its label when the model wrote no
    /// description. Of several `daw` commands in one line, the slowest
    /// says it, the one the person waits on: rendering before an edit
    /// before a read.
    static func command(_ command: String) -> Step {
        var best: (weight: Int, step: Step)?
        let pattern = #"(?:^|[\s;&|(`$])daw\s+([a-z][a-z-]*)((?:\s+[^\s;&|]+){0,3})"#
        if let regex = try? NSRegularExpression(pattern: pattern) {
            let text = command as NSString
            for match in regex.matches(in: command, range: NSRange(location: 0, length: text.length)) {
                let verb = text.substring(with: match.range(at: 1))
                let rest = match.range(at: 2).location == NSNotFound ? [] : text.substring(with: match.range(at: 2)).split(separator: " ").map(String.init)
                let said = daw(verb, rest, label: batchLabel(command))
                if best == nil || said.weight > best!.weight { best = said }
            }
        }
        if let best { return best.step }
        return program(command)
    }

    /// A `daw` verb, the words after it and the step's weight.
    static func daw(_ verb: String, _ rest: [String], label: String?) -> (weight: Int, step: Step) {
        if rest.contains("--help") || rest.contains("-h") { return (0, Step(kind: .lookingUp, label: "Looking it up")) }
        let sub = rest.first { !$0.hasPrefix("-") && $0 != "." } ?? ""
        switch verb {
        case "separate": return (6, Step(kind: .stems, label: "Separating the stems"))
        case "transcribe": return (6, Step(kind: .transcribing, label: "Transcribing"))
        case "generate": return (6, Step(kind: .generating, label: "Generating a sound"))
        case "render": return (5, Step(kind: .rendering, label: "Rendering"))
        case "export": return (5, Step(kind: .exporting, label: "Exporting"))
        case "listen", "joins": return (4, Step(kind: .listening, label: "Listening"))
        case "look": return (4, Step(kind: .listening, label: "Looking at the sound"))
        case "compare": return (4, Step(kind: .listening, label: "Comparing"))
        case "record": return (4, Step(kind: .listening, label: "Recording"))
        case "samples":
            switch sub {
            case "import": return (3, Step(kind: .importing, label: "Bringing in a sound"))
            case "audition": return (2, Step(kind: .listening, label: "Auditioning a sound"))
            case "beats", "hits": return (4, Step(kind: .beats, label: "Hearing the beats"))
            case "form", "chords", "sound", "study", "analyze", "key": return (4, Step(kind: .beats, label: "Studying a sound"))
            case "inspect": return (1, Step(kind: .beats, label: "Reading a sound"))
            default: return (2, Step(kind: .searching, label: "Finding sounds"))
            }
        case "reference": return (3, Step(kind: .beats, label: "Studying a reference"))
        case "batch", "apply": return (2, Step(kind: .arranging, label: label ?? "Editing the song"))
        case "set":
            let path = rest.joined(separator: " ")
            if path.range(of: #"(gain_db|pan|volume|level|send)"#, options: .regularExpression) != nil {
                return (2, Step(kind: .levels, label: "Setting levels"))
            }
            if path.range(of: #"(bpm|tempo)"#, options: .regularExpression) != nil {
                return (2, Step(kind: .tempo, label: "Setting the tempo"))
            }
            return (2, Step(kind: .arranging, label: "Editing the song"))
        case "toggle": return (2, Step(kind: .levels, label: "Switching a setting"))
        case "remove": return (2, Step(kind: .arranging, label: "Taking something out"))
        case "undo": return (2, Step(kind: .arranging, label: "Undoing"))
        case "redo": return (2, Step(kind: .arranging, label: "Redoing"))
        case "effect": return (2, Step(kind: .sound, label: sub == "add" ? "Adding an effect" : "Shaping the sound"))
        case "synth", "patch", "instrument", "rack": return (2, Step(kind: .sound, label: "Shaping the sound"))
        case "clip", "note", "midi", "pad": return (2, Step(kind: .notes, label: "Writing notes"))
        case "lane": return (2, Step(kind: .automation, label: "Drawing automation"))
        case "tempo": return (2, Step(kind: .tempo, label: "Setting the tempo"))
        case "marker": return sub == "list" ? (1, Step(kind: .reading, label: "Reading your markers")) : (2, Step(kind: .arranging, label: "Placing a marker"))
        case "track", "group", "return", "section", "range", "audio", "send": return (2, Step(kind: .arranging, label: "Arranging"))
        case "play", "locate", "loop", "stop": return (1, Step(kind: .listening, label: "Playing"))
        case "get", "inspect", "map", "status", "timeline", "changes", "key", "schedule", "check", "model", "projects":
            return (1, Step(kind: .reading, label: "Reading the song"))
        case "init", "move", "copy", "fmt": return (1, Step(kind: .files, label: "Setting up the project"))
        case "describe": return (0, Step(kind: .lookingUp, label: "Looking it up"))
        default: return (1, Step(kind: .working, label: "Working"))
        }
    }

    /// A batch's own name for its step, `--label "Drop the drums"`.
    static func batchLabel(_ command: String) -> String? {
        let pattern = #"--label[ =](?:"([^"]+)"|'([^']+)')"#
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return nil }
        let text = command as NSString
        guard let match = regex.firstMatch(in: command, range: NSRange(location: 0, length: text.length)) else { return nil }
        for i in [1, 2] where match.range(at: i).location != NSNotFound {
            return phrase(text.substring(with: match.range(at: i)))
        }
        return nil
    }

    /// A line with no `daw` in it, by the program it runs.
    static func program(_ command: String) -> Step {
        // `cd` and variables set first are not the program.
        let rest = command.replacingOccurrences(of: #"^\s*cd\s+[^;&]*(?:&&|;)\s*"#, with: "", options: .regularExpression)
        var words = rest.split(whereSeparator: \.isWhitespace).map(String.init)
        while let first = words.first, first.contains("=") || ["&&", ";", "uv", "run", "env"].contains(first) {
            words.removeFirst()
        }
        let program = ((words.first ?? "") as NSString).lastPathComponent
        if command.contains("whisper") { return Step(kind: .transcribing, label: "Hearing the words") }
        switch program {
        case "python", "python3", "jq", "awk", "bc": return Step(kind: .working, label: "Working it out")
        case "cat", "ls", "find", "grep", "rg", "head", "tail", "sed", "wc", "du", "stat", "file", "tree", "which":
            return Step(kind: .files, label: "Looking through files")
        case "mkdir", "cp", "mv", "rm", "touch", "ln", "rsync": return Step(kind: .files, label: "Tidying files")
        case "ffmpeg", "ffprobe", "sox", "afconvert", "afinfo": return Step(kind: .rendering, label: "Converting audio")
        case "yt-dlp", "curl", "wget": return Step(kind: .downloading, label: "Downloading")
        case "sleep", "until", "wait": return Step(kind: .waiting, label: "Waiting")
        default: return Step(kind: .working, label: "Working")
        }
    }

    // MARK: The model's words

    /// A description as the live line says it: each clause's verb in
    /// "-ing", the first clause alone when the whole is long, no full stop.
    /// Nil for an empty one.
    static func phrase(_ description: String) -> String? {
        var text = description.trimmingCharacters(in: .whitespacesAndNewlines)
        while text.hasSuffix(".") { text.removeLast() }
        guard !text.isEmpty else { return nil }
        let clauses = text.components(separatedBy: ", ").map(clause)
        var said = clauses.joined(separator: ", ")
        if said.count > 52 { said = clauses[0] }
        return said.prefix(1).uppercased() + said.dropFirst()
    }

    /// One clause: its first word in "-ing", and a verb after "and" or
    /// "then" where it ends the clause or a word such as "the" follows it,
    /// so "render and measure the drop" turns both and "the hats and pad
    /// sounds" neither, when they are verbs the panel knows.
    static func clause(_ text: String) -> String {
        var words = text.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
        for i in words.indices {
            let verb = i == 0 || (["and", "then"].contains(words[i - 1].lowercased())
                && (i == words.count - 1 || determiners.contains(words[i + 1].lowercased())))
            if verb, let ing = gerund(words[i]) { words[i] = ing }
        }
        return words.joined(separator: " ")
    }

    /// Words that start what a verb acts on.
    static let determiners: Set<String> = [
        "the", "a", "an", "it", "its", "them", "each", "every", "both", "all", "this", "that",
        "these", "those", "their", "your", "my", "his", "her", "one", "two", "three", "how", "what", "where",
    ]

    /// A verb in "-ing", keeping its first letter's case; nil when the
    /// word is not one the panel knows as a verb.
    static func gerund(_ word: String) -> String? {
        let lower = word.lowercased()
        guard verbs.contains(lower) else { return nil }
        let ing: String
        if let irregular = doubled[lower] {
            ing = irregular
        } else if lower.hasSuffix("ie") {
            ing = String(lower.dropLast(2)) + "ying"
        } else if lower.hasSuffix("e"), !lower.hasSuffix("ee"), !lower.hasSuffix("ye"), !lower.hasSuffix("oe") {
            ing = String(lower.dropLast()) + "ing"
        } else {
            ing = lower + "ing"
        }
        return word.first?.isUppercase == true ? ing.prefix(1).uppercased() + ing.dropFirst() : ing
    }

    /// Verbs whose last letter doubles.
    static let doubled: [String: String] = [
        "set": "setting", "get": "getting", "put": "putting", "cut": "cutting", "map": "mapping",
        "stop": "stopping", "drop": "dropping", "trim": "trimming", "plot": "plotting", "split": "splitting",
        "run": "running", "fit": "fitting", "chop": "chopping", "clip": "clipping", "snap": "snapping",
        "swap": "swapping", "pad": "padding", "tap": "tapping", "step": "stepping", "scan": "scanning",
        "plan": "planning", "let": "letting", "dim": "dimming", "nab": "nabbing", "grab": "grabbing",
        "pin": "pinning", "skip": "skipping", "slot": "slotting", "spot": "spotting", "sum": "summing",
        "zip": "zipping", "strip": "stripping", "ship": "shipping", "fix": "fixing", "mix": "mixing",
    ]

    /// The verbs a command's description starts with, from the descriptions
    /// written in the person's sessions, and the rest of a studio's.
    static let verbs: Set<String> = [
        "add", "adjust", "align", "analyze", "append", "apply", "arrange", "attach", "audition", "automate",
        "balance", "boost", "bounce", "bring", "build", "bump", "calculate", "carve", "center", "change",
        "check", "chop", "clean", "clear", "clip", "close", "collect", "compare", "compress", "compute",
        "confirm", "convert", "copy", "count", "create", "crossfade", "cut", "delete", "describe", "detect",
        "dim", "double", "download", "draw", "drop", "duck", "duplicate", "edit", "equalize", "estimate",
        "export", "extend", "extract", "fade", "fetch", "fill", "filter", "find", "fit", "fix", "flip",
        "follow", "format", "freeze", "gate", "generate", "get", "give", "glue", "grab", "group", "hear",
        "import", "insert", "inspect", "install", "keep", "layer", "lengthen", "lift", "limit", "list",
        "listen", "load", "locate", "look", "loop", "lower", "make", "map", "mark", "match", "measure",
        "merge", "mix", "move", "mute", "name", "normalize", "note", "nudge", "open", "pad", "pan",
        "parse", "pick", "pin", "pitch", "place", "plan", "play", "plot", "point", "prepare", "preview",
        "print", "probe", "pull", "push", "put", "quantize", "raise", "read", "rebuild", "record",
        "reduce", "remove", "rename", "render", "reorder", "repeat", "replace", "rerender", "reset",
        "resample", "restore", "retime", "reverse", "review", "route", "run", "sample", "save", "scan",
        "score", "search", "separate", "set", "shape", "shift", "shorten", "show", "sidechain", "silence",
        "skip", "slice", "slow", "smooth", "snap", "solo", "sort", "speed", "split", "start", "step",
        "stop", "stretch", "strip", "study", "sum", "swap", "swing", "take", "tame", "test", "thin",
        "tidy", "tighten", "time", "trace", "transcribe", "transpose", "trim", "try", "tune", "turn",
        "undo", "update", "use", "verify", "view", "wait", "warp", "watch", "widen", "write",
    ]
}

extension AgentActivity {
    /// The least time a step stays on the line.
    static let hold: TimeInterval = 0.6

    /// How long a new step waits for the one shown since `shownAt`.
    static func wait(shownAt: Date, now: Date) -> TimeInterval {
        max(0, hold - now.timeIntervalSince(shownAt))
    }

    /// Seconds for the band to cross the words: a bar of four beats at the
    /// tempo, halved or doubled until it is between 1.2 and 2.4 seconds.
    static func period(tempo: Double) -> Double {
        guard tempo.isFinite, tempo > 0 else { return 1.7 }
        var bar = 240 / tempo
        while bar > 2.4 { bar /= 2 }
        while bar < 1.2 { bar *= 2 }
        return bar
    }
}
