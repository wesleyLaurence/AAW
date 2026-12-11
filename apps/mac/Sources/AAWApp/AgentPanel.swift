import AAWCore
import AppKit
import Observation

/// The conversation with the agent in a project's window: the project's
/// threads, the one shown, its messages as they stream, the tools the agent
/// runs with their results, the requests waiting for the person's answer,
/// and the state of the person's own Claude Code. One runs for each open
/// project, in the project's folder, so two windows have two agents at work.
@MainActor
@Observable
final class AgentPanel {
    /// A row of the conversation.
    enum Entry: Identifiable, Equatable {
        /// The person's words, and what went with them.
        case person(id: Int, text: String, attachments: [AgentAttachment] = [])
        case agent(id: Int, text: String)
        /// A tool the agent used: what it was given, what came back, and
        /// the step the live line says while it is the latest.
        case tool(id: Int, use: String, name: String, summary: String, result: String?, failed: Bool, step: AgentActivity.Step)
        /// A request the person answers: allowed, refused, or still waiting.
        case approval(id: Int, request: String, summary: String, allowed: Bool?)
        /// Questions the agent asks with choices, and where they stand.
        /// `request` is empty for one read from a resumed thread's record.
        case question(id: Int, request: String, questions: [AgentQuestion], outcome: AgentQuestion.Outcome)
        /// A plan the agent proposes before it acts: approved, kept
        /// planning, or still waiting.
        case plan(id: Int, request: String, plan: String, approved: Bool?)
        /// A word from the panel: a resumed conversation, a stop, an error.
        case note(id: Int, text: String)

        var id: Int {
            switch self {
            case .person(let id, _, _), .agent(let id, _), .tool(let id, _, _, _, _, _, _), .approval(let id, _, _, _),
                 .question(let id, _, _, _), .plan(let id, _, _, _), .note(let id, _): id
            }
        }

        /// The request the entry answers, for one that answers a request.
        var request: String? {
            switch self {
            case .approval(_, let request, _, _), .question(_, let request, _, _), .plan(_, let request, _, _): request
            default: nil
            }
        }

        var isTool: Bool {
            if case .tool = self { return true }
            return false
        }
    }

    /// The entries the conversation draws: all but the tools, which are
    /// said only by the live line while they are the latest.
    static func shown(_ entries: [Entry]) -> [Entry] {
        entries.filter { !$0.isTool }
    }

    /// What the live line at the conversation's foot says: nothing while
    /// the agent is idle, while its words stream or while a card waits for
    /// the person; the latest tool's step after a tool; Thinking before the
    /// first and after words end.
    var activity: AgentActivity.Step? {
        Self.activity(entries, working: working, streaming: streamingID != nil)
    }

    static func activity(_ entries: [Entry], working: Bool, streaming: Bool) -> AgentActivity.Step? {
        guard working, !streaming else { return nil }
        switch entries.last {
        case .tool(_, _, _, _, _, _, let step)?: return step
        case .approval(_, _, _, nil)?, .plan(_, _, _, nil)?, .question(_, _, _, .waiting)?: return nil
        default: return AgentActivity.thinking
        }
    }

    /// Whether the person's Claude Code can be used.
    enum Status: Equatable {
        /// Not looked for yet.
        case unknown
        case ready
        /// Not found by the person's shell.
        case missing
        /// Found, and signed out: what it said.
        case signedOut(String)
        /// Found, and failed to run: what it said.
        case failed(String)
    }

    /// The project's threads, most recent first.
    private(set) var threads: [ThreadList.Entry] = []
    /// The thread shown; nil while a new conversation waits for its first message.
    private(set) var currentID: String?
    private(set) var entries: [Entry] = []
    /// Whether the agent is on a turn.
    private(set) var working = false
    private(set) var status = Status.unknown
    /// The entry whose text is streaming in, for the cursor at its end.
    private(set) var streamingID: Int?
    /// What the person is typing.
    var draft = "" {
        didSet {
            guard draft != oldValue else { return }
            listClosed = false
            draftChanged()
        }
    }

    // The skills under `/`.

    /// The commands the engine listed in its handshake, for `/` in the
    /// field; the last list the project saw until a new process answers.
    private(set) var commands: [AgentCommand] = []
    /// The commands in their groups, as the list shows them unfiltered.
    private(set) var sections: [AgentCommands.Section] = []
    /// Whether the running process has answered the handshake.
    private(set) var handshook = false
    /// The skill chosen from the list, or typed out whole, a chip wherever
    /// its `/name` stands in the draft, while it does.
    private(set) var chip: AgentCommand?
    /// Where the panel is in its window, top-left origin, as SwiftUI lays
    /// it out, so that a click in the window can be told to be in it.
    @ObservationIgnored var frame: CGRect = .zero
    /// The panel has ⌘+, ⌘− and ⌘0 for its text: the person's last click in
    /// the window was in it, or its field took the keys since. A click
    /// elsewhere or Escape in the field gives them back to the timeline.
    @ObservationIgnored var hasKeys = false
    /// What the person typed after `/`, while the list shows; nil when it
    /// does not.
    private(set) var commandQuery: String?
    /// The characters of `/` and the query in the draft, while the list shows.
    @ObservationIgnored private var commandRange: NSRange?
    /// The row the keys are on, over the sections' commands in order.
    private(set) var commandSelection = 0
    /// Escape closed the list for this draft; the next keystroke opens it.
    @ObservationIgnored private var listClosed = false
    /// The last list each project folder saw, for the moment before a new
    /// process answers.
    @ObservationIgnored private static var lastCommands: [String: [AgentCommand]] = [:]

    // The song's things under `@`.

    /// What the person typed after `@`, while the list of the song's things
    /// shows; nil when it does not.
    private(set) var mentionQuery: String?
    /// The characters of `@` and the query in the draft, while the list shows.
    @ObservationIgnored private var mentionRange: NSRange?
    /// The row the keys are on, over the sections' mentions in order.
    private(set) var mentionSelection = 0
    /// Where the caret is in the draft, in UTF-16 units, as the field tells it.
    var caret = 0 {
        didSet {
            guard caret != oldValue else { return }
            commandChanged()
            mentionChanged()
        }
    }
    /// Where the field puts the caret once, after a mention is chosen.
    struct CaretRequest: Equatable {
        var id: Int
        var caret: Int
    }
    private(set) var caretRequest: CaretRequest?
    /// What can be mentioned, read for the arrangement's revision and the
    /// project's folder, and again when the list opens.
    @ObservationIgnored private var cachedMentions: (revision: UInt64, folder: String, list: [AgentMention])?

