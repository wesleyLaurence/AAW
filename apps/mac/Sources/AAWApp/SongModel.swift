import AAWCore
import AppKit
import Observation
import QuartzCore

/// A row of the arrangement: a track, a group, a return or the master.
enum RowID: Hashable {
    case track(UInt64)
    case group(UInt64)
    case bus(UInt64)
    case master

    /// The row as the host's edits name it.
    var row: Row {
        switch self {
        case .track(let key): .track(key: key)
        case .group(let key): .group(key: key)
        case .bus(let key): .return(key: key)
        case .master: .master
        }
    }

    /// A track or a group as a header dragged among them names it.
    var dropRow: RowDrop.Row? {
        switch self {
        case .track(let key): .track(key)
        case .group(let key): .group(key)
        case .bus, .master: nil
        }
    }

    /// Whether the row has a track's header: a volume bar, solo and sends.
    var strip: Bool {
        switch self {
        case .track, .group: true
        case .bus, .master: false
        }
    }

    /// The row's handle; the master has none.
    var key: UInt64? {
        switch self {
        case .track(let key), .group(let key), .bus(let key): key
        case .master: nil
        }
    }
}

/// The channel whose devices the detail panel shows.
/// What an effect dragged out of the device panel does where it is let go.
enum EffectLanding: Equatable {
    case move
    case copy
}

struct DeviceChain {
    var row: RowID
    var name: String
    var effects: [EffectView]
    /// The track, for a MIDI track's instrument.
    var track: TrackView? = nil
    /// The song's effect types, for adding one.
    static let kinds = browserEffects()
    /// An effect dragged out of the device panel by its title, to be moved
    /// in its chain where it lands, or copied there with Option; the data is
    /// its key.
    static let effectType = "org.aaw.effect"

    /// Where an effect at `from` in a chain goes when it is let go in the
    /// gap `strip`, which sits before the effect of that index and after
    /// the last; nil for the gaps on either side of the effect, where it
    /// would land where it is.
    static func moveTarget(from: Int, strip: Int) -> Int? {
        if strip == from || strip == from + 1 { return nil }
        return strip < from ? strip : strip - 1
    }

    /// The effect with `key` in a chain, a rack's effects searched too.
    static func find(_ key: UInt64, in effects: [EffectView]) -> EffectView? {
        for effect in effects {
            if effect.key == key { return effect }
            if let inner = effect.effects.first(where: { $0.key == key }) { return inner }
        }
        return nil
    }

    /// Where an effect is in a chain: the rack it is in, if any, and its
    /// place in that list; nil when the chain does not have it.
    static func place(of key: UInt64, in effects: [EffectView]) -> (rack: UInt64?, index: Int)? {
        for (i, effect) in effects.enumerated() {
            if effect.key == key { return (nil, i) }
            if let j = effect.effects.firstIndex(where: { $0.key == key }) { return (effect.key, j) }
        }
        return nil
    }

    /// Whether an effect dragged from one list of a row's chain can be let
    /// go on a strip of another list of it: into a rack (`rack` the rack's
    /// key) or out to the chain (nil). A rack goes into no rack, and a
    /// strip of the list the effect is in is a move within it, not this.
    static func crosses(_ key: UInt64, in effects: [EffectView], to rack: UInt64?) -> Bool {
        guard let place = place(of: key, in: effects), place.rack != rack else { return false }
        return rack == nil || find(key, in: effects)?.kind != "rack"
    }
}

/// What the detail panel shows: a row's devices, or the clip last selected,
/// which is an audio clip's settings or a note clip's notes.
enum Detail {
    case devices, clip
}

/// Which editor a Grid menu command is for: the one that has the keys. The
/// timeline and the piano roll each have a grid of their own.
enum GridPlace {
    case timeline, notes
}

/// A step the Grid menu takes: ⌘1, ⌘2 and ⌘3.
enum GridStep {
    case finer, coarser, triplets
}

/// A clip on the timeline, an audio clip or a note clip, with the place of
/// its track among the tracks and the beats it covers. An audio clip's end
/// is where its sound ends.
struct PlacedClip {
    var track: Int
    var key: UInt64
    var at: Double
    var end: Double
    var audio: AudioClipView?
    var notes: NoteClipView?

    /// False when the clip is deactivated and plays nothing.
    var active: Bool { audio?.active ?? notes?.active ?? true }
}

/// The note clip the detail panel edits, with its track.
struct NoteContext: Equatable {
    var clip: NoteClipView
    var track: TrackView
}

/// A span of beats selected across rows: dragged in the clear of the
/// timeline over tracks and groups, or in the ruler over every track. A
/// group stands for itself and every track under it.
struct TimeSelection: Equatable {
    var start: Double
    var length: Double
    /// The tracks and groups it covers, top to bottom; none for every track.
    var rows: [RowID]

    var end: Double { start + length }
}

/// What Copy took, for Paste: clips, as the host wrote them down, and the
/// beats they covered; or notes, with the clip they came from.
enum Clipboard {
    case clips(copied: String, span: Double)
    /// A time selection as the host wrote it down: its clips cut to it, its
    /// empty beats and its lanes; the tracks it covered in their order, or
    /// none for every track.
    case range(copied: String, length: Double, tracks: [UInt64])
    case notes([NoteCopy], from: UInt64)
    /// An effect, as the host wrote it down, with its kind for the menus.
    case effect(copied: String, kind: String)
}

/// Where Copy, Cut and Paste act: on the timeline's clips or the piano
/// roll's notes, by which has the keys.
public enum EditPlace {
    case clips, notes
}

/// The audio clip the detail panel shows, with its track and its file.
struct AudioContext: Equatable {
    var clip: AudioClipView
    var track: TrackView
    var file: FileView?
}

/// A song open in the app. It shows what the session host reports and sends
/// the person's edits and the transport's commands; the song and every rule
/// about it live in the host, which the agent's `daw` commands reach as well.
@MainActor
@Observable
public final class SongModel {
    /// The song file, which changes when the project is saved under a name.
    public private(set) var url: URL
    /// Whether the project has no name yet: it is in the app's data folder
    /// until Save As… gives it a name and a place.
    public private(set) var untitled: Bool
    /// The paths the project had before it was saved under another name, at
    /// which `daw` commands still reach it.
    private(set) var formerURLs: [URL] = []
    /// The project's ID, from the `.aaw` beside the song, which the host
    /// writes when a project lacks one; nil only when the folder cannot be
    /// written. A move keeps it and a copy gets its own.
    public private(set) var projectID: String?
    public private(set) var arrangement: Arrangement
    public private(set) var transport = TransportView(metronome: false, playing: false, cue: 0, loopRegion: nil, recording: false, armed: [])
    /// Recent changes, newest first.
    public private(set) var activity: [ChangeInfo] = []
    /// Why song.yaml does not load after an edit outside the host.
    public private(set) var invalid: String?
    public private(set) var warnings: [String] = []
    /// A command the host refused.
    public private(set) var refusal: String?
    /// What undo and redo would do, and whose change each is.
    public private(set) var undoStep: HistoryStep?
    public private(set) var redoStep: HistoryStep?
    /// The selected clips, or else the selected row or automation points.
    private(set) var selectedClips: Set<UInt64> = []
    private(set) var selectedRow: RowID?
    /// Tracks and groups selected beside the selected row with Shift, for
    /// Group Tracks over several rows. Cleared with the next selection.
    private(set) var selectedRows: Set<RowID> = []
    private(set) var selectedPoints: Set<UInt64> = []
    /// A span of beats across rows, with the clips wholly inside it
    /// selected as well: what Delete, Copy, Cut and Duplicate act on.
    private(set) var timeSelection: TimeSelection?
    /// The selected marker, clicked in the ruler, in place of the clips,
    /// rows and points: what Delete and Rename act on.
    private(set) var selectedMarker: UInt64?
    /// The row whose devices the detail panel shows: the last one selected.
    private(set) var deviceRow: RowID?
    /// The selected effect of that row, clicked by its title in the device
    /// panel: what Copy, Duplicate and Delete act on while the devices show.
    private(set) var selectedEffect: UInt64?
    /// The first key each Drum Rack's grid shows, by its track, once moved
    /// from where it opens; the app's own, not the song's.
    var drumBanks: [UInt64: Int] = [:]
    /// The pad selected in each Drum Rack, by its track: a key, or a pad
    /// that no key plays.
    var drumSelection: [UInt64: DrumSelection] = [:]
    /// The tracks whose Drum Rack's clips the piano roll shows unfolded,
    /// every key, rather than only the pads' keys.
    var unfoldedDrums: Set<UInt64> = []
    /// The height of each row the person dragged, kept with the project
    /// outside the song.
    @ObservationIgnored private(set) var rowHeights: RowHeights
    /// The Drum Rack pad last clicked, while nothing else has been selected
    /// since: what Delete takes off.
    private(set) var drumPadInHand: (track: UInt64, pad: String)?
    /// The effect last dragged by its title, of a chain or of a Synth's
    /// patch, set as the drag starts: the chain, the timeline and a Synth's
    /// strips read it to say where the effect would go, since the drag's
    /// own data is not readable until it is let go. It stays set after the
    /// drag, and is read only while a drag of an effect's type is over them.
    var draggedEffect: UInt64?
    /// The effects whose panels are folded to a strip in the device panel,
    /// by key: the window's, not the song's.
    var foldedEffects: Set<UInt64> = []
    /// What each device of the person's own is doing, by the effect's
    /// handle, as the host last said: its cache made and playing, its code
    /// running, waiting its turn, failed, not installed, or off.
    private(set) var deviceStates: [UInt64: DeviceStatusView] = [:]
    /// What the host is doing with each track's instrument of the person's
    /// own, by its reference, `tracks.T.instrument`.
    private(set) var instrumentStates: [String: DeviceStatusView] = [:]
    /// The plugins installed for this project, the project's own and the
    /// workspace's, by slug: what the browser lists under Plugins and what a
    /// dropped slug is checked against.
    private(set) var plugins: [DeviceInfo] = []
    /// What the detail panel shows: devices after a row is selected, and the
    /// clip after a clip is.
    var detail = Detail.devices
    /// The clip the detail panel shows: the last one selected.
    private(set) var detailClip: UInt64?
    /// The selected notes of the note clip the detail panel shows.
    private(set) var selectedNotes: Set<UInt64> = []
    /// The warp marker selected in the clip panel's editor: its clip, and
    /// its place among the clip's markers in order.
    var selectedWarpMarker: (clip: UInt64, index: Int)?
    /// The steps the piano roll draws, adds and moves notes on, in beats as
    /// the song writes them.
    var noteGrid = "1/4"
    /// The timeline's grid, chosen in the Grid menu, in beats as the song
    /// writes them; nil follows the zoom.
    var timelineGrid: String? {
        didSet { if timelineGrid != oldValue { onGrid?() } }
    }
    /// The grid the timeline's zoom allows just now, in beats, which the
    /// arrangement reports: what the timeline has while it follows the zoom.
    var zoomGrid: Double = 1
    /// Whether clicks and drags land on the grid. With it off they land
    /// anywhere, and ⌘ snaps instead of freeing.
    var snapsToGrid = true
    /// Whether the piano roll plays a note as it is drawn, clicked or moved
    /// to another pitch, and as its key is pressed.
    var notePreview = true
    /// Where in the note clip being edited notes are pasted: the beat of the
    /// clip last clicked in the clear in the piano roll.
    @ObservationIgnored var noteInsert: Double?
    /// What Copy took.
    @ObservationIgnored private(set) var clipboard: Clipboard?
    /// The track whose lane was last clicked, where clips are pasted.
    @ObservationIgnored var cueTrack: UInt64?
    /// The analyzers' windows, by the effect each shows.
    @ObservationIgnored private var analyzerWindows: [UInt64: AnalyzerWindowController] = [:]
    /// The last reading of each analyzer and the frame it was taken for, so
    /// that the strip and the window share one reading a frame.
    @ObservationIgnored private var analysisCache: [UInt64: (frame: CFTimeInterval, reading: Analysis)] = [:]
    /// How long each reading from the host took, the last few hundred, as
    /// `draws`, for `--measure`.
    @ObservationIgnored private(set) var analysisReadTimes = DrawTimes()
    /// True for a moment after each change by the agent.
    public private(set) var agentWorking = false
    /// True for a moment after the tempo, title or time signature changed.
    public private(set) var sessionChanged = false
    /// The host shut down, as after `daw close`.
    public private(set) var closed = false
    /// The name of the file File › Export Audio… is writing, while it runs.
    public private(set) var exporting: String?
    /// What the last export made, or why it wrote nothing, until dismissed.
    private(set) var exportOutcome: ExportOutcome?
    /// The position the transport bar shows.
    public var position: Double = 0
    /// Whether the activity panel shows, under the agent panel or in its
    /// place: Window › Activity, hidden when a project opens.
    public var showsActivity = false
    /// Whether every row's automation lanes are shown, as A sets it. The
    /// window's, not the song's.
    public private(set) var showsAutomation = false
    public var showsDetail = true
    public var showsBrowser = false
    /// Whether the agent panel shows, kept between projects.
    public var showsAgent: Bool = UserDefaults.standard.object(forKey: "agent.shown") == nil || UserDefaults.standard.bool(forKey: "agent.shown") {
        didSet {
            guard showsAgent != oldValue else { return }
            UserDefaults.standard.set(showsAgent, forKey: "agent.shown")
            // Shown, the panel starts its conversation's process, so that
            // the skills are listed before the first message.
            if showsAgent { agent.warm() }
        }
    }
    /// The conversation with the agent in this project's window.
    let agent = AgentPanel()
    /// The width of the column at the right, the agent panel and the
    /// activity panel, which the person drags at its left edge: between
    /// `sideWidths`, and kept between projects.
    public var sideWidth: CGFloat = SongModel.sideWidth(UserDefaults.standard.object(forKey: "side.width") as? Double) {
        didSet {
            let held = Self.sideWidth(Double(sideWidth))
            if held != sideWidth { sideWidth = held }
            if sideWidth != oldValue { UserDefaults.standard.set(Double(sideWidth), forKey: "side.width") }
        }
    }

    /// How narrow and how wide the column at the right can be dragged; its
    /// width until it is dragged is `defaultSideWidth`.
    public static let sideWidths: ClosedRange<CGFloat> = 280...640
    public static let defaultSideWidth: CGFloat = 320

    /// A width held to the range, or the default for none.
    public static func sideWidth(_ wanted: Double?) -> CGFloat {
        guard let wanted else { return defaultSideWidth }
        return min(max(CGFloat(wanted), sideWidths.lowerBound), sideWidths.upperBound)
    }
    /// The detail panel's height, which the person drags at its top edge:
    /// `leastDetailHeight` at the least, and kept between projects.
    public var detailHeight: CGFloat = max(SongModel.leastDetailHeight, CGFloat(UserDefaults.standard.double(forKey: "detail.height"))) {
        didSet {
            if detailHeight != oldValue { UserDefaults.standard.set(Double(detailHeight), forKey: "detail.height") }
        }
    }

    /// The detail panel's least height, and its height until it is dragged.
    public static let leastDetailHeight: CGFloat = 214
    /// The sample library, for the browser.
    let browser: Browser
    /// The browser's Generate tab: sounds and songs asked of ElevenLabs.
    let generator = Generator(daw: Exporter.daw)

    /// Called with each new revision, for the arrangement view to animate.
    @ObservationIgnored var onUpdate: ((Update) -> Void)?
    @ObservationIgnored var onTransport: (() -> Void)?
    /// The stop button was pressed: the timeline scrolls to the beginning.
    @ObservationIgnored var onBeginning: (() -> Void)?
    @ObservationIgnored var onClosed: (() -> Void)?
    @ObservationIgnored var onZoom: ((Zoom) -> Void)?
    /// Called when the host refuses an edit, for the view to put back what it
    /// showed ahead of the host.
    @ObservationIgnored var onRefusal: (() -> Void)?
    @ObservationIgnored var onSelection: (() -> Void)?
    /// Asks the view to let the person type a row's name.
    @ObservationIgnored var onRename: ((RowID) -> Void)?
    /// Asks the view to let the person type what a marker says.
    @ObservationIgnored var onMarkerText: ((UInt64) -> Void)?
    /// Called when the automation lanes were shown or hidden, for the
    /// arrangement to lay its rows out again.
    @ObservationIgnored var onAutomation: (() -> Void)?
    /// Gives the keys back to the arrangement, after a value was typed.
    @ObservationIgnored var onFocus: (() -> Void)?
    /// Called when the timeline's grid was chosen, for the arrangement to draw it.
    @ObservationIgnored var onGrid: (() -> Void)?
    /// Called when the project was saved under another name, with the song
    /// file's path before.
    @ObservationIgnored var onMoved: ((URL) -> Void)?
    /// Called when waveforms arrive, for the arrangement to draw audio clips'
    /// files with them.
    @ObservationIgnored var onWaveforms: (() -> Void)?
    /// The same, for the clip panel's warp editor.
    @ObservationIgnored var onClipWaveforms: (() -> Void)?
    /// Asks the arrangement to draw so many frames of scrolling and zooming
    /// and say how long each took.
    @ObservationIgnored var onMeasure: ((Int, @escaping @MainActor (DrawTimes) -> Void) -> Void)?

    @ObservationIgnored private let song: Song
    /// Commands go to the host in order, off the main thread: the host may be
    /// busy compiling the song.
    @ObservationIgnored private let commands = DispatchQueue(label: "aaw.commands")
    /// The last loop, to turn it back on.
    @ObservationIgnored private var lastLoop: LoopRegion?
    @ObservationIgnored private var agentTimer: Task<Void, Never>?
    @ObservationIgnored private var sessionTimer: Task<Void, Never>?
    @ObservationIgnored private var refusalTimer: Task<Void, Never>?
    /// A drag's latest edit, waiting for its turn to be sent.
    @ObservationIgnored private var dragNext: (edit: Edit, gesture: String)?
    @ObservationIgnored private var dragSending = false
    @ObservationIgnored private var dragSent: CFTimeInterval = 0
    @ObservationIgnored private var dragTimer: Task<Void, Never>?
    @ObservationIgnored private var gestures = 0
    @ObservationIgnored private var waveforms = WaveformStore()
    /// When the revision shown arrived, to time its waveforms from.
    @ObservationIgnored private var revisionShown = CACurrentMediaTime()
    /// How long the waveforms took, in milliseconds: after the song opened,
    /// and after the last change of some track's audio.
    @ObservationIgnored private(set) var waveformDelay: (open: Double?, change: Double?)
    /// Samples are copied into the project off the main thread, and off the
    /// queue of commands: a copy takes a moment, and a fader must not wait.
    @ObservationIgnored private let imports = DispatchQueue(label: "aaw.imports")
    /// An export runs `daw export` as a process, off the main thread and off
    /// the commands: a render takes a while, and the window stays usable.
    @ObservationIgnored private let exports = DispatchQueue(label: "aaw.exports")

    /// A drag sends the host at most this many edits a second.
    static let dragRate = 30.0

    static let activityLimit = 200

    /// Opens the song and becomes its host. Throws when the song does not
    /// load or another host has it open.
    public convenience init(url: URL) throws {
        self.init(opened: try Self.open(url: url, audio: AudioPreferences.shared.settings))
    }

    /// Takes a song `open` opened.
    init(opened: OpenedSong) {
        song = opened.song
        url = opened.url
        untitled = opened.untitled
        projectID = opened.projectID
        browser = Browser(library: opened.library)
        arrangement = opened.arrangement
        rowHeights = RowHeights(project: opened.url.deletingLastPathComponent())
        rowHeights.follow(Self.rowPaths(of: opened.arrangement))
        deviceRow = arrangement.tracks.first.map { .track($0.key) }
        opened.relay.attach(self)
        agent.song = self
        agent.start()
    }