    // What goes with the next message.

    /// The files and clips attached since the last message, as chips above
    /// the field, in the order they were added.
    private(set) var attachments: [AgentAttachment] = []
    /// The paths attached in this conversation, which the agent may read
    /// without a card.
    @ObservationIgnored private(set) var attachedPaths: Set<String> = []

    // Speaking.

    /// Whether the microphone is on and the words go into the field.
    private(set) var listening = false
    /// The microphone's level while listening, 0 to 1, for the ring.
    private(set) var inputLevel: Float = 0
    /// What was heard since listening began, the recognizer's latest
    /// hypothesis, which the draft ends with.
    @ObservationIgnored private var spoken = ""
    /// The hypothesis before this one, which tells how much has firmed up.
    @ObservationIgnored private var spokenBefore = ""
    /// The draft before listening began, and the same with a space after
    /// it where the words go on after text.
    @ObservationIgnored private var spokenOriginal = ""
    @ObservationIgnored private var spokenBase = ""
    /// The spoken characters whose words may still change, drawn in the
    /// faint color; nil while nothing is uncertain.
    private(set) var uncertainRange: NSRange?
    /// Stops listening after this long with no new word, once some were
    /// heard, or with none heard at all.
    @ObservationIgnored var pauseAfterWords: TimeInterval = 3
    @ObservationIgnored var pauseAfterNothing: TimeInterval = 10
    @ObservationIgnored private var pauseTimer: Timer?
    /// Escape took the words out, or the person typed: what the recognizer
    /// still says is dropped.
    @ObservationIgnored private var cancelled = false
    /// What turns speech into text: the Mac's recognizer, or the stand-in
    /// `AAW_SPEECH` names; made when first asked for, and checked again
    /// when another takes its place.
    var transcriber: any Transcriber {
        get {
            if let made = madeTranscriber { return made }
            let made = Transcribers.make(environment: environment)
            madeTranscriber = made
            return made
        }
        set {
            madeTranscriber = newValue
            checkSpeech()
        }
    }

    @ObservationIgnored private var madeTranscriber: (any Transcriber)?

    // Recording a sound.

    /// Whether a sound is being recorded for the next message, from the
    /// moment Record Audio is chosen until the host has written it.
    private(set) var recording = false
    /// How long the sound is so far, and the input's level, 0 to 1, read
    /// from the host several times a second for the strip.
    private(set) var recordingSeconds: Double = 0
    private(set) var recordingLevel: Float = 0
    @ObservationIgnored private var recordingTimer: Timer?
    /// The stop has been asked of the host and not yet answered.
    @ObservationIgnored private var recordingEnding = false

    /// The song whose window this is; set once, after the model is made.
    @ObservationIgnored weak var song: SongModel?

    @ObservationIgnored private var process: AgentProcess?
    /// The thread and the folder the process was started for.
    @ObservationIgnored private var processThread: String?
    @ObservationIgnored private var processFolder: URL?
    @ObservationIgnored private var located: ClaudeCode.Located?
    @ObservationIgnored private var locating: Task<ClaudeCode.Located?, Never>?
    /// The messages the text of which streamed, so that the whole message
    /// that follows is not shown twice.
    @ObservationIgnored private var streamed: Set<String> = []
    /// The entry the current text block streams into.
    @ObservationIgnored private var streaming: Int?
    /// The input of each request waiting for the person, by its request ID.
    @ObservationIgnored private var pending: [String: [String: Any]] = [:] {
        didSet { awaitingAnswer = !pending.isEmpty }
    }
    /// Whether a request waits for the person's Allow or Refuse.
    private(set) var awaitingAnswer = false
    /// The song's revision when the agent's last turn ended: the person's
    /// changes after it go with the next message.
    @ObservationIgnored private var lastTurnRevision: UInt64 = 0
    /// Whether the person pressed Stop during this turn.
    @ObservationIgnored private var stopping = false
    /// The folders the project has had, whose records a thread's earlier
    /// messages are looked for in first.
    @ObservationIgnored private var folders: [URL] = []
    @ObservationIgnored private var ids = 0
    /// The environment of the app, which the agent inherits.
    @ObservationIgnored private let environment: [String: String]

    init(environment: [String: String] = ProcessInfo.processInfo.environment) {
        self.environment = environment
    }

    /// The project's folder, where the agent works.
    private var folder: URL? { song?.url.deletingLastPathComponent() }

    private func next() -> Int {
        ids += 1
        return ids
    }

    // MARK: Threads

    /// Reads the project's threads, and Claude Code's own list for the
    /// folder, and shows the most recent one, if any, where it stopped.
    func start() {
        guard let folder else { return }
        folders = [folder]
        refreshThreads()
        if let first = threads.first { open(first.id) }
        if let last = Self.lastCommands[folder.path] { setCommands(last) }
        checkSpeech()
        locating = Task.detached { [environment] in ClaudeCode.locate(environment: environment) }
        Task { [weak self] in
            guard let self, let task = locating else { return }
            let found = await task.value
            located = found
            if status == .unknown { status = found == nil ? .missing : .ready }
            warm()
        }
    }

    /// Starts the conversation's process before its first message, while
    /// the panel shows, so that the handshake's list of skills is there
    /// when `/` is typed; it waits on its input and costs no turn.
    func warm() {
        guard song?.showsAgent == true, !working, process == nil, folder != nil else { return }
        Task { [weak self] in
            guard let self else { return }
            if located == nil { located = await locating?.value }
            guard let located, !working, process == nil, let folder else { return }
            let id = currentID ?? UUID().uuidString.lowercased()
            _ = start(located, thread: id, folder: folder, resume: currentID != nil && hasRun(id))
        }
    }

    func refreshThreads() {
        guard let folder else { return }
        var list = ThreadList(project: folder)
        // An Untitled project's folder is the app's, and the next Untitled
        // takes its name again once it is saved elsewhere or deleted, so
        // Claude Code's record for it is earlier projects' conversations.
        if song?.untitled != true {
            list.merge(ClaudeTranscripts.sessions(in: ClaudeTranscripts.folder(for: folder)))
        }
        threads = list.entries
    }

    private func saveThreads(_ change: (inout ThreadList) -> Void) {
        guard let folder else { return }
        var list = ThreadList(project: folder)
        change(&list)
        do {
            try list.save()
        } catch {
            note("The thread list was not saved: \(error.localizedDescription)")
        }
        threads = list.entries
    }

    /// A new conversation: nothing shown until the first message, which
    /// starts it.
    func newThread() {
        guard !working else {
            song?.refuse("The agent is still working; wait for it, or press Stop, before starting another conversation")
            return
        }
        endProcess()
        currentID = nil
        entries = []
        attachedPaths = []
        warm()
    }

    /// Shows a thread where it stopped, drawn from Claude Code's record of
    /// it; the next message resumes it.
    func open(_ id: String) {
        guard !working else {
            song?.refuse("The agent is still working; wait for it, or press Stop, before changing conversations")
            return
        }
        guard id != currentID else { return }
        endProcess()
        currentID = id
        entries = []
        attachedPaths = []
        // A long conversation's record is megabytes of JSON: read off the
        // main thread, and put before whatever the panel shows by then.
        histories += 1
        let (asked, folders) = (histories, folders)
        let read = Task.detached { () -> [ClaudeTranscripts.Line]? in
            ClaudeTranscripts.file(of: id, near: folders).map(ClaudeTranscripts.read)
        }
        Task { [weak self] in
            let lines = await read.value
            guard let self, histories == asked, currentID == id else { return }
            showHistory(lines)
        }
        warm()
    }

    /// Counts the histories asked for, so that only the last one asked is shown.
    @ObservationIgnored private var histories = 0

    /// A thread's earlier messages, from Claude Code's record of it, before
    /// what the panel already shows; nil when the record was not found.
    private func showHistory(_ lines: [ClaudeTranscripts.Line]?) {
        guard let lines else {
            note("Earlier messages are in Claude Code's own record, which was not found here; the conversation goes on from where it stopped.")
            return
        }
        var earlier: [Entry] = []
        for line in lines {
            switch line {
            case .person(let text, let attached):
                earlier.append(.person(id: next(), text: text, attachments: stamped(attached)))
            case .agent(let text): earlier.append(.agent(id: next(), text: text))
            case .tool(let name, let summary):
                let step = AgentActivity.step(name: name, input: name == "Bash" ? ["command": summary] : [:])
                earlier.append(.tool(id: next(), use: "", name: name, summary: ClaudeTranscripts.shortened(summary, folder: folder), result: nil, failed: false, step: step))
            case .question(let questions, let answers):
                earlier.append(.question(id: next(), request: "", questions: questions, outcome: answers.map { .answered($0) } ?? .unanswered))
            case .plan(let plan, let approved):
                earlier.append(.plan(id: next(), request: "", plan: plan, approved: approved))
            }
        }
        entries.insert(contentsOf: earlier, at: 0)
    }

    func rename(_ id: String, _ title: String) {
        let title = ThreadList.title(from: title)
        guard !title.isEmpty else { return }
        saveThreads { $0.rename(id, title) }
    }

    /// Takes a thread out of the project's list; Claude Code's own record
    /// of it stays. The panel shows a new conversation if it was the one
    /// shown.
    func delete(_ id: String) {
        if id == currentID {
            guard !working else {
                song?.refuse("The agent is still working; wait for it, or press Stop, before deleting this conversation")
                return
            }
            endProcess()
            currentID = nil
            entries = []
            attachedPaths = []
            warm()
        }
        saveThreads { $0.remove(id) }
    }

    /// The thread shown.
    var current: ThreadList.Entry? {
        currentID.flatMap { id in threads.first { $0.id == id } }
    }

    // MARK: Messages

    /// Sends what the person typed, with the app's context ahead of it and
    /// what they attached, to the thread shown, starting or resuming its
    /// process as needed. Attachments alone send with a word for them.
    func send() {
        // Return while listening stops it, and while a sound records stops
        // the recording; the next Return sends.
        if listening {
            stopListening()
            return
        }
        if recording {
            stopRecording()
            return
        }
        var text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty {
            guard !attachments.isEmpty, !working else { return }
            text = "Here is what I attached."
        }
        // What the words name with `@` goes with them, each thing once.
        var attached = attachments
        for mention in AgentMentions.mentioned(in: text, among: mentionables) {
            let attachment = mention.attachment
            if attached.contains(where: { ($0.reference != nil && $0.reference == attachment.reference) || ($0.path != nil && $0.path == attachment.path) }) { continue }
            var stamped = attachment
            stamped.id = next()
            attached.append(stamped)
        }
        // A skill chosen in the middle goes first, as Claude Code reads it.
        if let chip, AgentCommands.range(of: chip.name, in: text) != nil {
            text = AgentCommands.message(text, skill: chip.name)
        }
        draft = ""
        chip = nil
        attachments = []
        send(text, attachments: attached)
    }

    func send(_ text: String, attachments attached: [AgentAttachment] = []) {
        guard !working else {
            song?.refuse("The agent is still working; wait for it, or press Stop")
            return
        }
        guard let song, let folder else { return }
        entries.append(.person(id: next(), text: text, attachments: attached))
        for path in attached.compactMap(\.path) { attachedPaths.insert(URL(fileURLWithPath: path).standardizedFileURL.path) }
        working = true
        stopping = false
        // A new conversation takes the ID its warmed process was started under.
        let id = currentID ?? processThread ?? UUID().uuidString.lowercased()
        let isNew = currentID == nil
        currentID = id
        let context = song.agentContext(since: lastTurnRevision)
        let message = AgentAttachments.content(text: AppContext.wrap(context: context, text: text, attachments: attached), attachments: attached)
        Task { [weak self] in
            guard let self else { return }
            if located == nil { located = await locating?.value }
            guard let located else {
                status = .missing
                working = false
                note("Claude Code was not found. Install it, sign in by running `claude` in a terminal, then try again.")
                return
            }
            if isNew {
                saveThreads { $0.note(id, title: ThreadList.title(from: AgentCommands.typed(text))) }
            }
            if process == nil || processThread != id || processFolder != folder {
                endProcess()
                guard start(located, thread: id, folder: folder, resume: !isNew && hasRun(id)) else {
                    working = false
                    return
                }
            }
            process?.send(["type": "user", "message": ["role": "user", "content": message]])
        }
    }