    /// Opens the song off the main thread, as the app does, and gives what
    /// `open(url:audio:)` gave on it.
    static func open(url: URL, then: @escaping @MainActor (Result<OpenedSong, Error>) -> Void) {
        let audio = AudioPreferences.shared.settings
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try open(url: url, audio: audio) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { then(result) }
            }
        }
    }

    /// Opens the song as its host, and reads what the window first shows:
    /// a while for a large song, which loads its samples, so the app calls
    /// it off the main thread. Throws when the song does not load or another
    /// host has it open.
    nonisolated static func open(url: URL, audio: AudioSettings) throws -> OpenedSong {
        let relay = Relay()
        let song = try Song.open(path: url.path, observer: relay, audio: audio)
        return OpenedSong(song: song, url: url, arrangement: song.arrangement(), untitled: song.isUntitled(),
                          projectID: projectId(song: url.path), library: libraryPath(song: url.path), relay: relay)
    }

    // MARK: What the host reports

    fileprivate func apply(_ update: Update) {
        let was = arrangement
        arrangement = update.arrangement
        if rowHeights.follow(Self.rowPaths(of: arrangement)) { saveRowHeights() }
        revisionShown = CACurrentMediaTime()
        undoStep = update.undo
        redoStep = update.redo
        // A drag is one entry, which follows it.
        if let gesture = update.change.gesture, activity.first?.gesture == gesture, activity.first?.origin == update.change.origin {
            activity[0] = update.change
        } else {
            activity.insert(update.change, at: 0)
        }
        dropMissingSelection()
        closeAnalyzersGone()
        if activity.count > Self.activityLimit {
            activity.removeLast(activity.count - Self.activityLimit)
        }
        if update.change.origin == .agent {
            agentWorking = true
            agentTimer?.cancel()
            agentTimer = after(1.6) { $0.agentWorking = false }
        }
        // The fields the transport bar shows: the length is the song's content
        // and changes with any edit, so it does not light them (D130).
        let shown = { (a: Arrangement) in (a.tempo, a.title, a.barBeats, a.beatUnit) }
        if shown(was) != shown(arrangement) {
            sessionChanged = true
            sessionTimer?.cancel()
            sessionTimer = after(1.6) { $0.sessionChanged = false }
        }
        onUpdate?(update)
    }

    fileprivate func apply(_ transport: TransportView) {
        // A MIDI track armed turns the typing keyboard on, so the person can
        // play at once; the last one disarmed turns it off again, unless it
        // was turned on by hand.
        let midiArmed = { (armed: [UInt64]) in armed.contains { key in self.arrangement.tracks.contains { $0.key == key && $0.midi } } }
        let (was, now) = (midiArmed(self.transport.armed), midiArmed(transport.armed))
        self.transport = transport
        if now && !was && !typingKeyboard { setTypingKeyboard(true, byArm: true) }
        if was && !now && typingByArm { setTypingKeyboard(false, byArm: false) }
        if let region = transport.loopRegion { lastLoop = region }
        if !transport.playing { position = transport.cue }
        onTransport?()
    }

    fileprivate func setInvalid(_ error: String?) {
        invalid = error
    }

    /// A file's URL as the app compares them: without `..` or links.
    nonisolated static func normal(_ url: URL) -> URL {
        url.standardizedFileURL.resolvingSymlinksInPath()
    }

    /// The project is at another path: the person saved it under a name, or
    /// `daw move` or `daw copy` did.
    fileprivate func apply(_ devices: [DeviceStatusView]) {
        deviceStates = Dictionary(devices.filter { $0.effect != 0 }.map { ($0.effect, $0) }, uniquingKeysWith: { _, last in last })
        instrumentStates = Dictionary(devices.filter { $0.reference.hasSuffix(".instrument") }.map { ($0.reference, $0) }, uniquingKeysWith: { _, last in last })
    }

    /// Reads the plugins installed for the project again, as the browser
    /// is shown; `daw plugin list` lists the same.
    func refreshPlugins() {
        let project = url.path
        imports.async { [weak self] in
            let found = libraryDevices(project: project, query: "")
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.plugins = found } }
        }
    }

    /// The line a device's panel says under its fields, from the host's
    /// last word of it; nothing while its cache plays or it is off. An
    /// instrument's says the notes play nothing, where an effect passes its
    /// sound through.
    nonisolated static func deviceNote(_ state: DeviceStatusView?, instrument: Bool = false, midi: Bool = false) -> String? {
        guard let state else { return nil }
        let meanwhile = instrument ? "the notes play nothing" : midi ? "the notes pass through as written" : "the sound passes through"
        switch state.state {
        case "computing":
            if instrument { return "Computing: its code plays the notes; they play nothing until it is done" }
            if midi { return "Computing: its code runs on the notes; they pass through as written until it is done" }
            return "Computing: its code runs on what feeds it; the sound passes through until it is done"
        case "waiting": return "Waiting for its turn to compute; \(meanwhile)"
        case "failed": return "Failed: \(state.error ?? "the run gave no reason"); \(meanwhile)"
        case "missing": return "Not installed: \(state.error ?? "no folder of its name"); \(meanwhile)"
        default: return nil
        }
    }

    fileprivate func moved(to path: String) {
        let (old, new) = (url, Self.normal(URL(fileURLWithPath: path)))
        guard new != old else { return }
        formerURLs.append(old)
        url = new
        untitled = song.isUntitled()
        projectID = projectId(song: new.path)
        rowHeights.move(to: new.deletingLastPathComponent())
        if !rowHeights.heights.isEmpty { saveRowHeights() }
        agent.projectMoved(from: old.deletingLastPathComponent())
        onMoved?(old)
    }

    fileprivate func warn(_ message: String) {
        if !warnings.contains(message) { warnings.append(message) }
    }

    fileprivate func hostClosed() {
        closed = true
        closeAnalyzers()
        onClosed?()
    }

    fileprivate func apply(_ update: Waveforms) {
        waveforms.apply(update)
        // The last of a revision's peaks: how long they took from its change.
        if !update.peaks.isEmpty, update.revision == arrangement.revision, waveforms.complete {
            let delay = (CACurrentMediaTime() - revisionShown) * 1000
            if update.revision == 0 { waveformDelay.open = delay } else { waveformDelay.change = delay }
        }
        onWaveforms?()
        onClipWaveforms?()
    }

    /// The waveform of a file an audio clip plays, once the host has sent it.
    func fileWaveform(_ identity: UInt64) -> Waveform? {
        waveforms.file(identity)
    }

    /// A file an audio clip plays: its length and its beat map.
    func file(_ identity: UInt64) -> FileView? {
        identity == 0 ? nil : arrangement.files.first { $0.identity == identity }
    }

    /// The color a track or a group is drawn in: its own, or the one the
    /// song gives it by its place.
    func color(of row: UInt64) -> NSColor {
        if let track = arrangement.tracks.first(where: { $0.key == row }) { return Theme.swatch(track.shownColor) }
        if let group = arrangement.groups.first(where: { $0.key == row }) { return Theme.swatch(group.shownColor) }
        return Theme.palette[0].color
    }

    private func after(_ seconds: Double, _ body: @escaping @MainActor (SongModel) -> Void) -> Task<Void, Never> {
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled, let self { body(self) }
        }
    }

    func setTempo(_ text: String) {
        guard let bpm = Double(text.trimmingCharacters(in: .whitespacesAndNewlines)),
              bpm.isFinite, (20...400).contains(bpm) else {
            refuse("Enter a tempo from 20 to 400 BPM.")
            return
        }
        // The field shows the tempo at the playhead, and what was typed sets
        // it there: the step of the tempo lane the playhead is in, or the
        // song's one tempo.
        if let step = tempoLane.flatMap({ Self.step(of: $0, at: position) }) {
            if bpm != step.value { edit(.pointSet(point: step.key, at: nil, value: bpm, hold: nil, shape: nil)) }
        } else if bpm != arrangement.tempo {
            edit(.tempo(bpm: bpm))
        }
    }

    /// The master's tempo lane, whose points are the song's tempo steps:
    /// the first at beat 0, the song's opening tempo, each held to the next.
    var tempoLane: LaneView? { arrangement.master.lanes.first { $0.param == "tempo" } }

    /// Whether a lane is the master's tempo lane.
    func isTempo(_ lane: LaneView) -> Bool { lane.param == "tempo" && tempoLane?.key == lane.key }

    /// The step of a tempo lane playing at a beat: the last at or before it.
    nonisolated static func step(of lane: LaneView, at beat: Double) -> PointView? {
        lane.points.last { $0.at <= beat + 1e-9 } ?? lane.points.first
    }

    /// The selected points to remove, in the order to remove them: the
    /// tempo lane's opening step stays while any other step of it does, and
    /// goes last with all of them, taking the lane with it, since the song
    /// then keeps its opening tempo as its one tempo.
    nonisolated static func removal(of selected: Set<UInt64>, tempo: LaneView?) -> [UInt64] {
        var keys = selected.sorted()
        guard let tempo, let opening = tempo.points.first?.key, keys.contains(opening) else { return keys }
        keys.removeAll { $0 == opening }
        if tempo.points.dropFirst().allSatisfy({ selected.contains($0.key) }) { keys.append(opening) }
        return keys
    }

    /// Sets the song's time signature from the transport bar's field, `3/4`
    /// or `6/8`; the model's rule is checked here first so the refusal is
    /// one sentence.
    func setTimeSignature(_ text: String) {
        let parts = text.split(separator: "/", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        guard parts.count == 2, let beats = Int(parts[0]), let unit = Int(parts[1]),
              (1...32).contains(beats), [1, 2, 4, 8, 16].contains(unit) else {
            refuse("Enter a time signature such as 3/4 or 6/8: 1 to 32 beats over 1, 2, 4, 8 or 16.")
            return
        }
        let value = "\(beats)/\(unit)"
        if value != arrangement.timeSignature { edit(.timeSignature(text: value)) }
    }

    /// A bar in beats, from the song's time signature.
    var barBeats: Double { arrangement.barBeats }

    // MARK: Editing

    /// Makes an edit. `then` is called with the keys of what the edit made,
    /// once the arrangement shows it.
    func edit(_ edit: Edit, then: (@MainActor ([UInt64]) -> Void)? = nil) {
        flushDrag()
        commands.async { [song, weak self] in
            let result = Result { try song.edit(edit: edit, gesture: nil) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    switch result {
                    case .success(let made): then?(made)
                    case .failure(let error): self?.refuse(Self.reason(error))
                    }
                }
            }
        }
    }

    /// A name for a drag, for the edits it sends.
    func newGesture() -> String {
        gestures += 1
        return "app-\(ProcessInfo.processInfo.processIdentifier)-\(gestures)"
    }

    /// Sends a drag's edit: the latest one, a limited number of times a second
    /// and one at a time, so a slow host is never sent a backlog.
    func drag(_ edit: Edit, gesture: String) {
        dragNext = (edit, gesture)
        sendDrag()
    }

    /// Sends a drag's last edit now, as it ends.
    func endDrag() {
        dragTimer?.cancel()
        dragTimer = nil
        flushDrag()
    }

    private func flushDrag() {
        guard let next = dragNext else { return }
        dragNext = nil
        send { _ = try $0.edit(edit: next.edit, gesture: next.gesture) }
    }

    private func sendDrag() {
        guard !dragSending, let next = dragNext else { return }
        let wait = dragSent + 1 / Self.dragRate - CACurrentMediaTime()
        if wait > 0 {
            if dragTimer == nil {
                dragTimer = after(wait) {
                    $0.dragTimer = nil
                    $0.sendDrag()
                }
            }
            return
        }
        dragNext = nil
        dragSending = true
        dragSent = CACurrentMediaTime()
        commands.async { [song, weak self] in
            let result = Result { try song.edit(edit: next.edit, gesture: next.gesture) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.dragSending = false
                    if case .failure(let error) = result { self.refuse(Self.reason(error)) }
                    self.sendDrag()
                }
            }
        }
    }

    public func undo() {
        send { try $0.undo() }
    }

    public func redo() {
        send { try $0.redo() }
    }

    // MARK: Selection

    /// Each clip, note clips and audio clips alike, with the place of its
    /// track among the tracks.
    func placedClips() -> [PlacedClip] {
        arrangement.tracks.enumerated().flatMap { index, track in
            track.audio.map {
                PlacedClip(track: index, key: $0.key, at: $0.at, end: $0.at + $0.lengthBeats + $0.tailBeats, audio: $0)
            } + track.noteClips.map {
                PlacedClip(track: index, key: $0.key, at: $0.at, end: $0.at + $0.lengthBeats, notes: $0)
            }
        }
    }

    /// The beats the selected clips cover together, or the selected beats.
    var selectedSpan: (start: Double, end: Double)? {
        if let time = timeSelection { return (time.start, time.end) }
        let clips = placedClips().filter { selectedClips.contains($0.key) }
        guard let start = clips.map(\.at).min() else { return nil }
        return (start, clips.map(\.end).max() ?? start)
    }

    /// Selects clips. The detail panel shows `focus`, the clip that was
    /// clicked, or the one clip selected: an audio clip's settings or a note
    /// clip's notes.
    func select(clips: Set<UInt64>, focus: UInt64? = nil) {
        setSelection(clips: clips, row: nil)
        selectedWarpMarker = nil
        if let clip = focus ?? (clips.count == 1 ? clips.first : nil), clips.contains(clip) {
            if detailClip != clip {
                detailClip = clip
                select(notes: [])
            }
            detail = .clip
        }
    }

    /// Selects notes of the note clip the detail panel shows.
    func select(notes: Set<UInt64>) {
        guard notes != selectedNotes else { return }
        selectedNotes = notes
        if !notes.isEmpty, !selectedPoints.isEmpty {
            selectedPoints = []
            onSelection?()
        }
        sendSelection()
    }

    /// The note clip the detail panel edits, with its track.
    var noteContext: NoteContext? {
        guard let key = detailClip else { return nil }
        for track in arrangement.tracks {
            if let clip = track.noteClips.first(where: { $0.key == key }) {
                return NoteContext(clip: clip, track: track)
            }
        }
        return nil
    }

    /// The selected notes, in the note clip the detail panel shows.
    var selectedNoteViews: [NoteView] {
        guard !selectedNotes.isEmpty else { return [] }
        return noteContext?.clip.notes.filter { selectedNotes.contains($0.key) } ?? []
    }

    /// The audio clip the detail panel shows, with its track and its file.
    var audioContext: AudioContext? {
        guard let key = detailClip else { return nil }
        for track in arrangement.tracks {
            if let clip = track.audio.first(where: { $0.key == key }) {
                return AudioContext(clip: clip, track: track, file: file(clip.file))
            }
        }
        return nil
    }

    func select(row: RowID?) {
        setSelection(clips: [], row: row)
    }

    /// Shift-click on a track's or a group's header: the row joins the
    /// selected rows, or leaves them; with no row selected yet it is
    /// selected.
    func toggleSelection(row: RowID) {
        guard row.strip else { return }
        guard let current = selectedRow, current.strip else {
            select(row: row)
            return
        }
        guard row != current else { return }
        if selectedRows.contains(row) { selectedRows.remove(row) } else { selectedRows.insert(row) }
        onSelection?()
    }

    /// Whether the row is the selected row or one selected beside it.
    func isSelected(row: RowID) -> Bool {
        selectedRow == row || selectedRows.contains(row)
    }

    /// The groups a track or a group is in, by the key of the group it
    /// names, the nearest first.
    func groups(over group: UInt64?) -> [GroupView] {
        var out: [GroupView] = []
        var at = group
        while let key = at, let g = arrangement.groups.first(where: { $0.key == key }), !out.contains(where: { $0.key == key }) {
            out.append(g)
            at = g.group
        }
        return out
    }

    /// The tracks under a group: its own and those of the groups in it, in
    /// their order.
    func tracks(under group: UInt64) -> [TrackView] {
        arrangement.tracks.filter { track in groups(over: track.group).contains { $0.key == group } }
    }

    /// Selects automation points, in place of clips and rows.
    func select(points: Set<UInt64>) {
        if !points.isEmpty {
            setSelection(clips: [], row: nil)
            selectedMarker = nil
        }
        guard points != selectedPoints else { return }
        selectedPoints = points
        onSelection?()
        sendSelection()
    }

    /// Selects a marker in the ruler, in place of the clips, rows, points,
    /// notes and effect. Nil selects none.
    func select(marker: UInt64?) {
        if marker != nil {
            setSelection(clips: [], row: nil)
            select(notes: [])
            selectedPoints = []
            selectedEffect = nil
        }
        guard marker != selectedMarker else { return }
        selectedMarker = marker
        onSelection?()
        sendSelection()
    }

    /// Every automation point, by its key, with its lane.
    func pointLanes() -> [UInt64: LaneView] {
        let lanes = arrangement.tracks.flatMap(\.lanes) + arrangement.groups.flatMap(\.lanes)
            + arrangement.returns.flatMap(\.lanes) + arrangement.master.lanes
        return Dictionary(lanes.flatMap { lane in lane.points.map { ($0.key, lane) } }, uniquingKeysWith: { first, _ in first })
    }

    /// Shows a row's devices without selecting it.
    func showDevices(of row: RowID) {
        if deviceRow != row { selectedEffect = nil }
        deviceRow = row
    }

    /// Selects an effect of the row the detail panel shows, in place of the
    /// clips and points; the row stays selected. Nil selects none.
    func select(effect: UInt64?) {
        guard effect != selectedEffect else { return }
        selectedEffect = effect
        if effect != nil { drumPadInHand = nil }
        if effect != nil, !selectedClips.isEmpty || !selectedPoints.isEmpty || selectedMarker != nil {
            selectedClips = []
            selectedPoints = []
            selectedMarker = nil
            onSelection?()
        }
        sendSelection()
    }

    /// Whether the selected effect is what Copy, Duplicate and Delete act
    /// on: the device panel shows it.
    var effectInHand: Bool {
        selectedEffect != nil && detail == .devices && showsDetail
    }

    /// The selected effect, as the device panel shows it.
    var selectedEffectView: EffectView? {
        guard let key = selectedEffect, let chain = deviceChain else { return nil }
        return DeviceChain.find(key, in: chain.effects)
    }

    /// Folds an effect's panel to a strip, or opens it out again.
    func toggleFold(_ effect: UInt64) {
        if foldedEffects.contains(effect) { foldedEffects.remove(effect) } else { foldedEffects.insert(effect) }
    }

    /// Folds every effect of a rack, or opens them all out when all are folded.
    func toggleFold(rack: EffectView) {
        let keys = rack.effects.map(\.key)
        if keys.allSatisfy({ foldedEffects.contains($0) }) {
            foldedEffects.subtract(keys)
        } else {
            foldedEffects.formUnion(keys)
        }
    }

    /// Wraps an effect in a new rack where it was, as Make Rack does, and
    /// selects the rack.
    func makeRack(of effect: UInt64) {
        guard let row = deviceRow else { return }
        edit(.rackWrap(effects: [effect])) { [weak self] made in
            self?.showEffect(made.first, on: row)
        }
    }

    /// Lays a rack's effects out in its chain, as Unrack does.
    func unwrapRack(_ rack: UInt64) {
        guard let row = deviceRow else { return }
        edit(.rackUnwrap(effect: rack)) { [weak self] made in
            self?.foldedEffects.subtract(made)
            self?.showEffect(made.first, on: row)
        }
    }

    /// Moves an effect into a rack of its row's chain, or out of one to the
    /// chain, at `index` there, as a drag onto a strip of another list does.
    func moveEffect(_ effect: UInt64, in row: RowID, to rack: UInt64?, index: UInt32) {
        edit(.effectMoveTo(effect: effect, row: row.row, rack: rack, index: index))
    }

    /// The row a copied effect is pasted on: the selected row, or else the
    /// one whose devices the panel shows.
    private var pasteRow: RowID? {
        selectedRow ?? deviceRow
    }

    /// The kind of the effect Copy took, while the clipboard holds one.
    var copiedEffectKind: String? {
        if case .effect(_, let kind)? = clipboard { return kind }
        return nil
    }

    /// Adds a copy of an effect to a row's chain, or to a rack of it
    /// (`into`), at `index` or its end, as an Option-drag from the device
    /// panel does, and selects the copy.
    func copyEffect(_ effect: UInt64, to row: RowID, index: UInt32? = nil, into rack: UInt64? = nil) {
        edit(.effectCopy(effect: effect, row: row.row, index: index, rack: rack)) { [weak self] made in
            self?.showEffect(made.first, on: row)
        }
    }

    /// What letting go of an effect dragged out of the device panel over a
    /// row does: with Option a copy at the end of the row's chain, without it
    /// a move there; nil for a move onto the row it is on already, where it
    /// would stay, or for an effect no row's chain has.
    func effectLanding(_ effect: UInt64, on row: RowID, copying: Bool) -> EffectLanding? {
        guard let from = self.row(ofEffect: effect) else { return nil }
        if copying { return .copy }
        return from == row ? nil : .move
    }

    /// Lets go of a dragged effect over a row, as `effectLanding` says.
    func dropEffect(_ effect: UInt64, on row: RowID, copying: Bool) {
        switch effectLanding(effect, on: row, copying: copying) {
        case .copy?: copyEffect(effect, to: row)
        case .move?: moveEffect(effect, to: row)
        case nil: break
        }
    }

    /// Moves an effect to the end of another row's chain, with the lanes on
    /// it, as `daw effect move --to` does, and shows it there. The host
    /// refuses a compressor onto the track that keys it, and says why.
    func moveEffect(_ effect: UInt64, to row: RowID) {
        edit(.effectMoveTo(effect: effect, row: row.row, rack: nil, index: UInt32.max)) { [weak self] _ in
            self?.showEffect(effect, on: row)
        }
    }

    /// The row whose chain, or a rack of it, has an effect.
    func row(ofEffect key: UInt64) -> RowID? {
        let a = arrangement
        let rows: [(RowID, [EffectView])] = a.tracks.map { (.track($0.key), $0.effects) } + a.groups.map { (.group($0.key), $0.effects) }
            + a.returns.map { (.bus($0.key), $0.effects) } + [(.master, a.master.effects)]
        return rows.first { DeviceChain.find(key, in: $0.1) != nil }?.0
    }

    /// Shows an effect the person just made on a row: the row selected, its
    /// devices in the panel and the effect selected.
    private func showEffect(_ effect: UInt64?, on row: RowID) {
        select(row: row)
        showsDetail = true
        detail = .devices
        select(effect: effect)
    }

    /// The devices of the row the detail panel shows.
    var deviceChain: DeviceChain? {
        switch deviceRow {
        case .track(let key):
            return arrangement.tracks.first { $0.key == key }
                .map { DeviceChain(row: .track(key), name: $0.name, effects: $0.effects, track: $0) }
        case .group(let key):
            return arrangement.groups.first { $0.key == key }
                .map { DeviceChain(row: .group(key), name: $0.name, effects: $0.effects) }
        case .bus(let key):
            return arrangement.returns.first { $0.key == key }
                .map { DeviceChain(row: .bus(key), name: $0.name, effects: $0.effects) }
        case .master:
            return DeviceChain(row: .master, name: "Master", effects: arrangement.master.effects)
        case nil:
            return nil
        }
    }

    /// A row's automation lanes.
    func lanes(of row: RowID) -> [LaneView] {
        switch row {
        case .track(let key): arrangement.tracks.first { $0.key == key }?.lanes ?? []
        case .group(let key): arrangement.groups.first { $0.key == key }?.lanes ?? []
        case .bus(let key): arrangement.returns.first { $0.key == key }?.lanes ?? []
        case .master: arrangement.master.lanes
        }
    }

    /// The parameters of a row that could have a lane and have none.
    func laneTargets(of row: RowID) -> [LaneTarget] {
        switch row {
        case .track(let key): arrangement.tracks.first { $0.key == key }?.laneTargets ?? []
        case .group(let key): arrangement.groups.first { $0.key == key }?.laneTargets ?? []
        case .bus(let key): arrangement.returns.first { $0.key == key }?.laneTargets ?? []
        case .master: arrangement.master.laneTargets
        }
    }

    /// Selects a span of beats across rows, and the clips wholly inside it
    /// on the tracks it covers; nil selects nothing.
    func select(time: TimeSelection?) {
        guard time != timeSelection || time == nil else { return }
        let clips = time.map(clipsInside) ?? []
        setSelection(clips: clips, row: nil)
        timeSelection = time
        onSelection?()
    }

    /// Forgets the span of beats and keeps the clips selected, as the arrow
    /// keys moving the clips do.
    func dropTimeSelection() {
        guard timeSelection != nil else { return }
        timeSelection = nil
        onSelection?()
    }

    /// The tracks a time selection covers, in their order: those of its
    /// rows and those under its groups, or every track.
    func tracks(of time: TimeSelection) -> [UInt64] {
        guard !time.rows.isEmpty else { return arrangement.tracks.map(\.key) }
        var keys: Set<UInt64> = []
        for row in time.rows {
            switch row {
            case .track(let key): keys.insert(key)
            case .group(let key): keys.formUnion(tracks(under: key).map(\.key))
            case .bus, .master: break
            }
        }
        return arrangement.tracks.map(\.key).filter { keys.contains($0) }
    }

    /// The groups under a group, and the group itself.
    func groups(under group: UInt64) -> Set<UInt64> {
        var keys: Set<UInt64> = []
        var pending = [group]
        while let next = pending.popLast() {
            guard keys.insert(next).inserted, let view = arrangement.groups.first(where: { $0.key == next }) else { continue }
            pending += view.groups
        }
        return keys
    }

    /// The clips that lie wholly inside a time selection, on its tracks.
    private func clipsInside(_ time: TimeSelection) -> Set<UInt64> {
        let tracks = Set(tracks(of: time))
        let keys = arrangement.tracks.map(\.key)
        let epsilon = 1e-6
        return Set(placedClips().filter { clip in
            tracks.contains(keys[clip.track]) && clip.at >= time.start - epsilon && clip.end <= time.end + epsilon
        }.map(\.key))
    }

    public func selectAllClips() {
        select(clips: Set(placedClips().map(\.key)))
    }

    private func setSelection(clips: Set<UInt64>, row: RowID?) {
        guard clips != selectedClips || row != selectedRow || !selectedRows.isEmpty || timeSelection != nil else { return }
        timeSelection = nil
        selectedClips = clips
        selectedRow = row
        selectedRows = []
        selectedNotes = []
        selectedEffect = nil
        drumPadInHand = nil
        if !clips.isEmpty || row != nil {
            selectedPoints = []
            selectedMarker = nil
        }
        // The detail panel follows the selection, and stays on the last row.
        if let row {
            deviceRow = row
            detail = .devices
        } else if let track = placedClips().first(where: { clips.contains($0.key) })?.track {
            deviceRow = .track(arrangement.tracks[track].key)
        }
        onSelection?()
        sendSelection()
    }

    /// The host keeps the selection for `daw status`, so that an agent can be
    /// asked about "the selected clip" or "the selected note".
    private func sendSelection() {
        var keys = Array(selectedClips).sorted()
        switch selectedRow {
        case .track(let key), .group(let key), .bus(let key): keys.append(key)
        case .master, nil: break
        }
        keys += selectedNotes.sorted()
        keys += selectedPoints.sorted()
        if let effect = selectedEffect { keys.append(effect) }
        if let marker = selectedMarker { keys.append(marker) }
        commands.async { [song, keys] in try? song.select(keys: keys) }
    }

    /// Forgets selected objects that a change removed.
    private func dropMissingSelection() {
        let clips = selectedClips.intersection(placedClips().map(\.key))
        var row = selectedRow
        switch row {
        case .track(let key): if !arrangement.tracks.contains(where: { $0.key == key }) { row = nil }
        case .group(let key): if !arrangement.groups.contains(where: { $0.key == key }) { row = nil }
        case .bus(let key): if !arrangement.returns.contains(where: { $0.key == key }) { row = nil }
        case .master, nil: break
        }
        var points = selectedPoints
        if !points.isEmpty { points.formIntersection(pointLanes().keys) }
        let rows = selectedRows.filter { beside in
            switch beside {
            case .track(let key): arrangement.tracks.contains { $0.key == key }
            case .group(let key): arrangement.groups.contains { $0.key == key }
            case .bus, .master: false
            }
        }
        var time = timeSelection
        if let t = time, !t.rows.isEmpty {
            let kept = t.rows.filter { row in
                switch row {
                case .track(let key): arrangement.tracks.contains { $0.key == key }
                case .group(let key): arrangement.groups.contains { $0.key == key }
                case .bus, .master: false
                }
            }
            time = kept.isEmpty ? nil : TimeSelection(start: t.start, length: t.length, rows: kept)
        }
        if time != timeSelection {
            timeSelection = time
            onSelection?()
        }
        if clips != selectedClips || row != selectedRow || points != selectedPoints || rows != selectedRows {
            selectedClips = clips
            selectedRow = row
            selectedPoints = points
            selectedRows = rows
            onSelection?()
        }
        switch deviceRow {
        case .track(let key): if !arrangement.tracks.contains(where: { $0.key == key }) { deviceRow = nil }
        case .group(let key): if !arrangement.groups.contains(where: { $0.key == key }) { deviceRow = nil }
        case .bus(let key): if !arrangement.returns.contains(where: { $0.key == key }) { deviceRow = nil }
        case .master, nil: break
        }
        if deviceRow == nil { deviceRow = arrangement.tracks.first.map { .track($0.key) } }
        if selectedEffect != nil, selectedEffectView == nil { selectedEffect = nil }
        if let marker = selectedMarker, !arrangement.markers.contains(where: { $0.key == marker }) {
            selectedMarker = nil
            onSelection?()
        }
        if detailClip != nil, audioContext == nil, noteContext == nil { detailClip = nil }
        if !selectedNotes.isEmpty {
            let notes = selectedNotes.intersection(noteContext?.clip.notes.map(\.key) ?? [])
            if notes != selectedNotes { selectedNotes = notes }
        }
    }

    public var canDelete: Bool {
        warpMarkerInHand != nil || selectedMarker != nil || effectInHand || !selectedNotes.isEmpty || !selectedClips.isEmpty || !selectedPoints.isEmpty || timeSelection != nil
            || (selectedRow != nil && selectedRow != .master)
    }

    /// Whether the selected notes are what Delete, Duplicate and Copy act on:
    /// the piano roll shows them.
    var notesInHand: Bool {
        !selectedNotes.isEmpty && detail == .clip && showsDetail
    }

    /// The warp marker Delete removes: the one selected, while the clip
    /// panel shows its clip with more than two markers.
    var warpMarkerInHand: (clip: UInt64, index: Int)? {
        guard let marker = selectedWarpMarker, detail == .clip, showsDetail, let clip = audioContext?.clip,
              clip.key == marker.clip, clip.warp.indices.contains(marker.index) else { return nil }
        return marker
    }

    /// Removes the selected warp marker, the selected marker, the selected
    /// effect, the selected notes of the clip being edited, or else the
    /// selected clips, automation points, track or return.
    public func deleteSelection() {
        if let marker = warpMarkerInHand {
            selectedWarpMarker = nil
            edit(.audioWarpRemove(clip: marker.clip, index: UInt32(marker.index)))
        } else if let (track, pad) = drumPadInHand, detail == .devices, showsDetail, deviceChain?.track?.key == track {
            drumPadInHand = nil
            edit(.drumPadRemove(track: track, pad: pad))
        } else if let marker = selectedMarker {
            edit(.markersRemove(markers: [marker]))
        } else if effectInHand, let effect = selectedEffect {
            edit(.effectRemove(effect: effect))
        } else if notesInHand {
            edit(.notesRemove(notes: selectedNotes.sorted()))
        } else if let time = timeSelection {
            // The beats emptied on its rows; nothing moves.
            edit(.rangeClear(start: time.start, length: time.length, rows: time.rows.map(\.row)))
        } else if !selectedClips.isEmpty {
            edit(.clipsRemove(clips: selectedClips.sorted()))
        } else if !selectedPoints.isEmpty {
            let keys = Self.removal(of: selectedPoints, tempo: tempoLane)
            if keys.isEmpty {
                refuse("The tempo at beat 0 is the song's opening tempo: drag it to change it, or remove the lane with the other steps.")
            } else {
                edit(.pointsRemove(points: keys))
            }
        } else if let row = selectedRow, row != .master {
            edit(.remove(row: row.row))
        }
    }

    public var canDuplicate: Bool {
        effectInHand || notesInHand || !selectedClips.isEmpty || timeSelection != nil
    }

    /// The notes Quantize acts on: the selected notes of the clip the piano
    /// roll shows, or all of its notes when none is selected, as in Ableton;
    /// nil while the piano roll shows no clip with notes.
    var quantizable: [UInt64]? {
        guard detail == .clip, showsDetail, let context = noteContext else { return nil }
        let notes = selectedNotes.isEmpty ? context.clip.notes.map(\.key) : selectedNoteViews.map(\.key)
        return notes.isEmpty ? nil : notes.sorted()
    }

    public var canQuantize: Bool { quantizable != nil }

    /// Moves the notes' starts onto the piano roll's grid, all the way,
    /// leaving their lengths: one undo step.
    public func quantizeSelection() {
        guard let notes = quantizable else {
            NSSound.beep()
            return
        }
        edit(.notesQuantize(notes: notes, grid: noteGrid, strength: 100))
    }

    /// Copies the selected effect or notes, or else clips, to right
    /// after them and selects the copies.
    public func duplicateSelection() {
        if effectInHand, let effect = selectedEffect {
            edit(.effectDuplicate(effect: effect)) { [weak self] made in
                self?.select(effect: made.first)
            }
            return
        }
        if notesInHand {
            edit(.notesDuplicate(notes: selectedNotes.sorted())) { [weak self] made in
                self?.select(notes: Set(made))
            }
            return
        }
        if let time = timeSelection {
            // The beats again right after themselves, over what is there, on
            // its rows, and the selection on the copy, so that ⌘D again
            // goes on.
            edit(.rangeCopy(start: time.start, length: time.length, to: time.end, rows: time.rows.map(\.row))) { [weak self] _ in
                self?.select(time: TimeSelection(start: time.end, length: time.length, rows: time.rows))
            }
            locate(time.end)
            return
        }
        guard !selectedClips.isEmpty else { return }
        edit(.clipsDuplicate(clips: selectedClips.sorted())) { [weak self] made in
            self?.select(clips: Set(made))
        }
    }

    /// Takes what is selected in `place` for Paste, as it is now: the
    /// selected effect while the devices show, or else the selected notes or
    /// clips. Paste works after they change or are gone.
    public func copySelection(in place: EditPlace) {
        if effectInHand, let effect = selectedEffectView {
            do {
                clipboard = .effect(copied: try song.copyEffect(effect: effect.key), kind: effect.kind)
            } catch {
                refuse(Self.reason(error))
            }
            return
        }
        switch place {
        case .notes:
            let chosen = selectedNoteViews
            guard let from = noteContext?.clip.key, !chosen.isEmpty else { return }
            clipboard = .notes(chosen.map { NoteCopy(pitch: $0.pitch, at: $0.atText, duration: $0.durationText, velocity: $0.velocity) }, from: from)
        case .clips:
            if let time = timeSelection {
                do {
                    let copied = try song.copyRange(start: time.start, length: time.length, rows: time.rows.map(\.row))
                    clipboard = .range(copied: copied, length: time.length, tracks: time.rows.isEmpty ? [] : tracks(of: time))
                } catch {
                    refuse(Self.reason(error))
                }
                return
            }
            guard let span = selectedSpan else { return }
            do {
                clipboard = .clips(copied: try song.copyClips(clips: selectedClips.sorted()), span: span.end - span.start)
            } catch {
                refuse(Self.reason(error))
            }
        }
    }

    /// Whether `place` has something selected to copy.
    func canCopy(in place: EditPlace) -> Bool {
        if effectInHand { return true }
        return switch place {
        case .clips: !selectedClips.isEmpty || timeSelection != nil
        case .notes: !selectedNotes.isEmpty
        }
    }

    /// Copies what is selected, then removes it.
    public func cutSelection(in place: EditPlace) {
        copySelection(in: place)
        let held = switch place {
        case _ where effectInHand: true
        case .clips: !selectedClips.isEmpty || timeSelection != nil
        case .notes: notesInHand
        }
        if held { deleteSelection() }
    }

    /// Whether a copied effect is pasted: the keys are the timeline's, or
    /// the devices show, and there is a row to paste it on.
    private func pastesEffect(in place: EditPlace) -> Bool {
        (place == .clips || (detail == .devices && showsDetail)) && pasteRow != nil
    }

    /// Pastes copied notes into the note clip being edited, at the beat of
    /// the clip last clicked in the clear, or else where they were in another
    /// clip and right after themselves in their own; or copied clips at the
    /// start position, on the track whose lane was last clicked, or the
    /// selected track, or else the tracks they came from. Selects the copies, and moves the place pasted at to
    /// their end, so that the next paste follows them. A copied effect goes
    /// on the selected row, or else the one whose devices the panel shows,
    /// after the selected effect of that row or else last in its chain, and
    /// the panel shows it.
    public func paste(in place: EditPlace) {
        switch clipboard {
        case .effect(let copied, _) where pastesEffect(in: place):
            guard let row = pasteRow else { return }
            // After the selected effect, in its own list: a rack's, or the chain.
            var index: UInt32?
            var rack: UInt64?
            if row == deviceRow, let effect = selectedEffect, let chain = deviceChain, let place = DeviceChain.place(of: effect, in: chain.effects) {
                index = UInt32(place.index + 1)
                rack = place.rack
            }
            edit(.effectPaste(copied: copied, row: row.row, index: index, rack: rack)) { [weak self] made in
                self?.showEffect(made.first, on: row)
            }
        case .notes(let notes, let from) where place == .notes:
            guard let clip = noteContext?.clip.key else { return }
            let first = notes.compactMap { PianoRollLayout.beats($0.at) }.min() ?? 0
            let end = notes.compactMap { n in PianoRollLayout.beats(n.at).flatMap { at in PianoRollLayout.beats(n.duration).map { at + $0 } } }.max() ?? first
            let at = noteInsert ?? (clip == from ? nil : first)
            edit(.notesPaste(notes: notes, clip: clip, at: at)) { [weak self] made in
                self?.select(notes: Set(made))
            }
            if let at { noteInsert = at + end - first }
        case .range(let copied, let length, let tracks) where place == .clips:
            // At the start position, over the whole length: on the tracks
            // it came from, or from the selected track or the one whose lane
            // was clicked last down. A copy of every track goes back on them.
            let at = transport.cue
            var target: UInt64?
            if !tracks.isEmpty {
                target = cueTrack
                if case .track(let key) = selectedRow { target = key }
            }
            let keys = arrangement.tracks.map(\.key)
            let rows: [RowID]? = {
                if tracks.isEmpty { return [] }
                let places = tracks.compactMap { keys.firstIndex(of: $0) }
                guard places.count == tracks.count, let top = places.min() else { return nil }
                let shift = (target.flatMap { keys.firstIndex(of: $0) } ?? top) - top
                let moved = places.map { $0 + shift }
                guard moved.allSatisfy(keys.indices.contains) else { return nil }
                return moved.map { .track(keys[$0]) }
            }()
            edit(.rangePaste(copied: copied, at: at, track: target)) { [weak self] _ in
                // The pasted beats are the selection, and the next paste follows them.
                self?.select(time: rows.map { TimeSelection(start: at, length: length, rows: $0) })
                self?.locate(at + length)
            }
        case .clips(let copied, let span) where place == .clips:
            var track = cueTrack
            if case .track(let key) = selectedRow { track = key }
            let at = transport.cue
            edit(.clipsPaste(copied: copied, at: at, track: track)) { [weak self] made in
                self?.select(clips: Set(made))
            }
            locate(at + span)
        default:
            NSSound.beep()
        }
    }

    /// Whether Paste has something to paste where the keys are.
    func canPaste(in place: EditPlace) -> Bool {
        switch clipboard {
        case .notes?: place == .notes && noteContext != nil
        case .clips?, .range?: place == .clips
        case .effect?: pastesEffect(in: place)
        case nil: false
        }
    }

    /// The clips a split is of, each with the beat it plays until: the
    /// selected ones, or with a track selected and no clip, that track's. An
    /// audio clip's fade after its audio is not split.
    private var splitTargets: [(key: UInt64, at: Double, end: Double)] {
        let clips: [PlacedClip]
        if !selectedClips.isEmpty {
            clips = placedClips().filter { selectedClips.contains($0.key) }
        } else if case .track(let key) = selectedRow,
                  let index = arrangement.tracks.firstIndex(where: { $0.key == key }) {
            clips = placedClips().filter { $0.track == index }
        } else {
            return []
        }
        return clips.map { ($0.key, $0.at, $0.audio.map { $0.at + $0.lengthBeats } ?? $0.end) }
    }

    /// Whether the start position is inside a clip a split is of.
    public var canSplit: Bool {
        let cue = transport.cue
        return splitTargets.contains { $0.at < cue && cue < $0.end }
    }

    /// Splits those clips at the start position, note clips and audio clips
    /// alike, and selects the later halves, so that Delete
    /// takes what follows the split.
    public func splitSelection() {
        let clips = splitTargets.map(\.key).sorted()
        guard !clips.isEmpty else { return }
        edit(.clipsSplit(clips: clips, at: transport.cue)) { [weak self] made in
            if let focus = made.first { self?.select(clips: Set(made), focus: focus) }
        }
    }

    /// Whether the selected clips are joined by ⌘J: two or more, on one
    /// track and of one kind. Whether they meet and are one music is the
    /// host's to say.
    public var canJoin: Bool {
        let clips = placedClips().filter { selectedClips.contains($0.key) }
        guard clips.count >= 2, let first = clips.first else { return false }
        return clips.allSatisfy { $0.track == first.track && ($0.audio != nil) == (first.audio != nil) }
    }

    /// Makes one clip of the selected clips that plays what they played, and
    /// selects it: note clips into one note clip with every note that played,
    /// audio clips where they meet and are one music.
    public func joinSelection() {
        guard canJoin else { return }
        edit(.clipsJoin(clips: selectedClips.sorted())) { [weak self] made in
            if let kept = made.first { self?.select(clips: Set(made), focus: kept) }
        }
    }

    /// What 0 does to the selected clips: deactivates them when any of them
    /// plays, else activates them all; nil with no clip selected.
    var clipsActivation: Bool? {
        let clips = placedClips().filter { selectedClips.contains($0.key) }
        guard !clips.isEmpty else { return nil }
        return !clips.contains { $0.active }
    }

    /// The rows a header's menu acts on: the selected rows, when the one it
    /// was opened on is among them, else that row alone.
    func menuRows(_ row: RowID) -> [RowID] {
        guard isSelected(row: row), !selectedRows.isEmpty else { return [row] }
        return [selectedRow].compactMap { $0 } + Array(selectedRows)
    }

    /// A row's own color, by name: nil where it has none and takes the
    /// song's by its place.
    func ownColor(of row: RowID) -> String? {
        switch row {
        case .track(let key): arrangement.tracks.first { $0.key == key }?.color
        case .group(let key): arrangement.groups.first { $0.key == key }?.color
        case .bus(let key): arrangement.returns.first { $0.key == key }?.color
        case .master: nil
        }
    }

    /// The selected clips' own colors, nil for each without one.
    var selectedClipColors: [String?] {
        placedClips().filter { selectedClips.contains($0.key) }.map { $0.audio?.color ?? $0.notes?.color }
    }

    /// Colors rows and clips with a color of the palette by name, or takes
    /// their own away with none, as one step.
    func setColor(rows: [RowID], clips: [UInt64], _ color: String?) {
        edit(.color(rows: rows.filter { $0 != .master }.map(\.row), clips: clips.sorted(), color: color))
    }

    /// Deactivates the selected clips, so they stay where they are and play
    /// nothing, or activates them again when all are deactivated: Ableton's 0.
    public func toggleClipsActive() {
        guard let active = clipsActivation else { return }
        edit(.clipsActive(clips: selectedClips.sorted(), active: active))
    }

    /// Adds a track under the selected one, in its group, or after the
    /// tracks of the selected group, in it, or else last, and asks for its
    /// name: a MIDI track of note clips, with no instrument, when `midi`.
    public func addTrack(midi: Bool = false) {
        var index = arrangement.tracks.count
        var group: UInt64?
        switch selectedRow {
        case .track(let key):
            if let at = arrangement.tracks.firstIndex(where: { $0.key == key }) {
                index = at + 1
                group = arrangement.tracks[at].group
            }
        case .group(let key):
            group = key
            // After the last track under it, or under the nearest group
            // over it with tracks.
            for g in groups(over: key) {
                let keys = Set(tracks(under: g.key).map(\.key))
                if let last = arrangement.tracks.lastIndex(where: { keys.contains($0.key) }) {
                    index = last + 1
                    break
                }
            }
        default: break
        }
        add(.trackAdd(index: UInt32(index), midi: midi, group: group)) { .track($0) }
    }

    /// The groups a track or a group can be moved into from its menu, in
    /// the order the arrangement shows them, each with how far in it sits:
    /// every group but a group itself and the groups in it.
    func groupChoices(for row: RowID) -> [(key: UInt64, name: String, depth: Int)] {
        let drop = RowDrop(tracks: arrangement.tracks.map { ($0.key, $0.group) },
                           groups: arrangement.groups.map { ($0.key, $0.group) }, folded: [])
        return drop.entries.compactMap { entry in
            guard case .group(let key) = entry.row, let g = arrangement.groups.first(where: { $0.key == key }) else { return nil }
            if case .group(let moved) = row, key == moved || entry.path.contains(moved) { return nil }
            return (key, g.name, entry.depth)
        }
    }

    /// The groups a return's sound can go into, set in as they are in the
    /// arrangement: not one that sends to it or is in one that does, since
    /// its sound would come back to it.
    func outputChoices(for bus: UInt64) -> [(key: UInt64, name: String, depth: Int, enabled: Bool)] {
        guard let id = arrangement.returns.first(where: { $0.key == bus })?.id else { return [] }
        let sends = { (key: UInt64) in self.arrangement.groups.first { $0.key == key }?.sends.contains { $0.to == id } ?? false }
        return groupChoices(for: .bus(bus)).map { choice in
            // The group and those it is in.
            var over: [UInt64] = [choice.key]
            while let up = arrangement.groups.first(where: { $0.key == over.last })?.group, !over.contains(up) { over.append(up) }
            return (choice.key, choice.name, choice.depth, !over.contains(where: sends))
        }
    }

    /// Sends a return's sound into a group, or with none to the master.
    func setOutput(bus: UInt64, group: UInt64?) {
        guard arrangement.returns.first(where: { $0.key == bus })?.group != group else { return }
        edit(.returnGroup(bus: bus, group: group))
    }

    /// Moves a track or a group into a group, after its last track.
    func moveToGroup(_ row: RowID, group: UInt64) {
        switch row {
        case .track(let key): edit(.trackGroup(track: key, group: group))
        case .group(let key): edit(.groupParent(group: key, parent: group))
        case .bus, .master: break
        }
    }

    /// Whether a device from the browser can go on a row: an effect or a
    /// saved rack (`kind` "rack") on any row, an instrument or an instrument
    /// rack on a MIDI track or, with no row, on a new track.
    /// Whether `kind` names an instrument plugin installed for the project,
    /// which a MIDI track's notes play.
    func isInstrumentPlugin(_ kind: String) -> Bool {
        plugins.contains { $0.slug == kind && $0.kind == "instrument" }
    }

    /// Whether `kind` names a MIDI effect plugin installed for the project,
    /// which goes before a MIDI track's instrument.
    func isMidiEffectPlugin(_ kind: String) -> Bool {
        plugins.contains { $0.slug == kind && $0.kind == "midi" }
    }

    /// Whether `kind` goes on a MIDI track as its instrument, or below the
    /// tracks as a new one: the Sampler, the Synth, an instrument rack or an
    /// instrument plugin.
    func isInstrumentKind(_ kind: String) -> Bool {
        Browser.isInstrument(kind) || isInstrumentPlugin(kind)
    }

    /// Whether a kind from the browser goes into a row's effect chain, at a
    /// place in it: an effect, a rack, an effect of the person's own.
    func goesInChain(_ kind: String) -> Bool {
        kind == "rack" || DeviceChain.kinds.contains(kind) || plugins.contains { $0.slug == kind && $0.kind == "effect" }
    }

    func canAddBrowserDevice(_ kind: String, to row: RowID?) -> Bool {
        if kind == "rack" { return row != nil }
        if Browser.isMidiEffect(kind) || isMidiEffectPlugin(kind) {
            // Before a MIDI track's instrument, and nowhere else.
            guard case .track(let key) = row else { return false }
            return arrangement.tracks.first { $0.key == key }?.midi == true
        }
        if !isInstrumentKind(kind) { return (DeviceChain.kinds.contains(kind) || plugins.contains { $0.slug == kind && $0.kind == "effect" }) && row != nil }
        guard let row else { return true }
        guard case .track(let key) = row else { return false }
        return arrangement.tracks.first { $0.key == key }?.midi == true
    }

    /// Adds a device from the browser: an effect at `index` of the row's
    /// chain, or of a rack of it (`into`), or its end; with `kind` "rack"
    /// the saved rack named, as one device, or laid into a rack; an empty
    /// Sampler, a Synth with the plain saw or the patch named, or the
    /// instrument rack named (`rack`), as the MIDI track's instrument or on
    /// a new track.
    func addBrowserDevice(_ kind: String, to row: RowID?, index: UInt32? = nil, patch: String? = nil, rack: String? = nil, into: UInt64? = nil) {
        guard canAddBrowserDevice(kind, to: row) else { return }
        if isInstrumentKind(kind) {
            let track: UInt64?
            if case .track(let key) = row { track = key } else { track = nil }
            let edit: Edit
            switch kind {
            case "sampler": edit = .instrumentAdd(track: track)
            case Browser.drumRackKind: edit = .drumRackAdd(track: track)
            case Browser.instrumentRackKind:
                guard let rack else { return }
                edit = .instrumentRackAdd(track: track, rack: rack)
            case "synth": edit = .synthAdd(track: track, patch: patch)
            default: edit = .pluginInstrument(track: track, slug: kind)
            }
            self.edit(edit) { [weak self] made in
                guard let self else { return }
                if let key = track ?? made.first { self.select(row: .track(key)) }
                self.detail = .devices
            }
        } else if let row {
            if kind == "rack" {
                guard let rack else { return }
                edit(.rackAdd(row: row.row, rack: rack, index: index, into: into))
            } else {
                edit(.effectAdd(row: row.row, kind: kind, index: index, rack: into))
            }
            select(row: row)
            detail = .devices
        }
    }

    /// Saves a row's chain, or a rack of it (`rack`), to the library as a
    /// rack, as `daw rack save` does; over a rack already saved under the
    /// name only with `replace`. The browser's list then shows it.
    func saveRack(row: RowID, name: String, description: String?, tags: [String], replace: Bool, rack: UInt64? = nil) {
        edit(.rackSave(row: row.row, name: name, description: description, tags: tags, replace: replace, rack: rack)) { [weak self] _ in
            self?.browser.refreshRacks()
        }
    }

    /// Saves a MIDI track's instrument with its chain to the library as an
    /// instrument rack, as `daw instrument rack save` does. The browser's
    /// Instruments then list it.
    func saveInstrumentRack(track: UInt64, name: String, description: String?, tags: [String], replace: Bool) {
        edit(.instrumentRackSave(track: track, name: name, description: description, tags: tags, replace: replace)) { [weak self] _ in
            self?.browser.refreshInstrumentRacks()
        }
    }

    public func addReturn() {
        add(.returnAdd(index: UInt32(arrangement.returns.count))) { .bus($0) }
    }

    /// What Group Tracks would group: the selected rows, tracks and groups,
    /// or the tracks of the selected clips, in their order.
    private var rowsToGroup: (tracks: [TrackView], groups: [GroupView]) {
        let rows = selectedRows.union(selectedRow.map { [$0] } ?? [])
        if rows.contains(where: \.strip) {
            return (arrangement.tracks.filter { rows.contains(.track($0.key)) }, arrangement.groups.filter { rows.contains(.group($0.key)) })
        }
        var places: [Int] = []
        for clip in placedClips() where selectedClips.contains(clip.key) && !places.contains(clip.track) {
            places.append(clip.track)
        }
        return (places.sorted().map { arrangement.tracks[$0] }, [])
    }

    /// Whether Group Tracks has rows to group: tracks and groups that are
    /// all in the same group, or all in none, where the new group goes.
    public var canGroup: Bool {
        let (tracks, groups) = rowsToGroup
        let parents = tracks.map(\.group) + groups.map(\.group)
        guard let first = parents.first else { return false }
        return parents.allSatisfy { $0 == first }
    }

    /// Groups the selected rows, or the tracks of the selected clips, as ⌘G
    /// does, and selects the group under its first name to rename.
    public func groupSelection() {
        guard canGroup else { return }
        let (tracks, groups) = rowsToGroup
        add(.groupAdd(tracks: tracks.map(\.key), groups: groups.map(\.key))) { .group($0) }
    }

    /// The group Ungroup would take away: the selected group, or the group
    /// of the selected track.
    private var groupToUngroup: UInt64? {
        switch selectedRow {
        case .group(let key): key
        case .track(let key): arrangement.tracks.first { $0.key == key }?.group
        default: nil
        }
    }

    public var canUngroup: Bool { groupToUngroup != nil }

    /// Takes the selected group away, as ⇧⌘G does; its tracks stay.
    public func ungroupSelection() {
        if let group = groupToUngroup { edit(.ungroup(group: group)) }
    }

    /// Takes a track out of its group.
    func leaveGroup(track: UInt64) {
        edit(.trackGroup(track: track, group: nil))
    }

    /// Takes a group out of its group.
    func leaveGroup(group: UInt64) {
        edit(.groupParent(group: group, parent: nil))
    }

    private func add(_ edit: Edit, row: @escaping @MainActor (UInt64) -> RowID) {
        self.edit(edit) { [weak self] made in
            guard let self, let key = made.first else { return }
            self.select(row: row(key))
            self.onRename?(row(key))
        }
    }

    /// Adds an empty note clip to a MIDI track and selects it, which shows
    /// the piano roll. The host refuses it on an audio track.
    func addClip(to track: UInt64, at beat: Double) {
        edit(.clipNew(track: track, at: beat)) { [weak self] made in
            if let clip = made.first { self?.select(clips: [clip], focus: clip) }
        }
    }

    /// Adds a sample file to the song as a Sampler holding it: the
    /// instrument of the MIDI track `track`, in place of the one it had, or
    /// with no track of a new MIDI track after the others. The keys play it
    /// at every note's pitch, as it is at middle C; a sample the browser
    /// measured a pitch of (`note`) starts Held. The file is copied into the
    /// project first; the original stays as it is. `name` is what the pad
    /// and a new track are named after. The Sampler then shows in the
    /// detail panel, so the person sees where the sample went.
    func addSampler(path: String, name: String, note: String?, to track: UInt64?) {
        let index = UInt32(arrangement.tracks.count)
        copy(path, note: note) { model, asset in
            model.edit(.samplerAdd(asset: asset, name: name, track: track, index: index)) { [weak model] made in
                if let key = track ?? made.first { model?.select(row: .track(key)) }
                model?.detail = .devices
            }
        }
    }

    /// Adds a sample where + or a double-click in the browser puts it: into
    /// a Sampler on the selected MIDI track; on any other selected track as
    /// an audio clip at the start position; with no track selected on a new
    /// MIDI track with a Sampler of it.
    func addSample(path: String, name: String, note: String?) {
        guard case .track(let key) = selectedRow, let track = arrangement.tracks.first(where: { $0.key == key }) else {
            return addSampler(path: path, name: name, note: note, to: nil)
        }
        if track.midi {
            addSampler(path: path, name: name, note: note, to: key)
        } else {
            addClip(path: path, name: name, note: note, to: key, at: transport.cue)
        }
    }

    /// What + in the browser does with a sample now, for its hint.
    public var sampleLanding: String {
        guard case .track(let key) = selectedRow, let track = arrangement.tracks.first(where: { $0.key == key }) else {
            return "+ adds a new MIDI track with a Sampler of the sample."
        }
        if track.drumRack != nil { return "+ puts the sample on a free pad of the Drum Rack on \(track.name)." }
        return track.midi
            ? "+ loads the sample into a Sampler on \(track.name)."
            : "+ adds the sample to \(track.name) as an audio clip at the start position."
    }

    /// Loads a sample file into the Sampler on a MIDI track, or gives a
    /// track with no instrument a Sampler of it: the keys then play it at
    /// every note's pitch, as it is at middle C. The file is copied into the
    /// project first, and the pad is named after `name`.
    func loadSampler(path: String, name: String, into track: UInt64) {
        // A Drum Rack takes it on its selected key while that key is
        // free, else on the lowest free key from the grid's first.
        if let t = arrangement.tracks.first(where: { $0.key == track }), let rack = t.drumRack {
            let taken = Set(rack.keys.compactMap { $0.note.map(Int.init) })
            var free: Int?
            if case .key(let note)? = drumSelection[track], !taken.contains(note) { free = note }
            let bank = drumBank(t)
            free = free ?? (bank..<128).first { !taken.contains($0) } ?? (0..<bank).reversed().first { !taken.contains($0) }
            guard let note = free else { return refuse("Every key of the Drum Rack on \(t.name) plays a pad") }
            loadDrumPad(path: path, name: name, into: track, note: note)
            select(row: .track(track))
            detail = .devices
            return
        }
        copy(path, note: nil) { model, asset in
            model.edit(.samplerLoad(track: track, asset: asset, name: name)) { [weak model] _ in
                model?.select(row: .track(track))
                model?.detail = .devices
            }
        }
    }

    /// Selects a pad of a Drum Rack, clicked on the grid or in its list,
    /// in place of the clips, points, marker and effect, so that Delete
    /// takes it off; the track stays selected.
    func select(drum selection: DrumSelection, on track: TrackView) {
        drumSelection[track.key] = selection
        guard let rack = track.drumRack else { return }
        drumPadInHand = Self.drumKey(selection, in: rack)?.pad.pad.map { (track.key, $0) }
        if drumPadInHand != nil, !selectedClips.isEmpty || !selectedPoints.isEmpty || selectedMarker != nil || selectedEffect != nil {
            selectedClips = []
            selectedPoints = []
            selectedMarker = nil
            selectedEffect = nil
            onSelection?()
            sendSelection()
        }
    }

    /// The selected pad of a Drum Rack: the one clicked, or else the
    /// lowest key's.
    func selectedDrumKey(_ track: TrackView) -> DrumKeyView? {
        guard let rack = track.drumRack else { return nil }
        if let selection = drumSelection[track.key] { return Self.drumKey(selection, in: rack) }
        return rack.keys.first
    }

    /// The selection as a key, or as a pad no key plays.
    func drumSelectionOrFirst(_ track: TrackView) -> DrumSelection? {
        if let selection = drumSelection[track.key] { return selection }
        guard let first = track.drumRack?.keys.first else { return nil }
        return first.note.map { .key(Int($0)) } ?? first.pad.pad.map { .pad($0) }
    }

    nonisolated static func drumKey(_ selection: DrumSelection, in rack: DrumRackView) -> DrumKeyView? {
        switch selection {
        case .key(let note): rack.keys.first { $0.note == Int32(note) }
        case .pad(let name): rack.keys.first { $0.pad.pad == name }
        }
    }

    /// The first key a Drum Rack's grid shows.
    func drumBank(_ track: TrackView) -> Int {
        if let bank = drumBanks[track.key] { return bank }
        let keys = track.drumRack?.keys.compactMap { $0.note.map(Int.init) } ?? []
        return DrumRackLayout.opening(keys: keys)
    }

    /// Loads a sample file onto a key of the Drum Rack on a MIDI track, or
    /// gives a track with no instrument a Drum Rack of it, and selects the
    /// key. The file is copied into the project first, and the pad is named
    /// after `name`.
    func loadDrumPad(path: String, name: String, into track: UInt64, note: Int) {
        copy(path, note: nil) { model, asset in
            model.edit(.drumPadLoad(track: track, note: Int32(note), asset: asset, name: name)) { [weak model] _ in
                model?.drumSelection[track] = .key(note)
            }
        }
    }

    /// Lands a file dropped on the detail panel: into the Sampler it shows,
    /// or a MIDI track with no instrument. False when the panel shows no
    /// such track, or the file is not audio.
    @discardableResult
    func dropOnDevices(file url: URL) -> Bool {
        guard detail == .devices, let track = deviceChain?.track, track.midi, track.sampler != nil || track.instrument == nil,
              Browser.extensions.contains(url.pathExtension.lowercased()) else { return false }
        loadSampler(path: url.path, name: url.deletingPathExtension().lastPathComponent, into: track.key)
        return true
    }

    /// Saves the Synth on a MIDI track to the library as a patch, as `daw
    /// patch save` does, and names the song's patch after it; over a patch
    /// already saved under the name only with `replace`. The browser's list
    /// and the panel's header then show it.
    func savePatch(track: UInt64, name: String, description: String?, tags: [String], replace: Bool) {
        edit(.patchSave(track: track, name: name, description: description, tags: tags, replace: replace)) { [weak self] _ in
            self?.browser.refreshPatches()
        }
    }

    /// Plays a note now through the Synth on a MIDI track and the track's
    /// chain, as the panel's keys do: outside the timeline and the undo
    /// history. `velocity` is 1 to 127.
    /// `replace` lets go the track's earlier previews first, each through
    /// its release, so one is heard at a time: the piano roll's way. The
    /// Synth panel's keys leave it off and sound together.
    func previewNote(track: UInt64, pitch: Int, velocity: Int, lengthBeats: Double, replace: Bool = false) {
        send { try $0.previewNote(track: track, pitch: Int32(pitch), velocity: UInt32(velocity), lengthBeats: lengthBeats, replace: replace) }
    }

    /// Sets the root note of the Sampler's sample to the pitch `daw samples
    /// analyze` measures from its file, off the main thread; a file with no
    /// one pitch is refused with the reason. `done` is called either way.
    func measureSamplerRoot(track: UInt64, pad: String? = nil, done: @escaping @MainActor () -> Void) {
        let shown = arrangement.tracks.first(where: { $0.key == track }).flatMap { t in
            pad == nil ? t.sampler : t.drumRack?.keys.first { $0.pad.pad == pad }?.pad
        }
        guard let sampler = shown, let sample = sampler.sample else { return done() }
        guard let library = browser.library else {
            refuse("The library index was not found, so the pitch cannot be measured")
            return done()
        }
        let file = url.deletingLastPathComponent().appendingPathComponent(sampler.path).path
        imports.async { [weak self] in
            let measured = Result { try libraryPitch(db: library, path: file) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    defer { done() }
                    guard let self else { return }
                    switch measured {
                    case .failure(let error): self.refuse(Self.reason(error))
                    case .success(nil): self.refuse("No one pitch was measured in \(sample): it plays as it is at middle C")
                    case .success(let note?):
                        self.edit(pad.map { .drumPadRoot(track: track, pad: $0, note: note) } ?? .samplerRoot(track: track, note: note))
                    }
                }
            }
        }
    }

    /// Adds a sample file to the song as an audio clip at a beat: on `track`,
    /// or with no track on a new one after the others, named after `name`.
    /// The file is copied into the project first, and the song grows to hold
    /// a clip that ends past its end.
    func addClip(path: String, name: String, note: String?, to track: UInt64?, at beat: Double) {
        let index = UInt32(arrangement.tracks.count)
        copy(path, note: note) { model, asset in
            model.edit(.sampleClip(asset: asset, name: name, track: track, index: index, at: beat)) { [weak model] made in
                // The clip is the last of what the edit made, after a new track.
                if let clip = made.last { model?.select(clips: [clip], focus: clip) }
            }
        }
    }

    /// Makes a note clip of a MIDI file's notes at a beat: on the MIDI track
    /// `track`, or with no track on a new MIDI track after the others, named
    /// after the file. The file is read where it is, and the song grows to
    /// hold the clip.
    func importMIDI(path: String, to track: UInt64?, at beat: Double) {
        let index = UInt32(arrangement.tracks.count)
        edit(.midiClip(path: path, track: track, index: index, at: beat)) { [weak self] made in
            // The clip is the last of what the edit made, after a new track.
            if let clip = made.last { self?.select(clips: [clip], focus: clip) }
        }
    }

    /// The note clip File › Export MIDI Clip… writes, and its track: the
    /// clip selected, when it is the only one.
    public var exportableClip: (track: TrackView, clip: NoteClipView)? {
        guard selectedClips.count == 1, let key = selectedClips.first else { return nil }
        for track in arrangement.tracks {
            if let clip = track.noteClips.first(where: { $0.key == key }) { return (track, clip) }
        }
        return nil
    }

    /// Writes the notes of a note clip that play as a MIDI file.
    public func exportMIDI(clip: UInt64, to url: URL) throws {
        _ = try song.exportMidiClip(clip: clip, path: url.path)
    }

    /// The folder File › Export Audio… writes into: `exports/` beside the
    /// song file, which a project with a name keeps its deliverables in.
    var exportsFolder: URL {
        url.deletingLastPathComponent().appendingPathComponent("exports", isDirectory: true)
    }

    /// The beats the selected clips sound over: from where the first one's
    /// sound starts, an audio clip's lead before its beat included, to where
    /// the last one's ends, its fade's tail included.
    var selectedSound: (start: Double, end: Double)? {
        if let time = timeSelection { return (time.start, time.end) }
        let clips = placedClips().filter { selectedClips.contains($0.key) }
        guard let start = clips.map({ $0.at - ($0.audio?.leadBeats ?? 0) }).min() else { return nil }
        return (start, clips.map(\.end).max() ?? start)
    }

    /// The range an export starts with: the selected beats, or what the
    /// selected clips sound over, else the whole song.
    var exportRange: ExportRange {
        ExportRange.initial(selection: selectedSound, length: arrangement.lengthBeats)
    }

    /// A place in the song as the transport writes it, off the grid by
    /// milliseconds: what the export's banner says of a range.
    func placeText(_ beats: Double) -> String {
        ExportRange.text(beats, bar: arrangement.barBeats, unit: arrangement.beatUnit, tempo: arrangement.tempo)
    }

    /// What the Export Audio sheet starts with: the options chosen last
    /// time, the song's title as the name and `exportRange`.
    func exportSetup(options: ExportOptions) -> ExportSetup {
        let a = arrangement
        let range = exportRange
        // The title the song was made with says nothing: the folder's name does.
        let folder = url.deletingLastPathComponent().lastPathComponent
        let title = untitled || !["", "Untitled"].contains(a.title.trimmingCharacters(in: .whitespaces)) ? a.title : folder
        return ExportSetup(
            options: options, title: title, range: range,
            fromSelection: selectedSound != nil && !range.isWhole(length: a.lengthBeats),
            barBeats: a.barBeats, beatUnit: a.beatUnit, lengthBeats: a.lengthBeats, tempo: a.tempo,
            timeSignature: a.timeSignature, songRate: Int(a.sampleRate), hasFolder: !untitled, tempoMap: a.tempoMap
        )
    }

    /// Writes what is heard of the song, over `range` or the whole of it,
    /// as `file` with the bundle's `daw export`, off the main thread, and
    /// shows what it measured, or why it wrote nothing, until dismissed. The
    /// export is of the song as the host last saved it, which is the song
    /// in the window, and changes nothing in it. `replace` writes over a
    /// file that is there, which the person was asked about. One export
    /// runs at a time.
    func export(to file: URL, options: ExportOptions, replace: Bool, range: ExportRange? = nil,
                then: (@MainActor (ExportOutcome) -> Void)? = nil) {
        let name = file.lastPathComponent
        guard exporting == nil else {
            refuse("\(exporting ?? "An export") is still being written; export again when it is done")
            return
        }
        exporting = name
        exportOutcome = nil
        let arguments = options.arguments(project: url.path, to: file.path, replace: replace, range: range)
        let daw = Exporter.daw
        exports.async { [weak self] in
            let outcome = Exporter.run(daw: daw, arguments: arguments, file: name)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.exporting = nil
                    self.exportOutcome = outcome
                    then?(outcome)
                }
            }
        }
    }

    func dismissExport() {
        exportOutcome = nil
    }

    /// Whether `daw` is measuring a clip's beats, for Follow This Clip or
    /// Warp to Beats: one runs at a time.
    public private(set) var runningDaw = false

    /// Tempo ▸ Follow This Clip: the bundle's `daw tempo follow` on an audio
    /// clip, off the main thread, which measures its file's beats and writes
    /// the master's tempo lane from them through the host, a step a bar, in
    /// one undo step; the lane is shown when it is done. Why it wrote
    /// nothing is said as a refusal.
    func followTempo(clip key: UInt64) {
        runDaw(["tempo", "follow", url.path, "@\(key)"]) { $0.showAutomation() }
    }

    /// Warp to Beats: the bundle's `daw audio warp --to-beats` on an audio
    /// clip, which measures its file's beats and pins each downbeat to a
    /// bar of the clip through the host, in one undo step; the clip panel
    /// then shows its markers.
    func warpToBeats(clip key: UInt64) {
        runDaw(["audio", "warp", url.path, "@\(key)", "--to-beats"]) { model in
            model.detailClip = key
            model.detail = .clip
        }
    }

    private func runDaw(_ arguments: [String], done: @escaping @MainActor (SongModel) -> Void) {
        guard !runningDaw else { return }
        runningDaw = true
        DawProcess.run(Exporter.daw, arguments) { [weak self] outcome in
            guard let self else { return }
            self.runningDaw = false
            switch outcome {
            case .done: done(self)
            case .failed(let reason): self.refuse(reason)
            case .cancelled: break
            }
        }
    }

    /// Copies a sample file into the project, off the main thread, and hands
    /// the copy on; the original stays as it is.
    private func copy(_ path: String, note: String?, then: @escaping @MainActor (SongModel, Asset) -> Void) {
        let song = url.path
        imports.async { [weak self] in
            let copied = Result { try libraryImport(song: song, source: path, rootNote: note) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return }
                    switch copied {
                    case .failure(let error): self.refuse(Self.reason(error))
                    case .success(let asset): then(self, asset)
                    }
                }
            }
        }
    }

    // MARK: Markers

    /// Where a marker dropped now lands: where the song is heard while it
    /// plays, and else the start position; past the end, the end moves to
    /// hold it.
    var markerBeat: Double {
        if let playhead = playhead(), playhead.playing { return max(0, playhead.beat) }
        return transport.cue
    }

    /// Leaves a marker where the song is playing, or at `beat`, without
    /// stopping it or changing what is selected; with `ask`, lets the person
    /// type what it says, which the song goes on playing through.
    public func addMarker(ask: Bool = false, at beat: Double? = nil) {
        edit(.markerAdd(at: beat ?? markerBeat, text: "")) { [weak self] made in
            guard ask, let key = made.first else { return }
            self?.onMarkerText?(key)
        }
    }

    /// Sets what a marker says, when that is not what it says already.
    func setMarkerText(_ marker: UInt64, to text: String) {
        guard let now = arrangement.markers.first(where: { $0.key == marker }), now.text != text else { return }
        edit(.markerText(marker: marker, text: text))
    }

    public func removeAllMarkers() {
        edit(.markersRemove(markers: arrangement.markers.map(\.key)))
    }

    public var canRename: Bool {
        selectedMarker != nil || (selectedRow != nil && selectedRow != .master)
    }

    /// Lets the person type the selected marker's text, or else the selected
    /// row's name.
    public func renameSelection() {
        if let marker = selectedMarker {
            onMarkerText?(marker)
        } else if let row = selectedRow, row != .master {
            onRename?(row)
        }
    }

    // MARK: Transport

    /// Where the song is playing, read from the audio thread.
    func playhead() -> Playhead? {
        song.playhead()
    }

    /// The spectrum of what an equalizer puts out, from the audio thread's
    /// last frames through it, for the curve its panel draws.
    func spectrum(effect: UInt64) -> Spectrum? {
        song.spectrum(effect: effect)
    }

    /// The last `hops` of what a compressor, a limiter or a clipper heard
    /// and took off, from the audio thread, for its display and meters.
    func gainReduction(effect: UInt64, hops: Int) -> GainReduction? {
        song.gainReduction(effect: effect, hops: UInt32(hops))
    }

    public func toggleMetronome() {
        let enabled = !transport.metronome
        send { try $0.setMetronome(enabled: enabled) }
    }

    // MARK: Recording

    /// Whether the track is armed to record.
    func isArmed(track key: UInt64) -> Bool {
        transport.armed.contains(key)
    }

    /// Arms a track to record, or disarms it: an audio track with an input,
    /// or a MIDI track with an instrument, which records the notes played
    /// through it. The host's state, as the loop is; it refuses an audio
    /// track with no input and a MIDI track with no instrument.
    public func arm(track key: UInt64, on: Bool) {
        send { try $0.arm(track: key, on: on) }
    }

    /// Whether Record would record something: a track is armed.
    var canRecord: Bool { !transport.armed.isEmpty }

    /// Records the armed tracks after the chosen count-in, or ends the take
    /// while one runs, the song playing on: the transport bar's Record and R.
    public func toggleRecord() {
        if transport.recording {
            send { try $0.stopRecording() }
        } else if canRecord {
            let countIn = RecordPreferences.shared.countIn
            send { try $0.startRecording(countIn: countIn) }
        } else {
            refuse("No track is armed. The dot before a track's M arms it: an audio track once its header's menu has given it an input, a MIDI track with an instrument.")
        }
    }

    // MARK: Typing keyboard

    /// Whether the Mac's keys play notes: the transport bar's keyboard icon
    /// and Transport › Typing Keyboard. It comes on by itself when a MIDI
    /// track is armed and goes off when the last one is disarmed, unless it
    /// was turned on by hand.
    public private(set) var typingKeyboard = false
    /// The octave the keys start at and how hard they play.
    public private(set) var typing = TypingKeyboard.State()
    /// Whether the keyboard came on with an arm, so the disarm takes it off.
    private var typingByArm = false
    /// The notes held, by key code: the tracks each plays and its pitch, so
    /// the key lifted lets go what it pressed, whatever the octave is now.
    private var heldKeys: [UInt16: (tracks: [UInt64], pitch: Int)] = [:]

    public func toggleTypingKeyboard() {
        setTypingKeyboard(!typingKeyboard, byArm: false)
    }

    private func setTypingKeyboard(_ on: Bool, byArm: Bool) {
        if !on { letGoHeldKeys() }
        typingKeyboard = on
        typingByArm = on && byArm
    }

    /// The MIDI tracks the keys play: the armed ones, else the selected one.
    var typingTargets: [UInt64] {
        let midi = arrangement.tracks.filter(\.midi)
        let armed = midi.filter { transport.armed.contains($0.key) }.map(\.key)
        if !armed.isEmpty { return armed }
        if case .track(let key)? = selectedRow, midi.contains(where: { $0.key == key }) { return [key] }
        return []
    }

    /// A key pressed while the keyboard is on: a note held through the
    /// target tracks, or the octave or velocity moved. True when the key is
    /// the keyboard's and taken, a repeat included, which plays nothing.
    func typingKeyDown(code: UInt16, characters: String, isRepeat: Bool) -> Bool {
        guard typingKeyboard, let action = TypingKeyboard.action(for: characters, state: typing) else { return false }
        if isRepeat { return true }
        switch action {
        case .octaveDown: typing.move(octave: -1)
        case .octaveUp: typing.move(octave: 1)
        case .velocityDown: typing.move(velocity: -1)
        case .velocityUp: typing.move(velocity: 1)
        case .note(let pitch):
            // A key already down plays nothing more until it is lifted.
            guard heldKeys[code] == nil else { return true }
            let targets = typingTargets
            if targets.isEmpty {
                refuse("No MIDI track to play. Arm one, or select one with an instrument.")
                return true
            }
            heldKeys[code] = (targets, pitch)
            let velocity = typing.velocity
            for track in targets {
                send { try $0.noteOn(track: track, pitch: Int32(pitch), velocity: UInt32(velocity)) }
            }
        }
        return true
    }

    /// A key lifted: the note it pressed let go. True when it was the
    /// keyboard's, so that nothing else sees it.
    func typingKeyUp(code: UInt16, characters: String) -> Bool {
        if let held = heldKeys.removeValue(forKey: code) {
            for track in held.tracks {
                send { try $0.noteOff(track: track, pitch: Int32(held.pitch)) }
            }
            return true
        }
        return typingKeyboard && TypingKeyboard.action(for: characters, state: typing) != nil
    }

    /// Lets go every note the keys hold, as the keyboard goes off.
    private func letGoHeldKeys() {
        for (_, held) in heldKeys {
            for track in held.tracks {
                send { try $0.noteOff(track: track, pitch: Int32(held.pitch)) }
            }
        }
        heldKeys = [:]
    }

    /// Sets where a track records from, or with nil nothing: the song's
    /// `tracks[].input`, an edit.
    func setInput(track key: UInt64, _ choice: InputChoice?) {
        edit(.trackInput(track: key, input: choice))
    }

    /// Freezes a track, or unfreezes a frozen one: Freeze Track in the
    /// header's menu and the Track menu.
    func toggleFreeze(track key: UInt64) {
        guard let track = arrangement.tracks.first(where: { $0.key == key }) else { return }
        edit(track.frozen ? .trackUnfreeze(track: key) : .trackFreeze(track: key))
    }

    /// The selected track, for Freeze Track: whether it is frozen, or nil
    /// when the selected row is not a track.
    var selectedTrackFrozen: Bool? {
        guard case .track(let key) = selectedRow else { return nil }
        return arrangement.tracks.first { $0.key == key }?.frozen
    }

    public func freezeSelection() {
        if case .track(let key) = selectedRow { toggleFreeze(track: key) }
    }

    /// The Input submenu of a track: the Mac's input devices as Settings ›
    /// Audio lists them, the chosen one first, and the song's other tracks,
    /// its groups and the mix.
    func inputMenu(track key: UInt64) -> [ContextMenu.Item<ContextMenu.RowAction>] {
        let preferences = AudioPreferences.shared
        preferences.refreshDevices()
        var devices: [(name: String?, channels: UInt16)] = []
        let chosen = preferences.inputs.first { $0.name == preferences.input }
        devices.append((name: nil, channels: chosen?.inputChannels ?? preferences.inputs.first { $0.defaultInput }?.inputChannels ?? 2))
        devices += preferences.inputs.map { (name: Optional($0.name), channels: $0.inputChannels) }
        let tracks = arrangement.tracks.filter { $0.key != key }.map { (key: $0.key, name: $0.id) }
        let groups = arrangement.groups.map { (key: $0.key, name: $0.id) }
        let current = arrangement.tracks.first { $0.key == key }?.input
        return ContextMenu.inputs(current: current, devices: devices, tracks: tracks, groups: groups)
    }

    public func togglePlay() {
        if transport.playing { stop() } else { play() }
    }

    public func play(from beat: Double? = nil) {
        send { try $0.play(from: beat) }
    }

    public func stop() {
        send { try $0.stop() }
    }

    /// Sets the start position; while playing, playback jumps there.
    public func locate(_ beat: Double) {
        send { try $0.locate(beat: beat) }
    }

    /// Jumps back to the start position while playing.
    public func returnToStart() {
        locate(transport.cue)
    }

    /// Stops, and puts the start position at the song's very beginning, at
    /// bar 1 and no time: the transport bar's stop button and Transport ›
    /// Go to Beginning. A take running ends as Space ends it.
    public func goToBeginning() {
        if transport.playing || transport.recording { stop() }
        locate(0)
        onBeginning?()
    }

    public func setLoop(start: Double, length: Double) {
        send { try $0.setLoop(start: start, length: length) }
    }

    /// Shows every row's automation lanes, or hides them again.
    public func toggleAutomation() {
        showsAutomation.toggle()
        onAutomation?()
    }

    /// Shows the automation lanes, for a lane just added to be seen.
    public func showAutomation() {
        guard !showsAutomation else { return }
        toggleAutomation()
    }

    /// Loops the selected beats or clips. With none selected, turns the loop off, or
    /// back on over its last region; with no earlier loop, it covers the
    /// section at the start position, else that bar, or the song's last bar
    /// while the start position is past the end.
    public func toggleLoop() {
        if let span = selectedSpan, span.end > span.start {
            let region = LoopRegion(start: span.start, length: span.end - span.start)
            if transport.loopRegion == region {
                send { try $0.clearLoop() }
            } else {
                setLoop(start: region.start, length: region.length)
            }
            return
        }
        if transport.loopRegion != nil {
            send { try $0.clearLoop() }
            return
        }
        guard let region = lastLoop.flatMap(inSong) ?? Self.defaultLoop(
            cue: transport.cue, sections: arrangement.sections,
            barBeats: arrangement.barBeats, lengthBeats: arrangement.lengthBeats
        ) else { return }
        setLoop(start: region.start, length: region.length)
    }

    /// The loop the brace shows while the loop is off.
    var idleLoop: LoopRegion? {
        transport.loopRegion == nil ? lastLoop.flatMap(inSong) : nil
    }

    private func inSong(_ region: LoopRegion) -> LoopRegion? {
        region.start + region.length <= arrangement.lengthBeats ? region : nil
    }

    /// The loop L turns on with nothing selected and no earlier loop: the
    /// section at `cue`, else the bar at `cue`, cut at the song's end, or the
    /// song's last bar while `cue` is at or past the end, since the host
    /// refuses a loop that ends after it. None for a song with no length.
    nonisolated static func defaultLoop(cue: Double, sections: [SectionView], barBeats bar: Double,
                            lengthBeats end: Double) -> LoopRegion? {
        guard end > 0, bar > 0 else { return nil }
        if let s = sections.first(where: { $0.at <= cue && cue < $0.at + $0.lengthBeats }),
           s.at + s.lengthBeats <= end {
            return LoopRegion(start: s.at, length: s.lengthBeats)
        }
        let lastBar = ((end / bar).rounded(.up) - 1) * bar
        let start = min((max(cue, 0) / bar).rounded(.down) * bar, lastBar)
        return LoopRegion(start: start, length: min(bar, end - start))
    }

    /// Gives the host the devices and the buffer chosen in Settings › Audio;
    /// an open output is opened again at the same beat.
    func applyAudio(_ settings: AudioSettings) {
        send { try $0.setAudio(audio: settings) }
    }

    /// What the host plays through now, for Settings › Audio.
    func audioStatus(_ done: @escaping @MainActor (AudioStatus?) -> Void) {
        commands.async { [song] in
            let status = try? song.audioStatus()
            DispatchQueue.main.async {
                MainActor.assumeIsolated { done(status) }
            }
        }
    }

    /// Records a sound from the input chosen in Settings › Audio into
    /// `file` until `stopCapture`: the agent panel's Record Audio. `done`
    /// gets the host's refusal, or nil when the capture began.
    func startCapture(to file: URL, _ done: @escaping @MainActor (String?) -> Void) {
        commands.async { [song] in
            var refusal: String?
            do {
                try song.startCapture(file: file.path)
            } catch {
                refusal = Self.reason(error)
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { done(refusal) }
            }
        }
    }

    /// How the capture is going: its seconds and level; nil when none runs.
    func captureStatus(_ done: @escaping @MainActor (CaptureStatus?) -> Void) {
        commands.async { [song] in
            let status = (try? song.captureStatus()) ?? nil
            DispatchQueue.main.async {
                MainActor.assumeIsolated { done(status) }
            }
        }
    }

    /// Ends the capture: the sound written at the song's rate and
    /// described, or with `discard` dropped; `done` gets what was written,
    /// or the host's refusal.
    func stopCapture(discard: Bool, _ done: @escaping @MainActor (Captured?, String?) -> Void) {
        commands.async { [song] in
            var captured: Captured?
            var refusal: String?
            do {
                captured = try song.stopCapture(discard: discard)
            } catch {
                refusal = Self.reason(error)
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { done(captured, refusal) }
            }
        }
    }

    /// Sets the song's sample rate from Settings › Audio: an edit, undoable.
    func setSampleRate(_ rate: UInt32) {
        if rate != arrangement.sampleRate { edit(.sampleRate(rate: rate)) }
    }

    private func send(_ command: @escaping @Sendable (Song) throws -> Void) {
        commands.async { [song, weak self] in
            do {
                try command(song)
            } catch {
                let message = Self.reason(error)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { self?.refuse(message) }
                }
            }
        }
    }

    /// Why the host refused a command, in its words, less any advice
    /// written for the agent: a clause that names a `daw` command.
    nonisolated static func reason(_ error: Error) -> String {
        if case SongError.Failed(let message) = error { return forPerson(message) }
        return error.localizedDescription
    }

    /// A refusal without its clauses that tell the agent which `daw`
    /// command to run, which a person in the app has no use for.
    nonisolated static func forPerson(_ message: String) -> String {
        let clauses = message.components(separatedBy: "; ")
        let kept = clauses.filter { !$0.contains("daw ") }
        return kept.isEmpty ? message : kept.joined(separator: "; ")
    }

    func refuse(_ message: String) {
        refusal = message
        refusalTimer?.cancel()
        refusalTimer = after(6) { $0.refusal = nil }
        onRefusal?()
    }

    func zoom(_ zoom: Zoom) {
        onZoom?(zoom)
    }

    // MARK: The grid

    /// Whether a click or a drag with these keys held goes off the grid:
    /// with ⌘, or with Snap to Grid off and no ⌘, which snaps again.
    func free(_ flags: NSEvent.ModifierFlags) -> Bool {
        flags.contains(.command) == snapsToGrid
    }

    /// The grid of an editor, in beats as the song writes them: the
    /// timeline's chosen one or the zoom's, or the piano roll's.
    func grid(in place: GridPlace) -> String {
        switch place {
        case .timeline: timelineGrid ?? Grid.text(zoomGrid)
        case .notes: noteGrid
        }
    }

    /// The values an editor's grid can be set to: the song's bar among them.
    func gridValues(in place: GridPlace) -> [String] {
        Grid.list(bar: barBeats)
    }

    /// Sets an editor's grid, the timeline's or the piano roll's, in the
    /// window.
    func setGrid(_ value: String, in place: GridPlace) {
        guard gridValues(in: place).contains(value) else { return }
        switch place {
        case .timeline: timelineGrid = value
        case .notes: noteGrid = value
        }
    }

    /// Chooses a size from the Grid menu, kept a triplet when the grid is one.
    func chooseGrid(size: String, in place: GridPlace) {
        setGrid(Grid.choose(size, keeping: grid(in: place), in: gridValues(in: place), bar: barBeats), in: place)
    }

    /// The next finer or coarser grid, or the grid's triplet or straight
    /// value; nil where the list has none.
    func gridStep(_ step: GridStep, in place: GridPlace) -> String? {
        let current = grid(in: place)
        let values = gridValues(in: place)
        switch step {
        case .finer: return Grid.finer(current, in: values)
        case .coarser: return Grid.coarser(current, in: values)
        case .triplets: return Grid.triplets(current, !Grid.isTriplet(current), in: values, bar: barBeats)
        }
    }

    func stepGrid(_ step: GridStep, in place: GridPlace) {
        if let value = gridStep(step, in: place) { setGrid(value, in: place) }
    }

    /// Draws `frames` frames of scrolling and zooming and reports how long
    /// each took to draw.
    func measure(frames: Int, then: @escaping @MainActor (DrawTimes) -> Void) {
        onMeasure?(frames, then)
    }

    // MARK: The project

    /// Whether the project holds nothing: a blank song, its notes as they
    /// were written and no other file.
    /// Closing such an Untitled project deletes it without a question.
    var untouched: Bool {
        song.untouched()
    }

    /// Saves the project as `folder`, where nothing is yet, and names the
    /// song after it. An Untitled project moves there; a project that has a
    /// name is copied and stays as it was, and this window carries on in the
    /// copy. The history and what is playing carry on either way. Waits for
    /// the host, which reports the new path as it reports a change.
    func saveAs(_ folder: URL) throws {
        endDrag()
        let path = try commands.sync { try song.saveAs(folder: folder.path) }
        // Known here at once; the host's own report of it follows.
        moved(to: path)
    }

    // MARK: Versions

    /// The versions saved in the project's `versions/` folder, oldest first,
    /// as File › Revert To lists them.
    func versions() -> [SavedVersion] {
        (try? commands.sync { try song.versions() }) ?? []
    }

    /// Saves the song as it is now as the version `name`. One of that name
    /// is refused unless `replace`.
    func saveVersion(_ name: String, replace: Bool) throws {
        endDrag()
        try commands.sync { try song.saveVersion(name: name, replace: replace) }
    }

    /// Makes the song the version `name` again, as one undo step. The song as
    /// it was is kept first as "Before NAME" unless it is a version already.
    func restoreVersion(_ name: String) {
        endDrag()
        send { try $0.restoreVersion(name: name) }
    }

    /// What Save Version… offers: "Mix" and a number one past the highest of
    /// the versions named so, "Mix 1" when there are none.
    static func nextVersionName(after names: [String]) -> String {
        let numbers = names.compactMap { name -> Int? in
            guard name.hasPrefix("Mix "), let n = Int(name.dropFirst(4)), n < 1_000_000 else { return nil }
            return n
        }
        return "Mix \((numbers.max() ?? 0) + 1)"
    }

    /// A version's line in Revert To: its name, and when it was saved and the
    /// file exported with it as its tip.
    static func versionTip(_ version: SavedVersion) -> String {
        var parts: [String] = []
        if let date = ISO8601DateFormatter().date(from: version.saved) {
            parts.append("Saved " + date.formatted(date: .abbreviated, time: .shortened))
        }
        if let file = version.export { parts.append("exported as \(file)") }
        if version.current { parts.append("the song is this version now") }
        return parts.joined(separator: ", ")
    }

    // MARK: Row heights

    /// Each track's, group's and return's path in the song, by its key: what
    /// a row's height is kept by.
    static func rowPaths(of a: Arrangement) -> [UInt64: String] {
        var paths: [UInt64: String] = [:]
        for track in a.tracks { paths[track.key] = "tracks." + track.id }
        for group in a.groups { paths[group.key] = "groups." + group.id }
        for bus in a.returns { paths[bus.key] = "returns." + bus.id }
        return paths
    }

    /// A row's path in the song; the master has none, and no height of its own.
    func rowPath(of row: RowID) -> String? {
        row.key.flatMap { Self.rowPaths(of: arrangement)[$0] }
    }

    /// The height the person gave a row's own line, or nil for its default.
    func rowHeight(of row: RowID) -> CGFloat? {
        rowPath(of: row).flatMap { rowHeights[$0] }
    }

    /// Every row a height can be given: the tracks, the groups and the returns.
    var resizableRows: [RowID] {
        let a = arrangement
        return a.tracks.map { .track($0.key) } + a.groups.map { .group($0.key) } + a.returns.map { .bus($0.key) }
    }

    /// The rows a drag on a row's lower edge sets: every row with `every`,
    /// as Option gives; the selected rows when the row is among them, those
    /// `shown` alone, since a row in a folded group keeps its height; else
    /// the row alone.
    func resizedRows(from row: RowID, every: Bool, shown: (RowID) -> Bool = { _ in true }) -> [RowID] {
        if every { return resizableRows }
        return menuRows(row).filter { $0 == row || ($0 != .master && shown($0)) }
    }

    /// Gives rows a height, or their default with nil; kept with the project
    /// when `keep`, as a drag is when it ends.
    func setRowHeight(_ height: CGFloat?, of rows: [RowID], keep: Bool) {
        let paths = Self.rowPaths(of: arrangement)
        let changed = rowHeights.set(height, for: rows.compactMap { $0.key.flatMap { paths[$0] } })
        if keep, changed || height == nil { saveRowHeights() }
    }

    /// Writes the heights to the project's `.daw/rows.json`.
    func saveRowHeights() {
        do { try rowHeights.save() } catch { warn("Row heights were not kept: \(error.localizedDescription)") }
    }

    /// Gives the project a new ID in its `.aaw`: for a folder duplicated in
    /// the Finder, whose ID another project the app knows still carries.
    func renewProjectID() throws {
        projectID = try projectRenewId(song: url.path)
    }

    /// Stops answering `daw` commands for a path the project was saved from,
    /// so that the project there can be opened.
    func release(_ former: URL) {
        commands.sync { try? song.release(path: former.path) }
        formerURLs.removeAll { $0 == former }
    }

    /// Tells the host whether this project's window is the one in front,
    /// which `daw projects` reports.
    func setFront(_ front: Bool) {
        commands.async { [song] in try? song.setFront(front: front) }
    }

    /// Saves and stops hosting the song; `daw` commands then run headless.
    public func close() {
        endDrag()
        closeAnalyzers()
        agent.close()
        // A request the window can no longer show lands in nothing.
        generator.cancel()
        // After queued commands, so none is sent to a closed host.
        commands.sync { song.close() }
    }

    // MARK: Analyzers

    /// What an analyzer has measured lately, for its strip and its window:
    /// read from the host once a frame, however many views draw it, so that
    /// the peaks since the last reading are not split between them and the
    /// reading is paid for once. `frame` is the display link's target
    /// timestamp, the same for every view drawing the same frame. None for
    /// an effect that is not an analyzer or is bypassed.
    func analysis(effect: UInt64, frame: CFTimeInterval) -> Analysis? {
        if let cached = analysisCache[effect], cached.frame == frame { return cached.reading }
        let started = CACurrentMediaTime()
        let reading = song.analysis(effect: effect)
        analysisReadTimes.draws.append((CACurrentMediaTime() - started) * 1000)
        if analysisReadTimes.draws.count > 600 { analysisReadTimes.draws.removeFirst(analysisReadTimes.draws.count - 600) }
        guard let reading else {
            analysisCache[effect] = nil
            return nil
        }
        analysisCache[effect] = (frame, reading)
        return reading
    }

    /// Starts an analyzer's held peaks, integrated loudness, range and
    /// history again, as a click on its levels does.
    func resetAnalysis(effect: UInt64) {
        song.resetAnalysis(effect: effect)
    }

    /// What the window calls the track, group or return an ID names: its
    /// name, or the ID where it has none or nothing has the ID.
    func rowName(_ id: String) -> String {
        arrangement.tracks.first { $0.id == id }?.name
            ?? arrangement.groups.first { $0.id == id }?.name
            ?? arrangement.returns.first { $0.id == id }?.name
            ?? id
    }

    /// A row for the agent: its ID, which `daw` takes, and its name after
    /// it where the person gave one.
    nonisolated static func called(_ id: String, _ name: String) -> String {
        name == id ? id : "\(id) (\"\(name)\")"
    }

    /// The analyzer's name for its window's title: the row it is on and
    /// its id, `Analyzer · master` or `Analyzer · drums · kit`; nil when the
    /// song no longer has it.
    func analyzerName(effect: UInt64) -> String? {
        func name(_ row: String, _ effects: [EffectView]) -> String? {
            effects.first { $0.key == effect }.map { e in "Analyzer · \(row)" + (e.id.map { " · \($0)" } ?? "") }
        }
        for t in arrangement.tracks { if let n = name(t.name, t.effects) { return n } }
        for g in arrangement.groups { if let n = name(g.name, g.effects) { return n } }
        for r in arrangement.returns { if let n = name(r.name, r.effects) { return n } }
        return name("master", arrangement.master.effects)
    }

    /// Opens the analyzer's window, or brings it to the front.
    func openAnalyzer(effect: UInt64) {
        if let open = analyzerWindows[effect] {
            open.showWindow(nil)
            open.window?.makeKeyAndOrderFront(nil)
            return
        }
        let controller = AnalyzerWindowController(model: self, effect: effect)
        controller.onClose = { [weak self] closed in
            self?.analyzerWindows[closed.effect] = nil
            self?.song.forgetAnalysis(effect: closed.effect)
        }
        analyzerWindows[effect] = controller
        controller.showWindow(nil)
    }

    /// Opens the window of the analyzer the person means: the selected
    /// effect when it is one, or else the first analyzer of the row whose
    /// devices show. Whether there is one.
    @discardableResult
    func openShownAnalyzer() -> Bool {
        guard let analyzer = shownAnalyzer else { return false }
        openAnalyzer(effect: analyzer)
        return true
    }

    /// The analyzer View › Analyzer Window would open.
    var shownAnalyzer: UInt64? {
        if let selected = selectedEffectView, selected.kind == "analyzer" { return selected.key }
        return deviceChain?.effects.first { $0.kind == "analyzer" }?.key
    }

    /// The analyzers' windows that are open, oldest first.
    var openAnalyzerWindows: [AnalyzerWindowController] {
        analyzerWindows.values.sorted { $0.window?.windowNumber ?? 0 < $1.window?.windowNumber ?? 0 }
    }

    /// Closes the windows of analyzers the song no longer has.
    private func closeAnalyzersGone() {
        for (effect, controller) in analyzerWindows where analyzerName(effect: effect) == nil {
            controller.close()
        }
    }

    private func closeAnalyzers() {
        for controller in analyzerWindows.values { controller.close() }
        analyzerWindows = [:]
    }
}