    /// Whether a thread has had a turn, so that its process resumes it
    /// rather than starting it under its ID.
    private func hasRun(_ id: String) -> Bool {
        if let entry = threads.first(where: { $0.id == id }), entry.last > entry.started { return true }
        return ClaudeTranscripts.file(of: id, near: folders) != nil
    }

    /// Starts Claude Code for a thread in the project's folder.
    private func start(_ located: ClaudeCode.Located, thread: String, folder: URL, resume: Bool) -> Bool {
        let workspace = ClaudeCode.workspace(project: folder)
        let under = workspace.map { ClaudeCode.isUnder(folder, workspace: $0) } ?? false
        let daw = Exporter.daw
        let prompt = ClaudeCode.prompt(project: folder, dawOnPath: daw != nil, workspace: workspace,
                                       workspaceText: under ? nil : workspace.map(ClaudeCode.workspaceText))
        let arguments = ClaudeCode.arguments(resume: resume ? thread : nil, sessionID: thread, workspace: workspace, prompt: prompt)
        var environment = self.environment
        var path = located.path
        if let daw { path = daw.deletingLastPathComponent().path + ":" + path }
        environment["PATH"] = path
        do {
            process = try AgentProcess(
                executable: located.executable, arguments: arguments, folder: folder, environment: environment,
                onEvent: { [weak self] event in self?.took(event) },
                onExit: { [weak self] status, said in self?.exited(status: status, said: said) }
            )
        } catch {
            status = .failed(error.localizedDescription)
            note("Claude Code could not be started: \(error.localizedDescription)")
            return false
        }
        processThread = thread
        processFolder = folder
        streamed = []
        handshook = false
        // The handshake the stream-json input expects before its first
        // message, whose answer lists the commands.
        process?.send(["type": "control_request", "request_id": "init", "request": ["subtype": "initialize"]])
        return true
    }

    // MARK: The skills under `/`

    /// The list's rows in order: the filtered sections' commands; none
    /// while a skill is already chosen, since a message runs one.
    var listed: [AgentCommands.Section] {
        oneSkillTaken ? [] : AgentCommands.filter(sections, query: commandQuery ?? "")
    }

    /// Whether the list shows for a second `/` while a skill is chosen.
    var oneSkillTaken: Bool { commandQuery != nil && chip != nil }

    private var listedCommands: [AgentCommand] { listed.flatMap(\.commands) }

    /// Keeps the handshake's list, grouped by the project's and the
    /// workspace's skill folders, and remembers it for the folder.
    private func setCommands(_ commands: [AgentCommand]) {
        self.commands = commands
        guard let folder else { return }
        Self.lastCommands[folder.path] = commands
        let workspace = ClaudeCode.workspace(project: folder).map(AgentCommands.skillNames) ?? []
        sections = AgentCommands.grouped(commands, project: AgentCommands.skillNames(in: folder), workspace: workspace)
    }

    /// The draft changed: a chip whose `/name` the draft no longer has
    /// goes, a skill typed out whole becomes the chip, and the lists
    /// follow.
    private func draftChanged() {
        // Typing while listening stops it, keeping what was typed; what
        // the recognizer still says is dropped.
        if listening, !cancelled, draft != spokenBase + spoken {
            cancelled = true
            transcriber.stop()
        }
        if let chip, AgentCommands.range(of: chip.name, in: draft) == nil { self.chip = nil }
        if chip == nil, let name = AgentCommands.named(in: draft, among: Set(sections.flatMap { $0.commands.map(\.name) })) {
            chip = sections.lazy.flatMap(\.commands).first { $0.name == name }
        }
        commandChanged()
        mentionChanged()
    }

    /// The draft or the caret changed: a `/` the caret is in, at the start
    /// or after a space, with the name typed so far, shows the list; the
    /// chip's own `/name` does not.
    private func commandChanged() {
        var query: String?
        var range: NSRange?
        let ns = draft as NSString
        if !listClosed, let found = AgentCommands.query(in: draft, caret: min(caret, ns.length)),
           found.location != chip.flatMap({ AgentCommands.range(of: $0.name, in: draft) })?.location {
            range = found
            query = ns.substring(with: NSRange(location: found.location + 1, length: found.length - 1))
        }
        commandRange = range
        if query != commandQuery {
            commandQuery = query
            commandSelection = 0
        }
    }

    /// Moves the list's selection; false when no list shows.
    func moveSelection(by step: Int) -> Bool {
        if commandQuery != nil {
            let count = listedCommands.count
            guard count > 0 else { return keepsKeys }
            commandSelection = (commandSelection + step + count) % count
            return true
        }
        guard mentionQuery != nil else { return false }
        let count = listedMentionRows.count
        guard count > 0 else { return true }
        mentionSelection = (mentionSelection + step + count) % count
        return true
    }

    /// Chooses the selected row; false when no list shows.
    func chooseSelected() -> Bool {
        if commandQuery != nil {
            let commands = listedCommands
            guard !commands.isEmpty else { return keepsKeys }
            if commands.indices.contains(commandSelection) { choose(commands[commandSelection]) }
            return true
        }
        guard mentionQuery != nil else { return false }
        let rows = listedMentionRows
        if rows.indices.contains(mentionSelection) { choose(rows[mentionSelection]) }
        return true
    }

    /// Whether an empty list of skills keeps the keys: only while it
    /// waits for the handshake. Once nothing matches, or a skill is
    /// already chosen, Return sends and the arrows move the caret.
    private var keepsKeys: Bool { chip == nil && sections.isEmpty }

    /// Puts the command in the field as a chip in place of `/` and what
    /// was typed after it, a space after it, and asks the field to put the
    /// caret there.
    func choose(_ command: AgentCommand) {
        let range = commandRange ?? AgentCommands.query(in: draft, caret: min(caret, (draft as NSString).length))
            ?? NSRange(location: 0, length: 0)
        let ns = draft as NSString
        // A space already after the place serves as the chip's.
        let spaced = range.upperBound < ns.length && Unicode.Scalar(ns.character(at: range.upperBound)).map { Character($0).isWhitespace } == true
        let insert = "/\(command.name)" + (spaced ? "" : " ")
        let text = ns.replacingCharacters(in: range, with: insert)
        let after = range.location + (insert as NSString).length + (spaced ? 1 : 0)
        chip = command
        commandQuery = nil
        commandRange = nil
        caretRequest = CaretRequest(id: (caretRequest?.id ?? 0) + 1, caret: after)
        caret = after
        draft = text
    }