/// A song the host has opened off the main thread, for a model to take on it.
struct OpenedSong: @unchecked Sendable {
    let song: Song
    let url: URL
    let arrangement: Arrangement
    let untitled: Bool
    let projectID: String?
    let library: String?
    fileprivate let relay: Relay

    /// Stops hosting a song no window took, as one whose opening was
    /// cancelled.
    func close() {
        song.close()
    }
}

/// Carries the host's reports from its thread to the model on the main thread,
/// in the order they were made. What the host reports before the model takes
/// the song, such as its first waveforms, waits for it.
private final class Relay: SongObserver, @unchecked Sendable {
    @MainActor private weak var model: SongModel?
    /// The reports waiting for the model; nil once it has them.
    @MainActor private var waiting: [@MainActor (SongModel) -> Void]? = []

    @MainActor func attach(_ model: SongModel) {
        self.model = model
        let waited = waiting ?? []
        waiting = nil
        for body in waited { body(model) }
    }

    private func onMain(_ body: @escaping @MainActor (SongModel) -> Void) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                if let model = self.model {
                    body(model)
                } else if self.waiting != nil {
                    self.waiting?.append(body)
                }
            }
        }
    }

    func changed(update: Update) {
        onMain { $0.apply(update) }
    }

    func transport(transport: TransportView) {
        onMain { $0.apply(transport) }
    }

    func invalid(error: String?) {
        onMain { $0.setInvalid(error) }
    }

    func moved(path: String) {
        onMain { $0.moved(to: path) }
    }

    func warning(message: String) {
        onMain { $0.warn(message) }
    }

    func waveforms(waveforms: Waveforms) {
        onMain { $0.apply(waveforms) }
    }

    func devices(devices: [DeviceStatusView]) {
        onMain { $0.apply(devices) }
    }

    func closed() {
        onMain { $0.hostClosed() }
    }
}