    /// Closes the list and leaves what was typed; false when no list shows.
    func closeList() -> Bool {
        if commandQuery != nil {
            commandQuery = nil
            commandRange = nil
            listClosed = true
            return true
        }
        guard mentionQuery != nil else { return false }
        mentionQuery = nil
        listClosed = true
        return true
    }

    // MARK: The song's things under `@`

    /// Everything `@` can name now: the song's rows, clips, samples,
    /// sections and markers, the library's references and the project's
    /// files, read once a revision and when the list opens.
    var mentionables: [AgentMention] {
        guard let song else { return [] }
        if let cached = cachedMentions, cached.revision == song.arrangement.revision, cached.folder == folder?.path ?? "" { return cached.list }
        return refreshMentionables()
    }

    @discardableResult
    private func refreshMentionables() -> [AgentMention] {
        guard let song else { return [] }
        let a = song.arrangement
        let list = AgentMentions.candidates(arrangement: a, project: folder, references: AgentMentions.references()) {
            TimelineLayout.position($0, beatsPerBar: a.barBeats, beatUnit: a.beatUnit)
        }
        cachedMentions = (a.revision, folder?.path ?? "", list)
        return list
    }

    /// The names the field draws as chips where the draft has `@name`.
    var mentionNames: Set<String> { Set(mentionables.map(\.name)) }

    /// The list's rows in order: the filtered sections' mentions.
    var listedMentions: [AgentMentions.Section] {
        AgentMentions.filter(AgentMentions.sections(mentionables), query: mentionQuery ?? "")
    }

    private var listedMentionRows: [AgentMention] { listedMentions.flatMap(\.mentions) }

    /// The draft or the caret changed: an `@` the caret is in, with the name
    /// typed so far, shows the list; the skills' list comes first.
    private func mentionChanged() {
        var query: String?
        var range: NSRange?
        if commandQuery == nil, !listClosed, let found = AgentMentions.query(in: draft, caret: caret) {
            range = found
            query = (draft as NSString).substring(with: NSRange(location: found.location + 1, length: found.length - 1))
        }
        mentionRange = range
        guard query != mentionQuery else { return }
        // The list opening reads the project's files again.
        if query != nil, mentionQuery == nil { refreshMentionables() }
        mentionQuery = query
        mentionSelection = 0
    }

    /// Puts `@name` in the draft in place of `@` and what was typed after
    /// it, a space after it, and asks the field to put the caret there.
    func choose(_ mention: AgentMention) {
        guard let range = mentionRange ?? AgentMentions.query(in: draft, caret: caret) else { return }
        let insert = "@\(mention.name) "
        let text = (draft as NSString).replacingCharacters(in: range, with: insert)
        let after = range.location + (insert as NSString).length
        mentionQuery = nil
        mentionRange = nil
        caretRequest = CaretRequest(id: (caretRequest?.id ?? 0) + 1, caret: after)
        caret = after
        draft = text
    }

    // MARK: Speaking

    /// Why the microphone cannot listen, in a line, as last found; nil
    /// when it can, or until the first check answers.
    private(set) var speechTrouble: String?

    /// Finds out again whether the microphone can listen, off the main
    /// thread: as the panel starts, and as the app comes to the front,
    /// after the person may have changed a permission in System Settings.
    func checkSpeech() {
        transcriber.check { [weak self] availability in
            self?.speechTrouble = availability == .ready ? nil : SpeechTranscriber.reason(availability)
        }
    }

    /// The microphone's button: starts listening, or stops it, keeping
    /// the words.
    func toggleListening() {
        if listening { stopListening() } else { startListening() }
    }

    /// Starts listening: the words go on after the draft, and the field
    /// shows them as they come, the uncertain tail in the faint color.
    func startListening() {
        guard !listening else { return }
        // Asked again now: the person may have just allowed it.
        let availability = transcriber.availability
        speechTrouble = availability == .ready ? nil : SpeechTranscriber.reason(availability)
        if let trouble = speechTrouble {
            song?.refuse(trouble)
            return
        }
        // The microphone has one use at a time.
        if recording { stopRecording() }
        var base = draft
        spokenOriginal = base
        if !base.isEmpty, base.last?.isWhitespace == false { base += " " }
        spokenBase = base
        spoken = ""
        spokenBefore = ""
        uncertainRange = nil
        inputLevel = 0
        listening = true
        armPause()
        transcriber.start(
            heard: { [weak self] text, final in self?.heard(text, final: final) },
            level: { [weak self] level in self?.inputLevel = level },
            ended: { [weak self] reason in self?.listeningEnded(reason) }
        )
    }

    /// Stops listening; what was heard stays in the field, the caret at
    /// its end.
    func stopListening() {
        guard listening else { return }
        transcriber.stop()
    }

    /// Escape while listening: stops, and takes the spoken words out.
    /// False when not listening, so that Escape does what it did.
    func cancelListening() -> Bool {
        guard listening else { return false }
        cancelled = true
        spoken = ""
        uncertainRange = nil
        transcriber.stop()
        draft = spokenOriginal
        return true
    }

    private func heard(_ text: String, final: Bool) {
        guard listening, !cancelled else { return }
        spokenBefore = spoken
        spoken = text
        draft = spokenBase + text
        let firm = final ? text.utf16.count : Transcribers.firmLength(previous: spokenBefore, current: text)
        let start = spokenBase.utf16.count + firm
        let length = text.utf16.count - firm
        uncertainRange = length > 0 ? NSRange(location: start, length: length) : nil
        if !final { armPause() }
    }

    private func listeningEnded(_ reason: String?) {
        guard listening else { return }
        listening = false
        cancelled = false
        inputLevel = 0
        uncertainRange = nil
        pauseTimer?.invalidate()
        pauseTimer = nil
        if let reason { song?.refuse(reason) }
    }

    /// A pause of a few seconds stops listening by itself.
    private func armPause() {
        pauseTimer?.invalidate()
        let after = spoken.isEmpty ? pauseAfterNothing : pauseAfterWords
        pauseTimer = Timer.scheduledTimer(withTimeInterval: after, repeats: false) { [weak self] _ in
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.stopListening() } }
        }
    }

    // MARK: Recording a sound

    /// `+` › Record Audio: starts recording a sound for the next message,
    /// or stops and attaches it.
    func toggleRecording() {
        if recording { stopRecording() } else { startRecording() }
    }

    /// Starts recording from the input chosen in Settings › Audio into a
    /// file under the project's `.daw/attachments/`, through the host, so
    /// that a sound recorded while the song plays knows the beat it began
    /// at; listening stops first.
    func startRecording() {
        guard !recording, !recordingEnding, let song, let folder else { return }
        if listening { stopListening() }
        let file = AgentAttachments.recordingFile(project: folder)
        recording = true
        recordingSeconds = 0
        recordingLevel = 0
        song.startCapture(to: file) { [weak self] refusal in
            guard let self, let refusal else { return }
            recording = false
            recordingTimer?.invalidate()
            recordingTimer = nil
            self.song?.refuse(refusal)
        }
        recordingTimer?.invalidate()
        recordingTimer = Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.pollRecording() } }
        }
    }

    /// Reads the sound's seconds and level from the host; an input device
    /// the driver stopped ends the recording with what it gave.
    private func pollRecording() {
        guard recording, !recordingEnding, let song else { return }
        song.captureStatus { [weak self] status in
            guard let self, recording, !recordingEnding, let status else { return }
            recordingSeconds = status.seconds
            recordingLevel = status.level
            if status.deviceStopped {
                self.song?.refuse("\(status.device) stopped; what it gave is attached")
                stopRecording()
            }
        }
    }

    /// Stops the recording: the sound attaches to the next message with the
    /// song's tempo and, when the song was playing, the beat it began at.
    func stopRecording() {
        endRecording(discard: false)
    }

    /// Escape, or the strip's ×, while recording: stops and drops the
    /// sound. False when not recording, so that Escape does what it did.
    @discardableResult
    func cancelRecording() -> Bool {
        guard recording, !recordingEnding else { return false }
        endRecording(discard: true)
        return true
    }

    private func endRecording(discard: Bool) {
        guard recording, !recordingEnding, let song else { return }
        recordingEnding = true
        recordingTimer?.invalidate()
        recordingTimer = nil
        let a = song.arrangement
        song.stopCapture(discard: discard) { [weak self] captured, refusal in
            guard let self else { return }
            recording = false
            recordingEnding = false
            recordingLevel = 0
            if let refusal { self.song?.refuse(refusal) }
            guard let captured else { return }
            let sound = AgentAttachments.make(recorded: URL(fileURLWithPath: captured.file), tempo: captured.tempo,
                                              atBeat: captured.atBeat, peakDbfs: captured.peakDbfs) {
                TimelineLayout.position($0, beatsPerBar: a.barBeats, beatUnit: a.beatUnit)
            }
            attach(sound)
        }
    }

    // MARK: What goes with the next message

    /// Gives attachments their IDs, and remembers their paths as the
    /// conversation's.
    private func stamped(_ list: [AgentAttachment]) -> [AgentAttachment] {
        list.map { attachment in
            var stamped = attachment
            stamped.id = next()
            if let path = attachment.path { attachedPaths.insert(URL(fileURLWithPath: path).standardizedFileURL.path) }
            return stamped
        }
    }

    /// Adds one attachment for the next message; a file already attached
    /// is not added twice, and images stop at ten.
    func attach(_ attachment: AgentAttachment) {
        if let path = attachment.path, attachments.contains(where: { $0.path == path }) { return }
        if attachment.kind == .image, attachments.filter({ $0.kind == .image }).count >= AgentAttachments.mostImages {
            song?.refuse("Ten images go with one message at the most")
            return
        }
        var stamped = attachment
        stamped.id = next()
        attachments.append(stamped)
    }

    /// Attaches a file from the Finder or the browser.
    func attach(file url: URL, sample: SampleInfo? = nil) {
        attach(AgentAttachments.make(file: url, sample: sample))
    }

    func attach(files urls: [URL]) {
        for url in urls { attach(file: url) }
    }

    /// Attaches an image with no file, as one pasted, written under the
    /// project's `.daw/attachments/`.
    func attach(image: NSImage) {
        guard let folder else { return }
        guard let attachment = AgentAttachments.make(image: image, project: folder) else {
            song?.refuse("The image could not be read")
            return
        }
        attach(attachment)
    }

    /// Whether clips are selected in the window to attach.
    var canAttachClips: Bool { song?.selectedClips.isEmpty == false }

    /// Attaches the clips selected in the window, each by its reference.
    func attachSelectedClips() {
        guard let song else { return }
        let a = song.arrangement
        let clips = song.placedClips().filter { song.selectedClips.contains($0.key) }.sorted { ($0.track, $0.at) < ($1.track, $1.at) }
        guard !clips.isEmpty else {
            song.refuse("Select a clip on the timeline first")
            return
        }
        for clip in clips {
            let attachment = AgentAttachments.make(clip: clip, track: a.tracks.indices.contains(clip.track) ? a.tracks[clip.track] : nil) {
                TimelineLayout.position($0, beatsPerBar: a.barBeats, beatUnit: a.beatUnit)
            }
            if attachments.contains(where: { $0.reference == attachment.reference }) { continue }
            attach(attachment)
        }
    }

    /// What was dropped or pasted: files by their URLs, else an image, else
    /// a sample's path from the browser; true when something was taken.
    @discardableResult
    func attach(pasteboard board: NSPasteboard) -> Bool {
        if let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty {
            attach(files: urls)
            return true
        }
        if board.canReadObject(forClasses: [NSImage.self], options: nil), let image = NSImage(pasteboard: board) {
            attach(image: image)
            return true
        }
        return false
    }

    func removeAttachment(_ id: Int) {
        attachments.removeAll { $0.id == id }
    }

    private func endProcess() {
        process?.end()
        process = nil
        processThread = nil
        processFolder = nil
        for (request, _) in pending { decided(request, allowed: false) }
    }

    /// Interrupts the turn.
    func stop() {
        guard working, let process else { return }
        stopping = true
        process.send(["type": "control_request", "request_id": "stop-\(next())", "request": ["subtype": "interrupt"]])
    }

    /// The tools that ask the person something, drawn as their own cards
    /// rather than as tools: questions with choices and a plan to approve.
    static let asksThePerson: Set<String> = ["AskUserQuestion", "ExitPlanMode"]

    /// Answers a request the agent made: allows or refuses a tool, approves
    /// a plan or keeps planning, or leaves questions unanswered.
    func answer(_ request: String, allow: Bool) {
        guard pending[request] != nil else { return }
        decided(request, allowed: allow)
    }

    /// Answers the agent's questions with the person's choices, keyed by
    /// each question's words, as the tool takes them in its input.
    func answer(_ request: String, answers: [String: String]) {
        guard var input = pending[request],
              let i = entries.lastIndex(where: { $0.request == request }),
              case .question(let id, _, let questions, .waiting) = entries[i] else { return }
        input["answers"] = answers
        respond(request, ["behavior": "allow", "updatedInput": input])
        entries[i] = .question(id: id, request: request, questions: questions, outcome: .answered(answers))
    }

    /// What a refusal tells the agent, by what it refused.
    static let refused = "The person refused this in the app's panel."
    static let unanswered = "The person did not answer the question in the app's panel."
    static let keepPlanning = "The person did not approve the plan in the app's panel and wants to keep planning; ask what to change."

    private func decided(_ request: String, allowed: Bool) {
        let input = pending[request] ?? [:]
        let i = entries.lastIndex(where: { $0.request == request })
        switch i.map({ entries[$0] }) {
        case .question(let id, _, let questions, _)?:
            // Questions are answered with `answer(_:answers:)`; this leaves them.
            respond(request, ["behavior": "deny", "message": Self.unanswered])
            entries[i!] = .question(id: id, request: request, questions: questions, outcome: .unanswered)
        case .plan(let id, _, let plan, _)?:
            respond(request, allowed ? ["behavior": "allow", "updatedInput": input] : ["behavior": "deny", "message": Self.keepPlanning])
            entries[i!] = .plan(id: id, request: request, plan: plan, approved: allowed)
        case .approval(let id, _, let summary, _)?:
            respond(request, allowed ? ["behavior": "allow", "updatedInput": input] : ["behavior": "deny", "message": Self.refused])
            entries[i!] = .approval(id: id, request: request, summary: summary, allowed: allowed)
        default:
            respond(request, allowed ? ["behavior": "allow", "updatedInput": input] : ["behavior": "deny", "message": Self.refused])
        }
    }

    private func respond(_ request: String, _ response: [String: Any]) {
        pending.removeValue(forKey: request)
        process?.send(["type": "control_response", "response": ["subtype": "success", "request_id": request, "response": response]])
    }

    // MARK: What the process says

    private func took(_ event: [String: Any]) {
        switch event["type"] as? String {
        case "stream_event":
            guard let inner = event["event"] as? [String: Any] else { return }
            let message = event["api_message_id"] as? String
            switch inner["type"] as? String {
            case "content_block_start":
                if (inner["content_block"] as? [String: Any])?["type"] as? String == "text" {
                    let id = next()
                    entries.append(.agent(id: id, text: ""))
                    streaming = entries.count - 1
                    streamingID = id
                    if let message { streamed.insert(message) }
                }
            case "content_block_delta":
                if let delta = inner["delta"] as? [String: Any], delta["type"] as? String == "text_delta",
                   let text = delta["text"] as? String, let i = streaming, case .agent(let id, let had) = entries[i] {
                    entries[i] = .agent(id: id, text: had + text)
                }
            case "content_block_stop":
                streaming = nil
                streamingID = nil
            default:
                break
            }
        case "assistant":
            guard let message = event["message"] as? [String: Any], let blocks = message["content"] as? [[String: Any]] else { return }
            let id = message["id"] as? String
            for block in blocks {
                switch block["type"] as? String {
                case "text":
                    // Streamed already, unless the stream gave nothing.
                    if let id, streamed.contains(id) { continue }
                    if let text = block["text"] as? String, !text.isEmpty { entries.append(.agent(id: next(), text: text)) }
                case "tool_use":
                    // Questions and plans are drawn from their request.
                    guard let name = block["name"] as? String, !Self.asksThePerson.contains(name) else { continue }
                    let input = block["input"] as? [String: Any] ?? [:]
                    let use = block["id"] as? String ?? ""
                    entries.append(.tool(id: next(), use: use, name: name, summary: ClaudeTranscripts.shortened(ClaudeTranscripts.toolSummary(name: name, input: input), folder: folder), result: nil, failed: false, step: AgentActivity.step(name: name, input: input)))
                default:
                    break
                }
            }
        case "user":
            guard let message = event["message"] as? [String: Any], let blocks = message["content"] as? [[String: Any]] else { return }
            for block in blocks where block["type"] as? String == "tool_result" {
                guard let use = block["tool_use_id"] as? String else { continue }
                let text: String
                if let string = block["content"] as? String {
                    text = string
                } else if let parts = block["content"] as? [[String: Any]] {
                    text = parts.compactMap { $0["text"] as? String }.joined(separator: "\n")
                } else {
                    text = ""
                }
                let failed = block["is_error"] as? Bool ?? false
                if let i = entries.lastIndex(where: { if case .tool(_, use, _, _, _, _, _) = $0 { true } else { false } }),
                   case .tool(let id, _, let name, let summary, _, _, let step) = entries[i] {
                    entries[i] = .tool(id: id, use: use, name: name, summary: summary, result: text, failed: failed, step: step)
                }
            }
        case "control_response":
            // The handshake's answer: the commands the engine runs by name.
            guard let response = event["response"] as? [String: Any], response["request_id"] as? String == "init" else { return }
            handshook = true
            if let inner = response["response"] as? [String: Any], let list = inner["commands"] as? [[String: Any]] {
                setCommands(list.compactMap(AgentCommand.init))
            }
        case "control_request":
            guard let request = event["request"] as? [String: Any], let id = event["request_id"] as? String else { return }
            if request["subtype"] as? String == "can_use_tool", let tool = request["tool_name"] as? String, let folder {
                let input = request["input"] as? [String: Any] ?? [:]
                pending[id] = input
                let questions = tool == "AskUserQuestion" ? AgentQuestion.list(from: input) : []
                if !questions.isEmpty {
                    entries.append(.question(id: next(), request: id, questions: questions, outcome: .waiting))
                    NSSound.beep()
                } else if tool == "ExitPlanMode" {
                    entries.append(.plan(id: next(), request: id, plan: input["plan"] as? String ?? "", approved: nil))
                    NSSound.beep()
                } else {
                    switch Approval.decide(tool: tool, input: input, project: folder, attached: attachedPaths) {
                    case .allow:
                        decided(id, allowed: true)
                    case .ask(let summary):
                        entries.append(.approval(id: next(), request: id, summary: summary, allowed: nil))
                        NSSound.beep()
                    }
                }
            } else {
                // Said in the conversation, never dropped silently.
                let what = (request["subtype"] as? String) ?? "something"
                process?.send(["type": "control_response", "response": ["subtype": "error", "request_id": id, "error": "The AAW panel does not answer this request."]])
                note("The agent asked the panel for \(what), which the panel does not answer; it was told so.")
            }
        case "result":
            working = false
            streaming = nil
            streamingID = nil
            // A request still waiting at the turn's end, after a stop, is refused.
            for (request, _) in pending { decided(request, allowed: false) }
            if let song { lastTurnRevision = song.arrangement.revision }
            if let id = currentID { saveThreads { $0.note(id, title: "") } }
            if event["is_error"] as? Bool == true {
                let said = (event["result"] as? String) ?? (event["subtype"] as? String) ?? "error"
                if stopping {
                    note("Stopped.")
                } else if Self.isSignedOut(said) {
                    status = .signedOut(said)
                    note("Claude Code is signed out: run `claude` in a terminal and sign in, then try again.")
                } else {
                    note("The agent stopped: \(said)")
                }
            }
            stopping = false
        default:
            break
        }
    }

    /// The process ended: by itself after its input closed, or with a
    /// reason, such as being signed out.
    private func exited(status: Int32, said: String) {
        guard process != nil else { return }
        process = nil
        processThread = nil
        processFolder = nil
        let reason = said.trimmingCharacters(in: .whitespacesAndNewlines)
        if status != 0 {
            if Self.isSignedOut(reason) {
                self.status = .signedOut(reason)
                note("Claude Code is signed out: run `claude` in a terminal and sign in, then try again.")
            } else if working || !reason.isEmpty {
                self.status = .failed(reason)
                note("Claude Code ended (status \(status))\(reason.isEmpty ? "." : ": \(reason.suffix(400))")")
            }
        }
        if working {
            working = false
            streaming = nil
            streamingID = nil
            if let song { lastTurnRevision = song.arrangement.revision }
        }
        for (request, _) in pending { decided(request, allowed: false) }
    }

    /// Whether what Claude Code said means it has no login.
    static func isSignedOut(_ text: String) -> Bool {
        let lower = text.lowercased()
        return lower.contains("not logged in") || lower.contains("/login") || lower.contains("invalid api key")
            || lower.contains("please log in") || lower.contains("authentication_error")
    }

    private func note(_ text: String) {
        entries.append(.note(id: next(), text: text))
    }

    // MARK: The project

    /// The project was saved under another name: the process goes on in the
    /// new folder at the next message, and the thread list is read there.
    func projectMoved(from old: URL) {
        guard let folder else { return }
        folders.insert(folder, at: 0)
        if !working {
            endProcess()
            warm()
        }
        refreshThreads()
    }

    /// The window is closing: a sound still recording is dropped, since
    /// nothing would attach it.
    func close() {
        stopListening()
        cancelRecording()
        endProcess()
        locating?.cancel()
    }
}

extension SongModel {
    /// What goes ahead of the person's message: the transport, the selection
    /// and what the person changed in the window since the agent's last turn.
    func agentContext(since revision: UInt64) -> String {
        let a = arrangement
        func bar(_ beat: Double) -> String {
            TimelineLayout.position(beat, beatsPerBar: a.barBeats, beatUnit: a.beatUnit)
        }
        var lines: [String] = []
        var transport = "Start position \(bar(self.transport.cue))"
        if let loop = self.transport.loopRegion {
            transport += "; loop from \(bar(loop.start)) to \(bar(loop.start + loop.length))"
        } else {
            transport += "; no loop"
        }
        transport += self.transport.playing ? "; playing." : "; stopped."
        lines.append(transport)
        var selected: [String] = []
        for clip in placedClips() where selectedClips.contains(clip.key) {
            let track = a.tracks.indices.contains(clip.track) ? SongModel.called(a.tracks[clip.track].id, a.tracks[clip.track].name) : "?"
            if let audio = clip.audio { selected.append("audio clip \(audio.sample) on \(track) at \(bar(clip.at))") }
            if let notes = clip.notes { selected.append("note clip \(notes.id) on \(track) at \(bar(clip.at))") }
        }
        switch selectedRow {
        case .track(let key): if let t = a.tracks.first(where: { $0.key == key }) { selected.append("track \(SongModel.called(t.id, t.name))") }
        case .group(let key): if let g = a.groups.first(where: { $0.key == key }) { selected.append("group \(SongModel.called(g.id, g.name))") }
        case .bus(let key): if let r = a.returns.first(where: { $0.key == key }) { selected.append("return \(SongModel.called(r.id, r.name))") }
        case .master: selected.append("the master")
        case nil: break
        }
        if let marker = selectedMarker, let m = a.markers.first(where: { $0.key == marker }) {
            selected.append("marker \(m.id) at \(bar(m.at))\(m.text.isEmpty ? "" : " (\(m.text))")")
        }
        if !selectedNotes.isEmpty { selected.append("\(selectedNotes.count) note\(selectedNotes.count == 1 ? "" : "s") in the piano roll") }
        lines.append(selected.isEmpty ? "Nothing is selected." : "Selected: " + selected.joined(separator: "; ") + ".")
        let changes = activity.filter { $0.revision > revision && $0.origin != .agent }.reversed()
        if !changes.isEmpty {
            let shown = changes.prefix(12).map { "- \($0.label) (\($0.origin == .user ? "in the window" : "in the file"))" }
            var text = "Since your last turn the person changed:\n" + shown.joined(separator: "\n")
            if changes.count > 12 { text += "\n- and \(changes.count - 12) more" }
            lines.append(text)
        }
        return lines.joined(separator: "\n")
    }
}
