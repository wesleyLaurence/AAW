import AAWCore
import AVFoundation
import AppKit
import SwiftUI

/// A number that eases to each new value instead of jumping.
struct Animated {
    private var from: Double
    private(set) var to: Double
    private var start: CFTimeInterval = 0
    private var duration: CFTimeInterval = 0

    init(_ value: Double) {
        from = value
        to = value
    }

    func value(at now: CFTimeInterval) -> Double {
        guard isRunning(at: now) else { return to }
        let t = max(0, (now - start) / duration)
        return from + (to - from) * (1 - pow(1 - t, 3))
    }

    func isRunning(at now: CFTimeInterval) -> Bool {
        duration > 0 && now < start + duration
    }

    mutating func move(to target: Double, at now: CFTimeInterval, over duration: CFTimeInterval) {
        guard target != to else { return }
        from = value(at: now)
        to = target
        start = now
        self.duration = duration
    }
}

/// What can light up when a change touches it.
private enum GlowKey: Hashable {
    case row(RowID)
    case clip(UInt64)
    case section(UInt64)
    case marker(UInt64)
}

private struct Glow {
    var start: CFTimeInterval
    var color: NSColor
}

/// A level the person can drag.
private enum Slider: Hashable {
    case gain(RowID)
    case pan(RowID)
    /// A send of a track or a group.
    case send(row: RowID, to: String)
}

/// A level shown ahead of the host: while it is dragged, and after the drag
/// until the host's song has it, or `until` passes.
private struct Held {
    var value: Double
    var until: CFTimeInterval?
}

/// A point shown ahead of the host, as a level is.
private struct HeldPoint {
    var at: Double
    var value: Double
    var until: CFTimeInterval?
}

/// A segment's bend shown ahead of the host, as a dragged point is.
private struct HeldShape {
    var shape: Double
    var until: CFTimeInterval?
}

private struct RowVisual {
    var name: String
    var detail: String
    var color: NSColor?
    var mute = false
    var solo = false
    /// A track armed to record, and whether it can be: an audio track with
    /// an input, a MIDI track with an instrument.
    var armed = false
    var hasInput = false
    /// Whether the row has automation lanes.
    var kind: HeaderLayout.Kind
    var y: Animated
    var height: Animated
    var gain: Animated
    var pan: Animated
    /// The level of each send, by return.
    var sends: [String: Animated] = [:]
    var alpha: Animated
    var removing = false
    /// How many groups the row is in: drawn in from the edge for each.
    var depth = 0
    /// A group whose tracks and groups are folded away.
    var collapsed = false
    /// The height of the row's own line, without its sends and lanes.
    var line = TimelineLayout.trackHeight
}

private struct ClipVisual {
    /// The name drawn in its title: a note clip's ID or an audio clip's
    /// sample's name.
    var title: String
    /// A note clip's or an audio clip's loop, when it has one: its first so
    /// many beats play again at each wrap until its end, where a mark is drawn.
    var loop: Double? = nil
    /// How far into its loop a looped clip starts.
    var loopOffset: Double = 0
    var color: NSColor
    var muted: Bool
    /// On a frozen track, whose file plays in the clips' place.
    var frozen = false
    /// False when the clip is deactivated, by 0: it is drawn gray and plays nothing.
    var active = true
    var at: Animated
    var length: Animated
    var y: Animated
    /// The height of its track's line, which it fills.
    var line = TimelineLayout.trackHeight
    var alpha: Animated
    var removing = false
    /// An audio clip as it is shown: the host's, or the person's while they
    /// drag a fade. It draws its file.
    var audio: AudioClipView?
    /// A note clip as it is shown, drawing its notes.
    var notes: NoteClipView?
    /// The beat an audio clip's file starts on, which its waveform is drawn
    /// from, or a note clip's start, which its notes are placed from: it
    /// moves with the clip and stays while an edge is trimmed.
    var anchor = Animated(0)
}

/// A clip under the pointer.
private enum ClipHit {
    case audio(AudioClipView)
    case notes(NoteClipView)

    var key: UInt64 {
        switch self {
        case .audio(let clip): clip.key
        case .notes(let clip): clip.key
        }
    }
}

/// Where a dragged file would land: a sample on the timeline as an audio
/// clip at a beat, and in the headers in a Sampler on a MIDI track; a MIDI
/// file on the timeline as a note clip. Never a pad.
private enum DropTarget: Equatable {
    /// In a Sampler on this MIDI track, in place of its instrument.
    case sampler(UInt64)
    /// In a Sampler on a new MIDI track after the others.
    case newSampler
    /// As a clip of this track.
    case clip(track: UInt64, at: Double)
    /// As a clip of a new track after the others.
    case newClip(at: Double)
}

/// Where a device from the browser, or an effect out of the device panel,
/// would land: on a row, its header or its lane, or an instrument on a new
/// track under the tracks.
enum DeviceDrop: Equatable {
    case row(RowID)
    case newTrack
}

/// How long the arrangement took to draw each frame of a run of scrolling and
/// zooming, in milliseconds, and how far apart the frames were.
struct DrawTimes {
    var draws: [Double] = []
    var intervals: [Double] = []

    private static func ms(_ x: Double) -> Double { (x * 100).rounded() / 100 }

    private static func stats(_ values: [Double]) -> [String: Double] {
        let sorted = values.sorted()
        guard let last = sorted.last else { return [:] }
        let pick = { (q: Double) in sorted[Int((Double(sorted.count - 1) * q).rounded())] }
        return ["mean": ms(sorted.reduce(0, +) / Double(sorted.count)), "median": ms(pick(0.5)), "p95": ms(pick(0.95)), "max": ms(last)]
    }

    /// The report: what a draw took and the time between frames, with how
    /// many draws took longer than a sixtieth of a second.
    var report: [String: Any] {
        [
            "frames": draws.count,
            "draw_ms": Self.stats(draws),
            "interval_ms": Self.stats(intervals),
            "draws_over_16_7_ms": draws.filter { $0 > 1000.0 / 60 }.count,
        ]
    }
}

/// A run of frames being measured.
private struct Measuring {
    var frames: Int
    var left: Int
    var times = DrawTimes()
    var last: CFTimeInterval?
    var then: @MainActor (DrawTimes) -> Void
}

private struct SliderDrag {
    var slider: Slider
    var edit: (Double) -> Edit
    /// Where the drag has the level, before it is put on the control's steps.
    var value: Double
    /// The level shown and last sent.
    var shown: Double
    var lastX: CGFloat
    var perPoint: Double
    var range: ClosedRange<Double>
    var step: Double
    var gesture: String
    var moved = false
}

private struct ClipDrag {
    var start: CGPoint
    /// Where each dragged clip was: its beat and its track's place.
    var origin: [UInt64: (at: Double, track: Int)]
    /// How far the clips can move and stay in the song and among the tracks.
    var range: ClosedRange<Double>
    var rowRange: ClosedRange<Int>
    var by = 0.0
    var rows = 0
    var moved = false
    /// Whether Option was held, last the drag looked: the clips are copied
    /// there and stay where they are.
    var copy = false
    /// The clip to select alone if the press turns out to be a click.
    var collapse: UInt64?
}

/// An edge of an audio clip being dragged.
private struct TrimDrag {
    var clip: AudioClipView
    var layout: AudioClipLayout
    /// The start is dragged, or else the end.
    var start: Bool
    /// The beat the edge is at.
    var beat: Double
    var moved = false
}

/// An edge of a note clip being dragged: its notes stay where they are.
private struct NoteTrimDrag {
    var clip: NoteClipView
    /// The start is dragged, or else the end.
    var start: Bool
    /// The beat the edge is at.
    var beat: Double
    var moved = false
}

/// A fade's handle being dragged.
private struct FadeDrag {
    var clip: AudioClipView
    var layout: AudioClipLayout
    /// The fade in is dragged, or else the fade out.
    var fadeIn: Bool
    /// The fade's length in beats.
    var beats: Double
    var moved = false
}

private struct ReorderDrag {
    var row: RowID
    var startY: CGFloat
    /// A return's place among the returns, and the gap it would move to.
    var from: Int
    var slot: Int?
    /// A track's or a group's: the rows as drawn when the drag began, and
    /// where it would land, in or out of a group.
    var rows: RowDrop?
    var landing: RowDrop.Landing?
}

/// Automation points being dragged together, by the one grabbed.
private struct PointsDrag {
    /// A point dragged: its lane's scale, and where it was.
    struct Point {
        var key: UInt64
        var scale: ValueScale
        var at: Double
        var fraction: Double
    }

    var points: [Point]
    var grabbed: Point
    /// The grabbed point's lane on the timeline when the drag began.
    var rect: CGRect
    /// How far they can go in time, no further than the points that stay,
    /// and up, each staying in its lane.
    var range: ClosedRange<Double>
    var lift: ClosedRange<Double>
    var gesture: String
    var by = 0.0
    var up = 0.0
    var moved = false
    /// The point to select alone if the press turns out to be a click.
    var collapse: UInt64?
    /// Where the song's tempo steps among them are, which go from bar line
    /// to bar line and never onto beat 0, and whether the opening step at
    /// beat 0 is one, which keeps its place; nil without tempo steps.
    var tempo: (at: [Double], opening: Bool)?
}

/// A segment of a lane bent by dragging: the point it follows, whose
/// `shape` it writes.
private struct BendDrag {
    var key: UInt64
    /// The segment's ends on the timeline when the drag began.
    var from: CGPoint
    var to: CGPoint
    var gesture: String
    var shape: Double
    var moved = false
}

/// A marker dragged along the ruler.
private struct MarkerDrag {
    var key: UInt64
    var startX: CGFloat
    /// Where it was when the press began, and where it is shown now.
    var origin: Double
    var at: Double
    var gesture: String
    var moved = false
}

/// A marker shown ahead of the host, as a dragged point is.
private struct HeldMarker {
    var at: Double
    var until: CFTimeInterval?
}

/// An item chosen from the marker strip's menu, with the marker it was on
/// or the beat that was clicked.
private final class MarkerChoice: NSObject {
    let action: ContextMenu.MarkerAction
    let marker: UInt64?
    let beat: Double

    init(action: ContextMenu.MarkerAction, marker: UInt64?, beat: Double) {
        self.action = action
        self.marker = marker
        self.beat = beat
    }
}

private enum Drag {
    /// A loop being dragged out in the ruler.
    case loop(anchor: CGFloat, region: (start: Double, length: Double)?)
    case slider(SliderDrag)
    case clips(ClipDrag)
    case trim(TrimDrag)
    case noteTrim(NoteTrimDrag)
    case fade(FadeDrag)
    case reorder(ReorderDrag)
    case points(PointsDrag)
    case bend(BendDrag)
    case marker(MarkerDrag)
    /// A row's lower edge, dragged to make it taller or shorter.
    case height(HeightDrag)
    /// A span of beats across rows, which selects them.
    case time(TimeDrag)
    /// A rectangle that selects the points of the lanes shown it holds;
    /// with those selected before it when Shift was held.
    case marquee(origin: CGPoint, now: CGPoint, base: Set<UInt64>)
}

/// A row's lower edge being dragged: the rows it sets, every row's with
/// Option, from the height of the row pressed.
/// A span of beats dragged out in the clear of the timeline, over the rows
/// it crosses, or in the ruler, over every track.
private struct TimeDrag {
    /// The beat the drag holds still: where it was pressed, on the grid.
    var anchor: Double
    var startX: CGFloat
    var startY: CGFloat
    /// The rows it keeps: none for every track, from the ruler, or a
    /// selection's own while Shift extends it. Nil takes them from the rows
    /// the drag crosses.
    var rows: [RowID]?
    var moved: Bool
}

private struct HeightDrag {
    var rows: [RowID]
    var startY: CGFloat
    var from: CGFloat
    /// The heights the rows had, which Escape puts back.
    var before: [(row: RowID, height: CGFloat?)]
    /// The height last given, once the drag has moved.
    var shown: CGFloat?
}

/// An item chosen from a header's context menu, with the row it was on.
private final class RowChoice: NSObject {
    let row: RowID
    let action: ContextMenu.RowAction

    init(row: RowID, action: ContextMenu.RowAction) {
        self.row = row
        self.action = action
    }
}

/// An item chosen from a clip's context menu.
private final class ClipChoice: NSObject {
    let action: ContextMenu.ClipAction

    init(action: ContextMenu.ClipAction) {
        self.action = action
    }
}

/// A parameter chosen from the menu that adds a lane.
private final class LaneChoice: NSObject {
    let row: RowID
    let param: String

    init(row: RowID, param: String) {
        self.row = row
        self.param = param
    }
}

/// The arrangement: a ruler with the loop brace, sections, the person's
/// markers and bars; a header
/// for each track, return and the master; and the tracks' clips on a timeline.
/// It draws the host's arrangement and eases to each new revision, lighting
/// up what an agent's or an external change touched. The person edits here:
/// levels, mute and solo in the headers, clips on the timeline, and the points
/// of the automation lanes that fold out under a row. Each edit is shown at
/// once and sent to the host, whose song the view then follows.
final class ArrangementView: NSView, NSTextFieldDelegate {
    private static let moveTime: CFTimeInterval = 0.3
    private static let glowTime: CFTimeInterval = 1.8
    /// How near a clip's end a press resizes it, in points.

    private let model: SongModel
    private var layout = TimelineLayout()
    private var rows: [RowID: RowVisual] = [:]
    private var clips: [UInt64: ClipVisual] = [:]
    /// The clips' keys in order, oldest first: the order they are drawn in.
    /// Kept from frame to frame, since sorting a thousand clips costs more
    /// than drawing them.
    private var clipOrder: [UInt64] = []
    private var glows: [GlowKey: Glow] = [:]
    private var link: CADisplayLink?
    private let playheadView = PlayheadView()
    private var fitted = false
    private var drag: Drag?
    private var held: [Slider: Held] = [:]
    /// The tracks whose sends are shown.
    private var unfolded: Set<UInt64> = []
    /// The groups whose tracks are folded away under them.
    private var foldedGroups: Set<UInt64> = []
    private var heldPoints: [UInt64: HeldPoint] = [:]
    private var heldShapes: [UInt64: HeldShape] = [:]
    private var renaming: (row: RowID, field: NSTextField)?
    /// The marker whose text is being typed, in a field at its flag.
    private var noting: (marker: UInt64, field: NSTextField)?
    private var heldMarkers: [UInt64: HeldMarker] = [:]
    /// When AppKit last asked for a context menu, so that a Control-click it
    /// handled is not handled again.
    private var contextMenuEvent: TimeInterval?
    /// The tracks drawn armed, to place the rows again when they change.
    private var shownArmed: Set<UInt64> = []
    /// The stop button was pressed while playing: scroll to the beginning
    /// when play has stopped.
    private var beginningPending = false
    private var dropTarget: DropTarget?
    /// Where a dragged device or effect would land, lit: a row, or for an
    /// instrument the new track under the tracks.
    private var deviceDrop: DeviceDrop?
    /// The file being dragged over the view and its length, in seconds for an
    /// audio file and in beats for a MIDI file, read once for the outline of
    /// the clip it would make.
    private var dropFile: (path: String, seconds: Double?, beats: Double?)?
    /// The audio clip under the pointer, which shows its fades' handles.
    private var hoverClip: UInt64?
    /// The automation segment under the pointer, by the point it follows:
    /// lit, since a drag bends it.
    private var hoverSegment: UInt64?
    private var measuring: Measuring?

    init(model: SongModel) {
        self.model = model
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        addSubview(playheadView)
        playheadView.isHidden = true
        show(model.arrangement, animated: false)
        model.onUpdate = { [weak self] update in self?.apply(update) }
        model.onTransport = { [weak self] in self?.transportChanged() }
        model.onBeginning = { [weak self] in self?.revealBeginning() }
        model.onZoom = { [weak self] zoom in self?.zoom(zoom) }
        model.onRefusal = { [weak self] in self?.revert() }
        model.onSelection = { [weak self] in self?.needsDisplay = true }
        model.onGrid = { [weak self] in self?.gridChosen() }
        gridChosen()
        model.onRename = { [weak self] row in self?.beginRename(row) }
        model.onMarkerText = { [weak self] marker in self?.beginMarkerText(marker) }
        model.onAutomation = { [weak self] in
            guard let self else { return }
            self.show(self.model.arrangement, animated: true)
        }
        model.onFocus = { [weak self] in
            guard let self else { return }
            self.window?.makeFirstResponder(self)
        }
        // An audio clip draws its file's waveform once the host has sent it.
        model.onWaveforms = { [weak self] in self?.needsDisplay = true }
        model.onMeasure = { [weak self] frames, then in self?.measure(frames: frames, then: then) }
        registerForDraggedTypes(
            [.fileURL, .string, NSPasteboard.PasteboardType(Browser.deviceType), NSPasteboard.PasteboardType(Browser.patchType), NSPasteboard.PasteboardType(Browser.rackType), NSPasteboard.PasteboardType(Browser.pluginType), NSPasteboard.PasteboardType(Browser.instrumentRackType), NSPasteboard.PasteboardType(DeviceChain.effectType)]
                + (DeviceChain.kinds + Browser.midiEffects + Browser.instruments).map { NSPasteboard.PasteboardType(Browser.deviceType + "." + $0) })
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        link?.invalidate()
        link = nil
        guard let window else { return }
        let link = displayLink(target: self, selector: #selector(tick(_:)))
        link.add(to: .main, forMode: .common)
        self.link = link
        window.makeFirstResponder(self)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        for area in trackingAreas { removeTrackingArea(area) }
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                                       owner: self))
    }

    /// Takes the grid chosen in the Grid menu, or the zoom's again.
    private func gridChosen() {
        layout.fixedGrid = model.timelineGrid.flatMap(PianoRollLayout.beats)
        needsDisplay = true
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        layout.size = newSize
        if !fitted, newSize.width > TimelineLayout.headerWidth {
            fitted = true
            layout.fit()
        }
        layout.clamp()
        needsDisplay = true
        cursorRectsChanged()
    }

    // MARK: Revisions

    private static func chain(_ effects: [EffectView]) -> String {
        effects.filter { !$0.bypass }.map { AgentMentions.readable($0.kind) }.joined(separator: " · ")
    }

    /// The clips whose place the person holds in a drag.
    private var draggedClips: Set<UInt64> {
        switch drag {
        case .clips(let d) where d.moved && !d.copy: Set(d.origin.keys)
        case .trim(let d): [d.clip.key]
        case .noteTrim(let d): [d.clip.key]
        case .fade(let d): [d.clip.key]
        default: []
        }
    }

    /// Takes a revision's arrangement as the target every row and clip eases to.
    private func show(_ a: Arrangement, animated: Bool) {
        let now = CACurrentMediaTime()
        let time = animated ? Self.moveTime : 0
        var liveRows = Set<RowID>()
        var liveClips = Set<UInt64>()
        let dragged = draggedClips
        var y: CGFloat = 0

        // A level eases to the host's value, unless the person holds it.
        func level(_ slider: Slider, from shown: Animated, to target: Double) -> Animated {
            if let hold = held[slider] {
                if hold.until != nil, abs(hold.value - target) < 1e-9 {
                    held[slider] = nil
                    return Animated(target)
                }
                return Animated(hold.value)
            }
            var shown = shown
            shown.move(to: target, at: now, over: time)
            return shown
        }

        // A point eases to the host's place, unless the person holds it.
        for lane in a.tracks.flatMap(\.lanes) + a.returns.flatMap(\.lanes) + a.master.lanes {
            for point in lane.points {
                if let hold = heldPoints[point.key], hold.until != nil,
                   abs(hold.at - point.at) < 1e-9, abs(hold.value - point.value) < 1e-9 {
                    heldPoints[point.key] = nil
                }
                if let hold = heldShapes[point.key], hold.until != nil, abs(hold.shape - point.shape) < 1e-9 {
                    heldShapes[point.key] = nil
                }
            }
        }

        for marker in a.markers {
            if let hold = heldMarkers[marker.key], hold.until != nil, abs(hold.at - marker.at) < 1e-9 {
                heldMarkers[marker.key] = nil
            }
        }

        /// The height of a row's own line: the person's, or its kind's.
        let paths = SongModel.rowPaths(of: a)
        func line(_ key: UInt64, _ kind: HeaderLayout.Kind) -> CGFloat {
            paths[key].flatMap { model.rowHeights[$0] } ?? HeaderLayout.defaultLine(kind)
        }

        /// How much taller a row is for its lanes, while they are shown.
        func lanesHeight(_ id: RowID, _ lanes: [LaneView]) -> CGFloat {
            HeaderLayout.extraHeight(lanes: model.showsAutomation ? lanes.count : nil)
        }

        func place(_ id: RowID, name: String, detail: String, color: NSColor?, mute: Bool, solo: Bool,
                   gain: Double, pan: Double, kind: HeaderLayout.Kind, line: CGFloat, height: CGFloat, sends: [SendView] = [],
                   depth: Int = 0, collapsed: Bool = false, armed: Bool = false, hasInput: Bool = false) {
            liveRows.insert(id)
            var row: RowVisual
            if let old = rows[id], !old.removing {
                row = old
                row.y.move(to: y, at: now, over: time)
                row.height.move(to: height, at: now, over: time)
            } else {
                var alpha = Animated(animated ? 0 : 1)
                alpha.move(to: 1, at: now, over: time)
                row = RowVisual(
                    name: name, detail: detail, color: color, kind: kind, y: Animated(y), height: Animated(height),
                    gain: Animated(gain), pan: Animated(pan), alpha: alpha
                )
            }
            row.name = name
            row.detail = detail
            row.color = color
            row.mute = mute
            row.solo = solo
            row.armed = armed
            row.hasInput = hasInput
            row.depth = depth
            row.collapsed = collapsed
            row.line = line
            row.gain = level(.gain(id), from: row.gain, to: gain)
            row.pan = level(.pan(id), from: row.pan, to: pan)
            if id.strip {
                var levels: [String: Animated] = [:]
                for send in sends {
                    // A new send rises from the bottom of its bar.
                    let shown = row.sends[send.to] ?? Animated(Fader.send.lowerBound)
                    levels[send.to] = level(.send(row: id, to: send.to), from: shown, to: send.gainDb)
                }
                // A send the person is dragging into being.
                for (slider, hold) in held {
                    if case .send(row: id, to: let to) = slider, levels[to] == nil { levels[to] = Animated(hold.value) }
                }
                row.sends = levels
            }
            rows[id] = row
        }

        // A group's row sits above the first of the tracks under it, with a
        // track's header, set in under the group it is in; folded, it hides
        // everything under it. A group with no tracks under it sits under
        // the tracks.
        var placedGroups = Set<UInt64>()
        func placeGroup(_ group: GroupView, depth: Int) {
            placedGroups.insert(group.key)
            let sends = unfolded.contains(group.key) ? a.returns.count : 0
            let own = line(group.key, .group)
            let height = own + HeaderLayout.extraHeight(sends: sends)
                + lanesHeight(.group(group.key), group.lanes)
            place(.group(group.key), name: group.name, detail: Self.chain(group.effects), color: model.color(of: group.key),
                  mute: group.mute, solo: group.solo, gain: group.gainDb, pan: group.pan,
                  kind: .group, line: own, height: height, sends: group.sends, depth: depth,
                  collapsed: foldedGroups.contains(group.key))
            y += height
        }
        /// Places the groups of a path, the outermost first, that are not
        /// placed yet; whether a fold among them hides what is under the
        /// last.
        func placePath(_ path: [GroupView]) -> Bool {
            var hidden = false
            for (depth, group) in path.enumerated() {
                if hidden {
                    placedGroups.insert(group.key)
                } else if !placedGroups.contains(group.key) {
                    placeGroup(group, depth: depth)
                }
                if foldedGroups.contains(group.key) { hidden = true }
            }
            return hidden
        }

        for track in a.tracks {
            let path = Array(model.groups(over: track.group).reversed())
            if placePath(path) { continue }
            let color = model.color(of: track.key)
            // A track in a muted group is as good as muted.
            let muted = track.mute || path.contains { $0.mute }
            let frozen = track.frozen
            let sends = unfolded.contains(track.key) ? a.returns.count : 0
            let own = line(track.key, .track)
            let height = own + HeaderLayout.extraHeight(sends: sends)
                + lanesHeight(.track(track.key), track.lanes)
            // A MIDI track's chain starts with its instrument, one of the
            // person's own by the name its manifest gives it.
            let chain = track.midi ? ([track.plugin?.name ?? (track.drumRack != nil ? "drum rack" : nil) ?? track.instrument ?? "no instrument"] + [Self.chain(track.effects)]).filter { !$0.isEmpty }.joined(separator: " · ")
                : Self.chain(track.effects)
            // A frozen track says so before its devices, which its file plays for.
            let detail = frozen ? (["frozen"] + [chain]).filter { !$0.isEmpty }.joined(separator: " · ") : chain
            place(.track(track.key), name: track.name, detail: detail, color: color,
                  mute: track.mute, solo: track.solo, gain: track.gainDb, pan: track.pan,
                  kind: .track, line: own, height: height, sends: track.sends, depth: path.count,
                  armed: model.isArmed(track: track.key), hasInput: track.input != nil || (track.midi && (track.instrument != nil || track.plugin != nil)))
            for clip in track.noteClips {
                liveClips.insert(clip.key)
                if var v = clips[clip.key], !v.removing {
                    v.title = clip.id
                    v.color = Theme.swatch(clip.shownColor)
                    v.muted = muted
                    v.frozen = frozen
                    v.active = clip.active
                    v.notes = clip
                    v.loop = clip.loopBeats
                    v.loopOffset = clip.loopOffsetBeats
                    v.line = own
                    if !dragged.contains(clip.key) {
                        v.at.move(to: clip.at, at: now, over: time)
                        v.length.move(to: clip.lengthBeats, at: now, over: time)
                        v.anchor.move(to: clip.at, at: now, over: time)
                        v.y.move(to: y, at: now, over: time)
                    }
                    clips[clip.key] = v
                } else {
                    var alpha = Animated(animated ? 0 : 1)
                    alpha.move(to: 1, at: now, over: time)
                    clips[clip.key] = ClipVisual(
                        title: clip.id, loop: clip.loopBeats, loopOffset: clip.loopOffsetBeats, color: Theme.swatch(clip.shownColor), muted: muted, frozen: frozen, active: clip.active,
                        at: Animated(clip.at), length: Animated(clip.lengthBeats), y: Animated(y), line: own, alpha: alpha,
                        notes: clip, anchor: Animated(clip.at)
                    )
                }
            }
            for clip in track.audio {
                liveClips.insert(clip.key)
                let shape = audioLayout(clip, in: a)
                if var v = clips[clip.key], !v.removing {
                    v.title = clip.sample
                    v.color = Theme.swatch(clip.shownColor)
                    v.muted = muted
                    v.frozen = frozen
                    v.active = clip.active
                    v.loop = clip.loopBeats
                    v.loopOffset = clip.loopOffsetBeats
                    v.line = own
                    if !dragged.contains(clip.key) {
                        v.audio = clip
                        v.at.move(to: shape.start, at: now, over: time)
                        v.length.move(to: shape.length, at: now, over: time)
                        v.anchor.move(to: shape.fileStart, at: now, over: time)
                        v.y.move(to: y, at: now, over: time)
                    }
                    clips[clip.key] = v
                } else {
                    var alpha = Animated(animated ? 0 : 1)
                    alpha.move(to: 1, at: now, over: time)
                    clips[clip.key] = ClipVisual(
                        title: clip.sample, loop: clip.loopBeats, loopOffset: clip.loopOffsetBeats, color: Theme.swatch(clip.shownColor), muted: muted, frozen: frozen, active: clip.active,
                        at: Animated(shape.start), length: Animated(shape.length), y: Animated(y), line: own, alpha: alpha,
                        audio: clip, anchor: Animated(shape.fileStart)
                    )
                }
            }
            y += height
        }
        for group in a.groups where !placedGroups.contains(group.key) {
            _ = placePath(Array(model.groups(over: group.key).reversed()))
        }
        y += TimelineLayout.busGap
        for bus in a.returns {
            let own = line(bus.key, .bus)
            let height = own + lanesHeight(.bus(bus.key), bus.lanes)
            place(.bus(bus.key), name: bus.name, detail: Self.chain(bus.effects), color: bus.color.map(Theme.swatch),
                  mute: bus.mute, solo: false, gain: bus.gainDb, pan: bus.pan, kind: .bus, line: own, height: height)
            y += height
        }
        let masterHeight = TimelineLayout.busHeight + lanesHeight(.master, a.master.lanes)
        place(.master, name: "Master", detail: Self.chain(a.master.effects), color: nil,
              mute: false, solo: false, gain: a.master.gainDb, pan: 0, kind: .master, line: TimelineLayout.busHeight,
              height: masterHeight)
        y += masterHeight

        // What is gone fades out, then is dropped.
        for id in rows.keys where !liveRows.contains(id) && rows[id]?.removing == false {
            rows[id]?.removing = true
            rows[id]?.alpha.move(to: 0, at: now, over: time)
        }
        for key in clips.keys where !liveClips.contains(key) && clips[key]?.removing == false {
            clips[key]?.removing = true
            clips[key]?.alpha.move(to: 0, at: now, over: time)
        }
        if !animated { dropRemoved(at: now) }
        if let renaming, !liveRows.contains(renaming.row) { endRename(commit: false) }
        if clips.count != clipOrder.count || !liveClips.isSubset(of: clipOrder) { clipOrder = clips.keys.sorted() }

        layout.contentHeight = y
        layout.beatsPerBar = a.barBeats
        layout.beatUnit = a.beatUnit
        layout.tempo = a.tempo
        layout.tempoMap = a.tempoMap
        layout.lengthBeats = a.lengthBeats
        layout.markersEnd = a.markers.map(\.at).max() ?? 0
        layout.clamp()
        needsDisplay = true
        link?.isPaused = false
        cursorRectsChanged()
    }

    private func apply(_ update: Update) {
        show(update.arrangement, animated: true)
        // The person watches their own edits happen; other changes are lit.
        if update.change.origin != .user {
            let glow = Glow(start: CACurrentMediaTime(), color: Theme.color(of: update.change.origin))
            for touch in update.touched {
                switch touch.part {
                case .track: glows[.row(.track(touch.key))] = glow
                case .group: glows[.row(.group(touch.key))] = glow
                case .return: glows[.row(.bus(touch.key))] = glow
                case .master: glows[.row(.master)] = glow
                case .clip: glows[.clip(touch.key)] = glow
                case .section: glows[.section(touch.key)] = glow
                case .marker: glows[.marker(touch.key)] = glow
                case .session: break
                }
            }
        }
        link?.isPaused = false
    }

    /// Puts back what was shown ahead of the host, after the host refused it.
    private func revert() {
        held.removeAll()
        heldPoints.removeAll()
        heldShapes.removeAll()
        heldMarkers.removeAll()
        switch drag {
        case .slider, .points, .bend, .trim, .noteTrim, .fade, .marker: drag = nil
        default: break
        }
        show(model.arrangement, animated: true)
    }

    /// Scrolls to the song's beginning for the stop button, now when the
    /// song is stopped, else once the host says play has stopped, so that
    /// the playhead's last frames do not scroll the view back.
    private func revealBeginning() {
        if model.transport.playing {
            beginningPending = true
        } else {
            beginningPending = false
            layout.reveal(0)
            needsDisplay = true
        }
    }

    private func transportChanged() {
        needsDisplay = true
        if beginningPending && !model.transport.playing { revealBeginning() }
        link?.isPaused = false
        // The arms are drawn in the headers, so a change of them places the
        // rows again.
        let armed = Set(model.transport.armed)
        if armed != shownArmed {
            shownArmed = armed
            show(model.arrangement, animated: false)
        }
    }

    private func dropRemoved(at now: CFTimeInterval) {
        // Most frames have nothing to drop.
        if rows.values.contains(where: { $0.removing && !$0.alpha.isRunning(at: now) }) {
            rows = rows.filter { !($0.value.removing && !$0.value.alpha.isRunning(at: now)) }
        }
        if clips.values.contains(where: { $0.removing && !$0.alpha.isRunning(at: now) }) {
            clips = clips.filter { !($0.value.removing && !$0.value.alpha.isRunning(at: now)) }
            clipOrder = clips.keys.sorted()
        }
    }

    // MARK: Frames

    @objc private func tick(_ link: CADisplayLink) {
        let now = CACurrentMediaTime()
        dropRemoved(at: now)
        glows = glows.filter { now - $0.value.start < Self.glowTime }
        // A level the host never took goes back to the host's.
        if held.values.contains(where: { $0.until.map { now > $0 } ?? false }) {
            held = held.filter { $0.value.until.map { now <= $0 } ?? true }
            show(model.arrangement, animated: true)
        }
        if heldPoints.values.contains(where: { $0.until.map { now > $0 } ?? false }) {
            heldPoints = heldPoints.filter { $0.value.until.map { now <= $0 } ?? true }
            needsDisplay = true
        }
        if heldShapes.values.contains(where: { $0.until.map { now > $0 } ?? false }) {
            heldShapes = heldShapes.filter { $0.value.until.map { now <= $0 } ?? true }
            needsDisplay = true
        }
        if heldMarkers.values.contains(where: { $0.until.map { now > $0 } ?? false }) {
            heldMarkers = heldMarkers.filter { $0.value.until.map { now <= $0 } ?? true }
            needsDisplay = true
        }
        var busy = stepMeasure(at: now) || !glows.isEmpty || held.values.contains { $0.until != nil }
            || heldPoints.values.contains { $0.until != nil } || heldShapes.values.contains { $0.until != nil }
            || heldMarkers.values.contains { $0.until != nil }
            || rows.values.contains {
                $0.y.isRunning(at: now) || $0.height.isRunning(at: now) || $0.gain.isRunning(at: now)
                    || $0.pan.isRunning(at: now) || $0.alpha.isRunning(at: now)
                    || $0.sends.values.contains { $0.isRunning(at: now) }
            }
            || clips.values.contains {
                $0.at.isRunning(at: now) || $0.length.isRunning(at: now) || $0.y.isRunning(at: now) || $0.alpha.isRunning(at: now)
                    || $0.anchor.isRunning(at: now)
            }
        if busy { needsDisplay = true }

        let playhead = model.playhead()
        if let playhead, playhead.playing {
            busy = true
            // Play rolls on past the end, and the view makes room for it.
            layout.playedBeats = max(model.transport.cue, playhead.beat)
            let before = layout.scroll
            layout.reveal(playhead.beat)
            if layout.scroll != before { needsDisplay = true }
            placePlayhead(at: playhead.beat)
            let shown = (playhead.beat * 4).rounded(.down) / 4
            if model.position != shown { model.position = shown }
        } else {
            playheadView.isHidden = true
            // Play was asked for and the audio thread has not started yet.
            if model.transport.playing { busy = true }
        }
        if !busy {
            needsDisplay = true
            link.isPaused = true
        }
    }

    // MARK: Measuring

    /// Scrolls and zooms through the song for `frames` frames, timing each
    /// draw, then reports the times.
    private func measure(frames: Int, then: @escaping @MainActor (DrawTimes) -> Void) {
        layout.fit()
        measuring = Measuring(frames: max(3, frames), left: max(3, frames), then: then)
        needsDisplay = true
        link?.isPaused = false
    }

    /// Moves the view for the next measured frame: a third of the run zooming
    /// in around the middle, a third scrolling through the song there, and a
    /// third zooming back out. True while a run goes on.
    private func stepMeasure(at now: CFTimeInterval) -> Bool {
        guard var m = measuring else { return false }
        if let last = m.last { m.times.intervals.append((now - last) * 1000) }
        m.last = now
        guard m.left > 0 else {
            measuring = nil
            layout.fit()
            needsDisplay = true
            m.then(m.times)
            return false
        }
        let third = max(1, m.frames / 3)
        let center = TimelineLayout.headerWidth + layout.lanesWidth / 2
        switch (m.frames - m.left) / third {
        case 0: layout.zoom(by: pow(8, 1 / CGFloat(third)), anchorX: center)
        case 1:
            // There and back, so that the last third zooms out from the middle.
            let span = max(0, layout.contentWidth - layout.lanesWidth)
            let step = 2 * span / CGFloat(third)
            layout.scroll.x += (m.frames - m.left) % third < third / 2 ? step : -step
            layout.scroll.y = layout.scroll.y == 0 ? 40 : 0
            layout.clamp()
        default: layout.zoom(by: pow(1 / 8, 1 / CGFloat(third)), anchorX: center)
        }
        m.left -= 1
        measuring = m
        needsDisplay = true
        return true
    }

    private func placePlayhead(at beat: Double) {
        let x = layout.x(beat)
        let top = TimelineLayout.barTop
        playheadView.isHidden = x < TimelineLayout.headerWidth || x > bounds.width
        playheadView.frame = CGRect(
            x: x.rounded() - PlayheadView.halfWidth, y: top,
            width: PlayheadView.halfWidth * 2 + 1, height: bounds.height - top
        )
    }

    // MARK: Zoom and scroll

    func zoom(_ zoom: Zoom) {
        let center = TimelineLayout.headerWidth + layout.lanesWidth / 2
        switch zoom {
        case .in: layout.zoom(by: 1.4, anchorX: center)
        case .out: layout.zoom(by: 1 / 1.4, anchorX: center)
        case .fit: layout.fit()
        }
        endRename(commit: true)
        needsDisplay = true
        cursorRectsChanged()
    }

    override func scrollWheel(with event: NSEvent) {
        if event.modifierFlags.contains(.command) || event.modifierFlags.contains(.option) {
            let x = convert(event.locationInWindow, from: nil).x
            layout.zoom(by: exp(event.scrollingDeltaY * 0.01), anchorX: max(x, TimelineLayout.headerWidth))
        } else {
            layout.scroll.x -= event.scrollingDeltaX
            layout.scroll.y -= event.scrollingDeltaY
            layout.clamp()
        }
        endRename(commit: true)
        needsDisplay = true
        cursorRectsChanged()
    }

    override func magnify(with event: NSEvent) {
        let x = convert(event.locationInWindow, from: nil).x
        layout.zoom(by: 1 + event.magnification, anchorX: max(x, TimelineLayout.headerWidth))
        needsDisplay = true
        cursorRectsChanged()
    }

    // MARK: What is where

    /// The header of a row, with its top at `top` in the view.
    private func header(_ id: RowID, _ row: RowVisual, top: CGFloat) -> HeaderLayout {
        let returns = model.arrangement.returns.count
        var sends = 0
        if id.strip, let key = id.key, unfolded.contains(key) { sends = returns }
        return HeaderLayout(kind: row.kind, top: top, line: row.line, sends: sends, folds: id.strip && returns > 0,
                            lanes: model.showsAutomation ? model.lanes(of: id).count : nil,
                            collapsed: row.collapsed, depth: row.depth)
    }

    /// The lanes shown under a row whose top is at `top`, each with its
    /// rectangle on the timeline.
    private func laneRects(_ id: RowID, _ row: RowVisual, top: CGFloat) -> [(lane: LaneView, rect: CGRect)] {
        guard model.showsAutomation else { return [] }
        let header = header(id, row, top: top)
        let x = TimelineLayout.headerWidth
        return model.lanes(of: id).enumerated().map { index, lane in
            (lane, CGRect(x: x, y: header.lane(index).minY, width: max(0, bounds.width - x), height: HeaderLayout.laneHeight - 1))
        }
    }

    /// The lane at a point of the timeline.
    private func lane(at p: CGPoint) -> (lane: LaneView, rect: CGRect)? {
        for (id, row) in rows {
            guard let frame = frame(of: id) else { continue }
            if let hit = laneRects(id, row, top: frame.top).first(where: { $0.rect.contains(p) }) { return hit }
        }
        return nil
    }

    /// Where a lane's points are, in the view: the host's, or the person's
    /// while they hold one.
    private func positions(_ lane: LaneView, in rect: CGRect) -> [(point: PointView, at: CGPoint)] {
        let scale = ValueScale(min: lane.min, max: lane.max, log: lane.log)
        return lane.points.map { point in
            let hold = heldPoints[point.key]
            return (point, CGPoint(x: layout.x(hold?.at ?? point.at), y: scale.y(hold?.value ?? point.value, in: rect)))
        }
    }

    /// The line of a lane's segment from a placed point to the next, as the
    /// places it passes after the first: held, straight, or the curve the
    /// person is giving it or the host has.
    private func curve(from a: (point: PointView, at: CGPoint), to b: (point: PointView, at: CGPoint)) -> [CGPoint] {
        if a.point.hold { return [CGPoint(x: b.at.x, y: a.at.y), b.at] }
        return TimelineLayout.curve(from: a.at, to: b.at, shape: heldShapes[a.point.key]?.shape ?? a.point.shape)
    }

    /// The segment under the pointer in a lane, by the point it follows and
    /// its ends: the pointer is on the line between two points and on
    /// neither, and the line can bend, being neither held nor level and
    /// wide enough to take hold of.
    private func segment(at p: CGPoint, in lane: LaneView, rect: CGRect) -> (point: PointView, from: CGPoint, to: CGPoint)? {
        let placed = positions(lane, in: rect)
        guard !placed.contains(where: { hypot($0.at.x - p.x, $0.at.y - p.y) <= 7 }) else { return nil }
        for (a, b) in zip(placed, placed.dropFirst()) {
            guard !a.point.hold, b.at.x - a.at.x >= 8, abs(b.at.y - a.at.y) >= 2, p.x > a.at.x, p.x < b.at.x else { continue }
            guard TimelineLayout.distance(p, toLineThrough: [a.at] + curve(from: a, to: b)) <= 5 else { return nil }
            return (a.point, a.at, b.at)
        }
        return nil
    }

    /// The top and height a row is settling at, in the view.
    private func frame(of id: RowID) -> (top: CGFloat, height: CGFloat)? {
        guard let row = rows[id], !row.removing else { return nil }
        return (layout.y(CGFloat(row.y.to)), CGFloat(row.height.to))
    }

    private func row(atY y: CGFloat) -> (id: RowID, header: HeaderLayout)? {
        for (id, row) in rows {
            guard let frame = frame(of: id), y >= frame.top, y < frame.top + frame.height else { continue }
            return (id, header(id, row, top: frame.top))
        }
        return nil
    }

    /// The place among the tracks of the track at a height of the view, or of
    /// the nearest one.
    private func trackIndex(atY y: CGFloat) -> Int {
        let tracks = model.arrangement.tracks
        for (index, track) in tracks.enumerated() {
            if let frame = frame(of: .track(track.key)), y < frame.top + frame.height { return index }
        }
        return max(0, tracks.count - 1)
    }

    /// A clip drawn in its track's line, whose top is at `top` and whose
    /// height is `line`.
    private func clipRect(at: Double, length: Double, top: CGFloat, line: CGFloat) -> CGRect {
        CGRect(x: layout.x(at), y: top + 2, width: max(2, CGFloat(length) * layout.pixelsPerBeat - 1),
               height: line - 5)
    }

    /// The height of a row's own line, as it is drawn.
    private func line(of id: RowID) -> CGFloat {
        rows[id]?.line ?? TimelineLayout.trackHeight
    }

    /// The height of a clip's title strip.
    private static let titleHeight: CGFloat = 14

    /// What a clip shows under its title: its notes or its file's waveform.
    private func body(of rect: CGRect) -> CGRect {
        CGRect(x: rect.minX, y: rect.minY + Self.titleHeight + 1, width: rect.width, height: max(0, rect.height - Self.titleHeight - 2))
    }

    /// An audio clip as it is drawn and dragged, in the arrangement shown or
    /// in a newer one.
    private func audioLayout(_ clip: AudioClipView, in a: Arrangement? = nil) -> AudioClipLayout {
        let a = a ?? model.arrangement
        let seconds = clip.file == 0 ? nil : a.files.first { $0.identity == clip.file }?.seconds
        return AudioClipLayout(clip, tempo: a.tempo, seconds: seconds)
    }

    /// Where a clip is in the order clips are drawn in: selected clips over
    /// the others, as a dragged clip should be, and newer clips over older.
    private func drawOrder(_ key: UInt64) -> (Int, UInt64) {
        (model.selectedClips.contains(key) ? 1 : 0, key)
    }

    /// The clip at a point: the one drawn on top, where clips overlap.
    private func clip(at p: CGPoint) -> (hit: ClipHit, rect: CGRect)? {
        var found: (hit: ClipHit, rect: CGRect)?
        func take(_ hit: ClipHit, _ rect: CGRect) {
            guard rect.contains(p), found.map({ drawOrder($0.hit.key) < drawOrder(hit.key) }) ?? true else { return }
            found = (hit, rect)
        }
        for track in model.arrangement.tracks {
            guard let frame = frame(of: .track(track.key)) else { continue }
            let line = line(of: .track(track.key))
            for clip in track.audio {
                let shape = audioLayout(clip)
                take(.audio(clip), clipRect(at: shape.start, length: shape.length, top: frame.top, line: line))
            }
            for clip in track.noteClips {
                take(.notes(clip), clipRect(at: clip.at, length: clip.lengthBeats, top: frame.top, line: line))
            }
        }
        return found
    }

    /// The points of the lanes shown that a rectangle of the timeline holds.
    private func pointKeys(in box: CGRect) -> [UInt64] {
        let grown = box.insetBy(dx: -3, dy: -3)
        var keys: [UInt64] = []
        for (id, row) in rows {
            guard let frame = frame(of: id) else { continue }
            for (lane, rect) in laneRects(id, row, top: frame.top) where rect.intersects(box) {
                keys += positions(lane, in: rect).filter { grown.contains($0.at) }.map(\.point.key)
            }
        }
        return keys
    }

    /// What of an audio clip a point is on: an edge, a fade's handle or the clip.
    private func part(of clip: AudioClipView, at p: CGPoint, in rect: CGRect) -> AudioClipLayout.Part {
        audioLayout(clip).part(at: p, in: body(of: rect))
    }

    /// Whether a point is on the end of a clip, where a drag trims a note clip.
    private func onResizeEdge(_ p: CGPoint, of rect: CGRect) -> Bool {
        rect.width >= 16 && p.x >= rect.maxX - TimelineLayout.resizeEdge
    }

    /// Whether a point is on the start of a clip, where a drag trims a note clip.
    private func onStartEdge(_ p: CGPoint, of rect: CGRect) -> Bool {
        rect.width >= 16 && p.x <= rect.minX + TimelineLayout.resizeEdge
    }

    /// Where the pointer becomes the resize cursor, so a trim is told from a
    /// move before the drag begins: a note clip's either edge, and an audio
    /// clip's edges and fade handles, of the clips in the lanes. These are cursor rects rather than a cursor set as the
    /// pointer moves: under the SwiftUI window a cursor set in `mouseMoved`
    /// is put back to the arrow at once, while the window keeps its cursor
    /// rects, as the dividers' and the panels' are kept.
    private func cursorRects() -> [CGRect] {
        let lanes = CGRect(x: TimelineLayout.headerWidth, y: TimelineLayout.rulerHeight, width: layout.lanesWidth, height: layout.lanesHeight)
        var rects: [CGRect] = []
        for track in model.arrangement.tracks {
            guard let frame = frame(of: .track(track.key)) else { continue }
            let line = line(of: .track(track.key))
            for clip in track.audio {
                let shape = audioLayout(clip)
                let rect = clipRect(at: shape.start, length: shape.length, top: frame.top, line: line)
                rects += shape.grabRects(in: body(of: rect), clip: rect)
            }
            for clip in track.noteClips {
                rects += TimelineLayout.edgeRects(of: clipRect(at: clip.at, length: clip.lengthBeats, top: frame.top, line: line), start: true, end: true)
            }
        }
        return rects.map { $0.intersection(lanes) }.filter { !$0.isEmpty }
    }

    override func resetCursorRects() {
        for rect in cursorRects() { addCursorRect(rect, cursor: .resizeLeftRight) }
        let headers = CGRect(x: 0, y: TimelineLayout.rulerHeight, width: HeaderLayout.width, height: layout.lanesHeight)
        for (_, header) in edges() {
            let rect = header.edge.intersection(headers)
            if !rect.isEmpty { addCursorRect(rect, cursor: .resizeUpDown) }
        }
    }

    /// The headers of the rows whose lower edge a drag resizes, as they
    /// settle: every row's but the master's.
    private func edges() -> [(id: RowID, header: HeaderLayout)] {
        rows.compactMap { id, row in
            guard let frame = frame(of: id) else { return nil }
            let header = header(id, row, top: frame.top)
            return header.resizable ? (id, header) : nil
        }
    }

    /// The row whose lower edge is at a point of the headers.
    private func edge(at p: CGPoint) -> (id: RowID, header: HeaderLayout)? {
        edges().first { $0.header.edge.contains(p) }
    }

    /// A press on a row's lower edge: a drag from it sets the row's height,
    /// every selected row's when it is selected, every row's with Option,
    /// and twice puts them back to their default.
    private func heightDown(_ id: RowID, _ header: HeaderLayout, at p: CGPoint, _ event: NSEvent) {
        let rows = model.resizedRows(from: id, every: event.modifierFlags.contains(.option)) { self.frame(of: $0) != nil }
        if event.clickCount == 2 {
            model.setRowHeight(nil, of: rows, keep: true)
            show(model.arrangement, animated: true)
            return
        }
        drag = .height(HeightDrag(rows: rows, startY: p.y, from: header.line,
                                  before: rows.map { ($0, model.rowHeight(of: $0)) }))
    }

    /// The clips' edges moved under the pointer: the window asks for the
    /// cursor rects again.
    private func cursorRectsChanged() {
        window?.invalidateCursorRects(for: self)
    }

    /// The rows of a row's kind in their order: the tracks, the groups or
    /// the returns.
    /// The tracks and groups as drawn, for a header dragged among them.
    private func rowDrop() -> RowDrop {
        let a = model.arrangement
        return RowDrop(tracks: a.tracks.map { ($0.key, $0.group) }, groups: a.groups.map { ($0.key, $0.group) },
                       folded: foldedGroups)
    }

    private func siblings(of row: RowID) -> [RowID] {
        switch row {
        case .track: model.arrangement.tracks.map { .track($0.key) }
        case .group: model.arrangement.groups.map { .group($0.key) }
        case .bus: model.arrangement.returns.map { .bus($0.key) }
        case .master: []
        }
    }

    // MARK: Mouse

    override func mouseDown(with event: NSEvent) {
        endRename(commit: true)
        window?.makeFirstResponder(self)
        if event.modifierFlags.contains(.control), event.timestamp != contextMenuEvent {
            // A click with Control held is a right click, when AppKit has not
            // already asked for the menu.
            if let menu = menu(for: event) { NSMenu.popUpContextMenu(menu, with: event, for: self) }
            return
        }
        let p = convert(event.locationInWindow, from: nil)
        if p.x < TimelineLayout.headerWidth {
            if p.y >= TimelineLayout.rulerHeight, let (id, header) = edge(at: p) {
                heightDown(id, header, at: p, event)
            } else if p.y >= TimelineLayout.rulerHeight {
                headerDown(at: p, event)
            }
        } else if p.y < TimelineLayout.loopStrip {
            drag = .loop(anchor: p.x, region: nil)
        } else if inMarkerStrip(p), markerDown(at: p, event) {
            // A marker took the press, or one was left there.
        } else if p.y >= TimelineLayout.rulerHeight, let hit = lane(at: p) {
            laneDown(hit.lane, rect: hit.rect, at: p, event)
        } else if p.y >= TimelineLayout.rulerHeight, let hit = clip(at: p) {
            clipDown(hit.hit, rect: hit.rect, at: p, event)
        } else {
            let free = model.free(event.modifierFlags)
            // Clips are pasted on the track whose lane was clicked last, or
            // on a group's first track.
            if let track = track(atLane: p) {
                model.cueTrack = track
            } else if p.y >= TimelineLayout.rulerHeight, let (id, _) = row(atY: p.y), case .group(let key) = id {
                if let first = model.tracks(under: key).first { model.cueTrack = first.key }
            }
            if event.clickCount == 2, let track = track(atLane: p) {
                // Twice on an empty part of a MIDI track: an empty note clip
                // in the grid step under the pointer. An audio track takes
                // its clips from files.
                if model.arrangement.tracks.first(where: { $0.key == track })?.midi == true {
                    model.addClip(to: track, at: layout.step(atX: p.x, free: free))
                }
                return
            }
            let beat = layout.target(atX: p.x, free: free)
            if event.modifierFlags.contains(.shift), let time = model.timeSelection {
                // With Shift, the selected beats reach to the pointer from
                // their far edge, on their own rows.
                let anchor = abs(beat - time.start) < abs(beat - time.end) ? time.end : time.start
                let d = TimeDrag(anchor: anchor, startX: p.x, startY: p.y, rows: time.rows, moved: true)
                drag = .time(d)
                selectTime(d, to: beat)
                return
            }
            // In the bar strip, on whatever its labels and ticks mark.
            let inBars = p.y >= TimelineLayout.barTop && p.y < TimelineLayout.timeTop
            model.locate(inBars ? layout.rulerTarget(atX: p.x, free: free) : beat)
            guard p.y >= TimelineLayout.rulerHeight else {
                // A drag along the ruler selects its beats on every track.
                drag = .time(TimeDrag(anchor: inBars ? layout.rulerTarget(atX: p.x, free: free) : beat, startX: p.x, startY: p.y, rows: [], moved: false))
                return
            }
            // A press in the clear selects nothing, and a drag from it the
            // beats it crosses on the rows it crosses, with the clips wholly
            // inside them.
            model.select(clips: [])
            model.select(marker: nil)
            drag = .time(TimeDrag(anchor: beat, startX: p.x, startY: p.y, rows: nil, moved: false))
        }
    }

    /// Selects the beats from a time drag's anchor to `beat`, on its rows or
    /// the rows from where it started to the pointer's height.
    private func selectTime(_ d: TimeDrag, to beat: Double, y: CGFloat? = nil) {
        let rows = d.rows ?? timeRows(from: d.startY, to: y ?? d.startY)
        let start = min(d.anchor, beat)
        let end = max(d.anchor, beat)
        guard end > start, d.rows != nil || !rows.isEmpty else {
            model.select(time: nil)
            return
        }
        model.select(time: TimeSelection(start: start, length: end - start, rows: rows))
    }

    /// The tracks and groups between two heights of the timeline, top to bottom.
    private func timeRows(from a: CGFloat, to b: CGFloat) -> [RowID] {
        let top = min(a, b)
        let bottom = max(a, b)
        return rows.sorted { $0.value.y.to < $1.value.y.to }.map(\.key).filter { id in
            switch id {
            case .track, .group: break
            case .bus, .master: return false
            }
            guard let frame = frame(of: id) else { return false }
            return frame.top <= bottom && frame.top + frame.height > top
        }
    }

    /// The rows a time selection is drawn on: its own, and the tracks and
    /// groups under its groups; nil for every track and group.
    private func timeRowsShown(_ time: TimeSelection) -> Set<RowID>? {
        guard !time.rows.isEmpty else { return nil }
        var shown = Set(time.rows)
        for case .group(let key) in time.rows {
            shown.formUnion(model.tracks(under: key).map { RowID.track($0.key) })
            shown.formUnion(model.groups(under: key).map { RowID.group($0) })
        }
        return shown
    }

    // MARK: Markers

    private static let markerFont = NSFont.systemFont(ofSize: 9.5, weight: .semibold)
    /// What each marker's text takes in its flag, measured once.
    private var markerWidths: [String: CGFloat] = [:]

    private func inMarkerStrip(_ p: CGPoint) -> Bool {
        p.x >= TimelineLayout.headerWidth && p.y >= TimelineLayout.markerTop && p.y < TimelineLayout.markerTop + TimelineLayout.markerStrip
    }

    /// Each marker's flag in the ruler's marker strip, in time order: the
    /// host's markers, each where the person holds it while it is dragged.
    private func markerFlags() -> [(marker: MarkerView, at: Double, rect: CGRect)] {
        let shown = model.arrangement.markers.map { (marker: $0, at: heldMarkers[$0.key]?.at ?? $0.at) }.sorted { $0.at < $1.at }
        if markerWidths.count > 512 { markerWidths.removeAll() }
        let widths: [CGFloat] = shown.map { item in
            let text = item.marker.text
            if text.isEmpty { return 0 }
            if let known = markerWidths[text] { return known }
            let width = ceil((text as NSString).size(withAttributes: [.font: Self.markerFont]).width)
            markerWidths[text] = width
            return width
        }
        let spans = TimelineLayout.markerSpans(xs: shown.map { layout.x($0.at).rounded() }, textWidths: widths)
        return zip(shown, spans).map { item, span in
            (item.marker, item.at, CGRect(x: span.lowerBound, y: TimelineLayout.markerTop + 2,
                                          width: span.upperBound - span.lowerBound, height: TimelineLayout.markerStrip - 3))
        }
    }

    private func marker(at p: CGPoint) -> (marker: MarkerView, at: Double, rect: CGRect)? {
        guard inMarkerStrip(p) else { return nil }
        let flags = markerFlags()
        return TimelineLayout.marker(atX: p.x, spans: flags.map { $0.rect.minX...$0.rect.maxX }).map { flags[$0] }
    }

    /// A press in the marker strip. On a marker it selects it, and a drag
    /// from there moves it; twice lets the person type what it says. Twice in
    /// the clear leaves a marker there, on the grid, and asks what it says.
    /// False for one press in the clear, which sets the start position as it
    /// does anywhere in the ruler.
    private func markerDown(at p: CGPoint, _ event: NSEvent) -> Bool {
        if let hit = marker(at: p) {
            model.select(marker: hit.marker.key)
            if event.clickCount == 2 {
                beginMarkerText(hit.marker.key)
            } else {
                drag = .marker(MarkerDrag(key: hit.marker.key, startX: p.x, origin: hit.at, at: hit.at, gesture: model.newGesture()))
            }
            needsDisplay = true
            return true
        }
        guard event.clickCount == 2 else { return false }
        model.addMarker(ask: true, at: layout.snapped(layout.beat(atX: p.x), free: model.free(event.modifierFlags)))
        return true
    }

    /// Lets the person type what a marker says, in a field at its flag. The
    /// song plays on under it, and the field follows the marker as the
    /// timeline scrolls.
    private func beginMarkerText(_ key: UInt64) {
        endRename(commit: true)
        guard let marker = model.arrangement.markers.first(where: { $0.key == key }) else { return }
        let field = NSTextField(string: marker.text)
        field.placeholderString = "What you hear"
        field.font = Self.smallFont
        field.isBordered = false
        field.focusRingType = .none
        field.drawsBackground = true
        field.backgroundColor = Theme.gray(0.08)
        field.textColor = Theme.text
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.delegate = self
        addSubview(field)
        noting = (key, field)
        placeMarkerField()
        window?.makeFirstResponder(field)
    }

    /// Keeps the field a marker's text is typed in at the marker's flag.
    private func placeMarkerField() {
        guard let (key, field) = noting else { return }
        guard let marker = model.arrangement.markers.first(where: { $0.key == key }) else {
            // The marker went while its text was typed.
            endRename(commit: false)
            return
        }
        // At the flag, and inside the timeline where the flag is near an edge.
        let width: CGFloat = 180
        let x = max(TimelineLayout.headerWidth, min(layout.x(heldMarkers[key]?.at ?? marker.at).rounded(), bounds.width - width))
        let frame = CGRect(x: x, y: TimelineLayout.markerTop, width: width, height: TimelineLayout.markerStrip)
        if field.frame != frame { field.frame = frame }
    }

    override func viewWillDraw() {
        super.viewWillDraw()
        placeMarkerField()
    }

    /// The track whose strip of clips is at a point of the timeline.
    private func track(atLane p: CGPoint) -> UInt64? {
        guard p.y >= TimelineLayout.rulerHeight, let (id, _) = row(atY: p.y), case .track(let key) = id,
              let frame = frame(of: id), p.y < frame.top + line(of: id) else { return nil }
        return key
    }

    private func headerDown(at p: CGPoint, _ event: NSEvent) {
        guard let (id, header) = row(atY: p.y), let row = rows[id] else {
            model.select(row: nil)
            return
        }
        let twice = event.clickCount == 2
        switch header.part(at: p) {
        case .laneRemove(let index):
            let lanes = model.lanes(of: id)
            if lanes.indices.contains(index) { model.edit(.laneRemove(lane: lanes[index].key)) }
        case .laneAdd:
            chooseLane(for: id, at: p)
        case .lane:
            model.select(row: id)
        case .mute:
            rows[id]?.mute.toggle()
            model.edit(.mute(row: id.row, on: !row.mute))
        case .arm:
            guard case .track(let key) = id else { return }
            if row.hasInput {
                model.arm(track: key, on: !row.armed)
            } else if model.arrangement.tracks.first(where: { $0.key == key })?.midi == true {
                // A MIDI track records the notes played through its instrument.
                model.refuse("\(row.name) has no instrument to record notes through. Drop a Synth, a Sampler or a sample on it first.")
            } else {
                // Nothing to arm yet: the input is chosen first.
                model.select(row: id)
                let items = model.inputMenu(track: key)
                let menu = menu(of: items, #selector(rowMenuAction(_:))) { RowChoice(row: id, action: $0) }
                let arm = self.header(id, row, top: layout.y(CGFloat(row.y.value(at: CACurrentMediaTime())))).arm
                menu.popUp(positioning: nil, at: CGPoint(x: arm.minX, y: arm.maxY), in: self)
            }
        case .solo:
            guard id.strip else { return }
            rows[id]?.solo.toggle()
            model.edit(.solo(row: id.row, on: !row.solo))
        case .fold:
            guard id.strip, let key = id.key else { return }
            // With Option, every track and group follows.
            let keys = event.modifierFlags.contains(.option) ? model.arrangement.tracks.map(\.key) + model.arrangement.groups.map(\.key) : [key]
            if unfolded.contains(key) { unfolded.subtract(keys) } else { unfolded.formUnion(keys) }
            show(model.arrangement, animated: true)
        case .members:
            guard case .group(let key) = id else { return }
            // With Option, every group follows.
            let keys = event.modifierFlags.contains(.option) ? model.arrangement.groups.map(\.key) : [key]
            if foldedGroups.contains(key) { foldedGroups.subtract(keys) } else { foldedGroups.formUnion(keys) }
            show(model.arrangement, animated: true)
        case .volume:
            beginSlider(.gain(id), from: row.gain.to, range: Fader.gain, perPoint: 0.25, step: 0.1,
                        resetTo: twice ? 0 : nil, at: p) { .gain(row: id.row, db: $0) }
        case .pan:
            beginSlider(.pan(id), from: row.pan.to, range: Fader.pan, perPoint: 0.01, step: 0.01,
                        resetTo: twice ? 0 : nil, at: p) { .pan(row: id.row, pan: $0) }
        case .send(let index):
            guard id.strip, model.arrangement.returns.indices.contains(index) else { return }
            let to = model.arrangement.returns[index].id
            if twice {
                // Back to no send.
                if row.sends[to] != nil { model.edit(.sendRemove(row: id.row, to: to)) }
                return
            }
            beginSlider(.send(row: id, to: to), from: row.sends[to]?.to ?? Fader.send.lowerBound, range: Fader.send,
                        perPoint: 0.5, step: 0.1, resetTo: nil, at: p) { .send(row: id.row, to: to, db: $0) }
        case .name, .body:
            // With Shift, a track or a group joins the selected rows, for
            // Group Tracks over several.
            if event.modifierFlags.contains(.shift), id.strip, model.selectedRow != nil, model.selectedRow != id {
                model.toggleSelection(row: id)
                needsDisplay = true
                return
            }
            model.select(row: id)
            if twice {
                // Twice on a header: its devices, in the detail panel, shown
                // if it was hidden. A name is typed from the context menu or
                // with ⌘R.
                model.showsDetail = true
                model.detail = .devices
                return
            }
            guard id != .master else { return }
            if id.strip {
                drag = .reorder(ReorderDrag(row: id, startY: p.y, from: 0, rows: rowDrop()))
            } else if let from = siblings(of: id).firstIndex(of: id) {
                drag = .reorder(ReorderDrag(row: id, startY: p.y, from: from))
            }
        }
        needsDisplay = true
    }

    private func beginSlider(_ slider: Slider, from value: Double, range: ClosedRange<Double>, perPoint: Double,
                             step: Double, resetTo: Double?, at p: CGPoint, edit: @escaping (Double) -> Edit) {
        if let resetTo {
            if value != resetTo { model.edit(edit(resetTo)) }
            return
        }
        drag = .slider(SliderDrag(
            slider: slider, edit: edit, value: value, shown: value, lastX: p.x, perPoint: perPoint,
            range: range, step: step, gesture: model.newGesture()
        ))
    }

    private func showLevel(_ slider: Slider, _ value: Double) {
        switch slider {
        case .gain(let id): rows[id]?.gain = Animated(value)
        case .pan(let id): rows[id]?.pan = Animated(value)
        case .send(let row, let to): rows[row]?.sends[to] = Animated(value)
        }
    }

    /// Offers the parameters of a row that have no lane yet.
    private func chooseLane(for id: RowID, at p: CGPoint) {
        let menu = NSMenu()
        let targets = model.laneTargets(of: id)
        if targets.isEmpty {
            menu.addItem(NSMenuItem(title: "Everything that can be automated here has a lane", action: nil, keyEquivalent: ""))
        }
        for target in targets {
            let item = NSMenuItem(title: target.label, action: #selector(addLane(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = LaneChoice(row: id, param: target.param)
            menu.addItem(item)
        }
        menu.popUp(positioning: nil, at: p, in: self)
    }

    @objc private func addLane(_ sender: NSMenuItem) {
        guard let choice = sender.representedObject as? LaneChoice else { return }
        model.edit(.laneAdd(row: choice.row.row, param: choice.param))
    }

    // MARK: Context menus

    /// A right click or a Control-click on a header selects the row and
    /// offers what can be done to it; on a clip, it selects the clip, or
    /// keeps a selection the clip is part of, and offers the clip
    /// operations. Elsewhere there is no menu.
    override func menu(for event: NSEvent) -> NSMenu? {
        endRename(commit: true)
        window?.makeFirstResponder(self)
        contextMenuEvent = event.timestamp
        let p = convert(event.locationInWindow, from: nil)
        if inMarkerStrip(p) {
            // On a marker, which it selects, or in the clear of the strip.
            let hit = marker(at: p)
            if let hit { model.select(marker: hit.marker.key) }
            needsDisplay = true
            let beat = layout.snapped(layout.beat(atX: p.x), free: model.free(event.modifierFlags))
            let items = ContextMenu.marker(onMarker: hit != nil, count: model.arrangement.markers.count)
            return menu(of: items, #selector(markerMenuAction(_:))) { MarkerChoice(action: $0, marker: hit?.marker.key, beat: beat) }
        }
        guard p.y >= TimelineLayout.rulerHeight else { return nil }
        if p.x < TimelineLayout.headerWidth {
            guard let (id, header) = row(atY: p.y), let row = rows[id] else { return nil }
            switch header.part(at: p) {
            case .lane, .laneRemove, .laneAdd: return nil
            default: break
            }
            // A row among several selected keeps them, for Color ▸ over all.
            if !model.isSelected(row: id) || model.menuRows(id).count < 2 { model.select(row: id) }
            needsDisplay = true
            // An audio track's Input submenu; a MIDI track has none.
            var inputs: [ContextMenu.Item<ContextMenu.RowAction>]?
            if case .track(let key) = id, model.arrangement.tracks.first(where: { $0.key == key })?.midi == false {
                inputs = model.inputMenu(track: key)
            }
            var frozen = false
            if case .track(let key) = id { frozen = model.arrangement.tracks.first { $0.key == key }?.frozen ?? false }
            // Move to Group: the groups it can go into, the one it is in checked.
            var groups: [ContextMenu.Item<ContextMenu.RowAction>]?
            if id.strip {
                let current: UInt64? = switch id {
                case .track(let key): model.arrangement.tracks.first { $0.key == key }?.group
                case .group(let key): model.arrangement.groups.first { $0.key == key }?.group
                default: nil
                }
                groups = ContextMenu.groups(model.groupChoices(for: id), current: current)
            }
            // A return without a color has none; a track or a group takes one by its place.
            var none = "Automatic"
            if case .bus = id { none = "No Color" }
            let colors = ContextMenu.colors(palette: Self.palette, chosen: model.menuRows(id).map(model.ownColor(of:)),
                                            none: none) { ContextMenu.RowAction.color($0) }
            var hasTracks = true
            if case .group(let key) = id { hasTracks = !model.tracks(under: key).isEmpty }
            // Output: where a return's sound goes, the master or a group.
            var outputs: [ContextMenu.Item<ContextMenu.RowAction>]?
            if case .bus(let key) = id {
                outputs = ContextMenu.outputs(model.outputChoices(for: key), current: model.arrangement.returns.first { $0.key == key }?.group)
            }
            let items = ContextMenu.row(kind: row.kind, muted: row.mute, soloed: row.solo, automationShown: model.showsAutomation, grouped: row.depth > 0, inputs: inputs, frozen: frozen, groups: groups, colors: colors, hasTracks: hasTracks, outputs: outputs)
            return menu(of: items, #selector(rowMenuAction(_:))) { RowChoice(row: id, action: $0) }
        }
        guard let hit = clip(at: p) else { return nil }
        let key = hit.hit.key
        if !model.selectedClips.contains(key) { model.select(clips: [key], focus: key) } else { model.select(clips: model.selectedClips, focus: key) }
        let editor: String
        switch hit.hit {
        case .audio: editor = "Audio Clip"
        case .notes: editor = "Notes"
        }
        let colors = ContextMenu.colors(palette: Self.palette, chosen: model.selectedClipColors, none: "Track Color") {
            ContextMenu.ClipAction.color($0)
        }
        // The tempo follows one audio clip at a time, and one is warped at a time.
        var follow: Bool?
        var warped = false
        if case .audio(let audio) = hit.hit, model.selectedClips.count == 1 {
            follow = !model.runningDaw
            warped = !audio.warp.isEmpty
        }
        let items = ContextMenu.clip(editor: editor, canSplit: model.canSplit, canJoin: model.canJoin,
                                     activates: model.clipsActivation == true, many: model.selectedClips.count > 1, colors: colors,
                                     follow: follow, warped: warped)
        return menu(of: items, #selector(clipMenuAction(_:))) { ClipChoice(action: $0) }
    }

    private func menu<Action: Equatable>(of items: [ContextMenu.Item<Action>], _ action: Selector,
                              _ choice: (Action) -> NSObject) -> NSMenu {
        let menu = NSMenu()
        var swatches: [(item: ContextMenu.Item<Action>, choice: NSObject)] = []
        // The swatches beside each other are one grid, as in Ableton's.
        func endSwatches() {
            guard !swatches.isEmpty else { return }
            let grid = SwatchGrid(swatches: swatches.map {
                (name: $0.item.title, color: Theme.rgb($0.item.swatch ?? 0), checked: $0.item.checked, choice: $0.choice)
            }) { [weak self] choice in
                let chosen = NSMenuItem()
                chosen.representedObject = choice
                _ = self?.perform(action, with: chosen)
            }
            let entry = NSMenuItem()
            entry.view = grid
            menu.addItem(entry)
            swatches = []
        }
        for item in items {
            if item.swatch != nil, let what = item.action {
                swatches.append((item, choice(what)))
                continue
            }
            endSwatches()
            guard let what = item.action else {
                menu.addItem(.separator())
                continue
            }
            let entry = NSMenuItem(title: item.title, action: item.enabled ? action : nil, keyEquivalent: item.key)
            entry.keyEquivalentModifierMask = item.command ? .command : []
            entry.target = self
            entry.representedObject = choice(what)
            entry.state = item.checked ? .on : .off
            entry.indentationLevel = item.indent
            if let children = item.children {
                entry.action = nil
                entry.submenu = self.menu(of: children, action, choice)
            }
            menu.addItem(entry)
        }
        endSwatches()
        return menu
    }

    /// The colors the song's palette has, by name, in the grid's order.
    private static let palette: [(name: String, rgb: UInt32)] = AAWCore.palette().map { ($0.name, $0.rgb) }

    @objc private func markerMenuAction(_ sender: NSMenuItem) {
        guard let choice = sender.representedObject as? MarkerChoice else { return }
        switch choice.action {
        case .add: model.addMarker(ask: true, at: choice.beat)
        case .rename:
            if let marker = choice.marker { beginMarkerText(marker) }
        case .delete:
            if let marker = choice.marker { model.edit(.markersRemove(markers: [marker])) }
        case .deleteAll: model.removeAllMarkers()
        }
    }

    @objc private func rowMenuAction(_ sender: NSMenuItem) {
        guard let choice = sender.representedObject as? RowChoice, let row = rows[choice.row] else { return }
        let id = choice.row
        switch choice.action {
        case .rename: beginRename(id)
        case .mute: model.edit(.mute(row: id.row, on: !row.mute))
        case .solo:
            if id.strip { model.edit(.solo(row: id.row, on: !row.solo)) }
        case .group: model.groupSelection()
        case .moveToGroup(let group): model.moveToGroup(id, group: group)
        case .output(let group):
            if case .bus(let key) = id { model.setOutput(bus: key, group: group) }
        case .ungroup: model.ungroupSelection()
        case .leaveGroup:
            switch id {
            case .track(let key): model.leaveGroup(track: key)
            case .group(let key): model.leaveGroup(group: key)
            case .bus, .master: break
            }
        case .automation: model.toggleAutomation()
        case .input(let choice):
            if case .track(let key) = id { model.setInput(track: key, choice) }
        case .freeze:
            if case .track(let key) = id { model.toggleFreeze(track: key) }
        case .color(let color): model.setColor(rows: model.menuRows(id), clips: [], color)
        case .colorTracks:
            if case .group(let key) = id { model.edit(.groupColorTracks(group: key)) }
        case .addTrack: model.addTrack()
        case .addMIDITrack: model.addTrack(midi: true)
        case .addReturn: model.addReturn()
        case .delete:
            if id != .master { model.edit(.remove(row: id.row)) }
        }
    }

    @objc private func clipMenuAction(_ sender: NSMenuItem) {
        guard let choice = sender.representedObject as? ClipChoice else { return }
        switch choice.action {
        case .edit:
            model.showsDetail = true
            model.detail = .clip
        case .cut: model.cutSelection(in: .clips)
        case .copy: model.copySelection(in: .clips)
        case .duplicate: model.duplicateSelection()
        case .split: model.splitSelection()
        case .join: model.joinSelection()
        case .activate: model.toggleClipsActive()
        case .color(let color): model.setColor(rows: [], clips: Array(model.selectedClips), color)
        case .loop: model.toggleLoop()
        case .delete: model.deleteSelection()
        case .followTempo: if let clip = model.selectedClips.first { model.followTempo(clip: clip) }
        case .warpToBeats: if let clip = model.selectedClips.first { model.warpToBeats(clip: clip) }
        case .unwarp: if let clip = model.selectedClips.first { model.edit(.audioWarpClear(clip: clip)) }
        }
    }

    /// A press in a lane: on a point it selects it and may drag the selected
    /// points, twice it removes it, with Option it changes whether it holds,
    /// and with Shift it adds it to the selection or takes it out; twice on
    /// the lane it adds a point there, on a segment between two points it
    /// bends the segment, and a drag in the clear selects the points a
    /// rectangle touches.
    private func laneDown(_ lane: LaneView, rect: CGRect, at p: CGPoint, _ event: NSEvent) {
        let near = positions(lane, in: rect)
            .map { (point: $0.point, distance: hypot($0.at.x - p.x, $0.at.y - p.y)) }
            .filter { $0.distance <= 7 }
            .min { $0.distance < $1.distance }
        let shift = event.modifierFlags.contains(.shift)
        let tempo = model.isTempo(lane)
        guard let near else {
            if event.clickCount == 2 {
                let scale = ValueScale(min: lane.min, max: lane.max, log: lane.log)
                // A tempo step lands on the bar line, where another lane's point lands on the grid.
                let free = model.free(event.modifierFlags)
                let at = tempo ? layout.snapped(layout.beat(atX: p.x), toBars: model.arrangement.barBeats, free: free)
                    : layout.snapped(layout.beat(atX: p.x), free: free)
                model.edit(.pointAdd(lane: lane.key, at: at, value: scale.value(atY: p.y, in: rect))) { [weak self] made in
                    self?.model.select(points: Set(made))
                }
            } else if let segment = segment(at: p, in: lane, rect: rect) {
                // The segment follows the pointer up or down into a curve.
                drag = .bend(BendDrag(key: segment.point.key, from: segment.from, to: segment.to, gesture: model.newGesture(),
                                      shape: heldShapes[segment.point.key]?.shape ?? segment.point.shape))
            } else {
                if !shift { model.select(points: []) }
                drag = .marquee(origin: p, now: p, base: shift ? model.selectedPoints : [])
            }
            return
        }
        let key = near.point.key
        if event.clickCount == 2 {
            model.edit(.pointsRemove(points: [key]))
            return
        }
        if event.modifierFlags.contains(.option) {
            model.select(points: [key])
            if tempo {
                model.refuse("A tempo step holds until the next one: a tempo that ramps is to come.")
            } else {
                model.edit(.pointSet(point: key, at: nil, value: nil, hold: !near.point.hold, shape: nil))
            }
            return
        }
        var selection = model.selectedPoints
        var collapse: UInt64?
        if shift {
            if selection.remove(key) == nil { selection.insert(key) }
            guard selection.contains(key) else {
                model.select(points: selection)
                return
            }
        } else if !selection.contains(key) {
            selection = [key]
        } else if selection.count > 1 {
            collapse = key
        }
        model.select(points: selection)
        // Every selected point moves with the grabbed one, each lane's no
        // further than the points of it that stay.
        let lanes = model.pointLanes()
        var moving: [PointsDrag.Point] = []
        var around: [UInt64: [(at: Double, moving: Bool)]] = [:]
        var steps: (at: [Double], opening: Bool)?
        for point in selection.sorted() {
            guard let of = lanes[point], let view = of.points.first(where: { $0.key == point }) else { continue }
            let scale = ValueScale(min: of.min, max: of.max, log: of.log)
            moving.append(PointsDrag.Point(key: point, scale: scale, at: view.at, fraction: scale.fraction(view.value)))
            if around[of.key] == nil { around[of.key] = of.points.map { ($0.at, selection.contains($0.key)) } }
            if model.isTempo(of) {
                var known = steps ?? ([], false)
                known.at.append(view.at)
                known.opening = known.opening || of.points.first?.key == point
                steps = known
            }
        }
        guard let grabbed = moving.first(where: { $0.key == key }) else { return }
        drag = .points(PointsDrag(
            points: moving, grabbed: grabbed, rect: rect,
            range: TimelineLayout.pointRange(Array(around.values)),
            lift: TimelineLayout.liftRange(moving.map(\.fraction)),
            gesture: model.newGesture(), collapse: collapse, tempo: steps
        ))
    }

    /// How far right an audio clip can be dragged: the song grows with it.
    private static let farBeats = 100_000.0

    private func clipDown(_ hit: ClipHit, rect: CGRect, at p: CGPoint, _ event: NSEvent) {
        let key = hit.key
        // An edge or a fade's handle is of one clip, which it selects alone.
        var grabbed = AudioClipLayout.Part.body
        // A note clip's start, or else its end.
        var edge: Bool?
        // With Option held the press copies, whichever part of the clip it is on.
        switch hit {
        case _ where event.modifierFlags.contains(.option): break
        case .audio(let clip): grabbed = part(of: clip, at: p, in: rect)
        case .notes:
            if onResizeEdge(p, of: rect) { edge = false } else if onStartEdge(p, of: rect) { edge = true }
        }
        model.cueTrack = nil
        if event.clickCount == 2 {
            // Twice on a clip: the clip's editor in the detail panel, shown
            // if it was hidden: an audio clip's settings or a note clip's
            // piano roll.
            model.select(clips: [key], focus: key)
            model.showsDetail = true
            model.detail = .clip
            return
        }
        var selection = model.selectedClips
        var collapse: UInt64?
        if event.modifierFlags.contains(.shift) {
            // Shift adds a clip to the selection, or takes it out.
            if selection.remove(key) == nil { selection.insert(key) }
            guard selection.contains(key) else {
                model.select(clips: selection)
                return
            }
        } else if !selection.contains(key) || grabbed != .body || edge != nil {
            selection = [key]
        } else if selection.count > 1 {
            collapse = key
        }
        // The detail panel shows the clip that was clicked.
        model.select(clips: selection, focus: key)
        if selection.count == 1 {
            switch hit {
            case .notes(let clip) where edge != nil:
                let start = edge == true
                drag = .noteTrim(NoteTrimDrag(clip: clip, start: start, beat: start ? clip.at : clip.at + clip.lengthBeats))
                return
            case .audio(let clip) where grabbed != .body:
                let shape = audioLayout(clip)
                switch grabbed {
                case .start: drag = .trim(TrimDrag(clip: clip, layout: shape, start: true, beat: shape.start))
                case .end: drag = .trim(TrimDrag(clip: clip, layout: shape, start: false, beat: shape.end))
                case .fadeIn: drag = .fade(FadeDrag(clip: clip, layout: shape, fadeIn: true, beats: shape.fadeIn))
                case .fadeOut: drag = .fade(FadeDrag(clip: clip, layout: shape, fadeIn: false, beats: shape.fadeOut))
                case .body: break
                }
                return
            default: break
            }
        }
        let placed = model.placedClips().filter { selection.contains($0.key) }
        let tracks = placed.map(\.track)
        guard let first = placed.map(\.at).min(), let top = tracks.min(), let bottom = tracks.max() else { return }
        // Not before the song; as far past its end as the drag goes, since
        // the end moves to hold what lands there (D130).
        drag = .clips(ClipDrag(
            start: p,
            origin: Dictionary(uniqueKeysWithValues: placed.map { ($0.key, ($0.at, $0.track)) }),
            range: min(0, -first)...Self.farBeats,
            rowRange: -top...max(0, model.arrangement.tracks.count - 1 - bottom),
            collapse: collapse
        ))
    }

    /// The beat a pointer at `x` means for an edge or a dropped clip: on the
    /// grid unless `free`, and not before the song. It may be past the song's
    /// end, which an audio clip takes with it.
    private func snappedBeat(atX x: CGFloat, free: Bool) -> Double {
        let raw = layout.beat(atX: x)
        let grid = layout.grid
        return max(0, free ? (raw * 1000).rounded() / 1000 : (raw / grid).rounded() * grid)
    }

    override func mouseDragged(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        switch drag {
        case .height(var d):
            let height = RowHeights.clamped(d.from + p.y - d.startY)
            guard height != d.shown else { return }
            d.shown = height
            drag = .height(d)
            model.setRowHeight(height, of: d.rows, keep: false)
            show(model.arrangement, animated: false)
        case .loop(let anchor, let region):
            let x = max(p.x, TimelineLayout.headerWidth)
            if abs(x - anchor) >= 3 || region != nil {
                drag = .loop(anchor: anchor, region: layout.loop(fromX: anchor, toX: x))
            }
        case .slider(var s):
            s.value = Fader.dragged(s.value, byX: p.x - s.lastX, perPoint: s.perPoint,
                                    fine: event.modifierFlags.contains(.shift), in: s.range)
            s.lastX = p.x
            let shown = Fader.stepped(s.value, step: s.step)
            if shown != s.shown {
                s.shown = shown
                s.moved = true
                held[s.slider] = Held(value: shown, until: nil)
                showLevel(s.slider, shown)
                model.drag(s.edit(shown), gesture: s.gesture)
            }
            drag = .slider(s)
        case .clips(var d):
            if !d.moved, hypot(p.x - d.start.x, p.y - d.start.y) < 3 { return }
            d.moved = true
            d.by = layout.move(byX: p.x - d.start.x, free: model.free(event.modifierFlags), within: d.range)
            d.rows = min(max(trackIndex(atY: p.y) - trackIndex(atY: d.start.y), d.rowRange.lowerBound), d.rowRange.upperBound)
            let copying = event.modifierFlags.contains(.option)
            if copying != d.copy {
                d.copy = copying
                // The clips go back while their copies are shown, and come with the drag after.
                drag = .clips(d)
                show(model.arrangement, animated: false)
            }
            if !d.copy {
                let tracks = model.arrangement.tracks
                for (key, origin) in d.origin {
                    // An audio clip's block starts its lead before its beat.
                    let lead = clips[key]?.audio.map { max(0, $0.leadBeats) } ?? 0
                    clips[key]?.at = Animated(origin.at + d.by - lead)
                    if tracks.indices.contains(origin.track + d.rows), let row = rows[.track(tracks[origin.track + d.rows].key)] {
                        clips[key]?.y = Animated(row.y.to)
                    }
                }
                for (key, origin) in d.origin {
                    // An audio clip's audio moves with it, and a note clip's notes.
                    if let audio = clips[key]?.audio { clips[key]?.anchor = Animated(audioLayout(audio).fileStart + d.by) }
                    if clips[key]?.notes != nil { clips[key]?.anchor = Animated(origin.at + d.by) }
                }
            }
            drag = .clips(d)
        case .trim(var d):
            let wanted = snappedBeat(atX: p.x, free: model.free(event.modifierFlags))
            let beat = d.start ? d.layout.start(draggedTo: wanted) : d.layout.end(draggedTo: wanted)
            if beat != d.beat {
                d.beat = beat
                d.moved = true
                // The audio stays where it is; the clip shows more or less of it.
                let (from, to) = d.start ? (beat, d.layout.end) : (d.layout.start, beat)
                clips[d.clip.key]?.at = Animated(from)
                clips[d.clip.key]?.length = Animated(to - from)
            }
            drag = .trim(d)
        case .noteTrim(var d):
            // On the grid or, with ⌘, off it; a grid step long at the
            // least. The notes stay where they are; the song's end moves to
            // hold a clip lengthened past it.
            let free = model.free(event.modifierFlags)
            let least = free ? 0.001 : layout.grid
            let (start, end) = (d.clip.at, d.clip.at + d.clip.lengthBeats)
            let wanted = snappedBeat(atX: p.x, free: free)
            let beat = d.start ? min(wanted, end - least) : max(wanted, start + least)
            if beat != d.beat, beat >= 0 {
                d.beat = beat
                d.moved = true
                let (from, to) = d.start ? (beat, end) : (start, beat)
                clips[d.clip.key]?.at = Animated(from)
                clips[d.clip.key]?.length = Animated(to - from)
            }
            drag = .noteTrim(d)
        case .fade(var d):
            let beat = layout.beat(atX: p.x)
            let tempo = model.arrangement.tempo
            let longest = AudioClipLayout.beats(ms: 10_000, tempo: tempo)
            let beats = min(d.fadeIn ? d.layout.fadeIn(draggedTo: beat) : d.layout.fadeOut(draggedTo: beat), longest)
            if beats != d.beats {
                d.beats = beats
                d.moved = true
                let ms = (AudioClipLayout.ms(beats: beats, tempo: tempo) * 10).rounded() / 10
                if d.fadeIn { clips[d.clip.key]?.audio?.fadeInMs = ms } else { clips[d.clip.key]?.audio?.fadeOutMs = ms }
            }
            drag = .fade(d)
        case .points(var d):
            // The grabbed point goes to the grid line under the pointer, or
            // with ⌘ anywhere, and to the height of it; the others as far.
            let free = model.free(event.modifierFlags)
            let bar = model.arrangement.barBeats
            // Tempo steps go from bar line to bar line, as far as the grabbed one does.
            let wanted = d.tempo != nil ? layout.snapped(layout.beat(atX: p.x), toBars: bar, free: free)
                : layout.snapped(layout.beat(atX: p.x), free: free)
            let range = d.tempo.map { TimelineLayout.tempoRange(d.range, steps: $0.at, opening: $0.opening, least: free ? 0.001 : bar) } ?? d.range
            let by = min(max(wanted - d.grabbed.at, range.lowerBound), range.upperBound)
            let reach = Double(d.rect.height - 2 * ValueScale.inset)
            let fraction = reach > 0 ? Double(d.rect.maxY - ValueScale.inset - p.y) / reach : d.grabbed.fraction
            let up = min(max(fraction - d.grabbed.fraction, d.lift.lowerBound), d.lift.upperBound)
            if by != d.by || up != d.up {
                d.by = by
                d.up = up
                d.moved = true
                var places: [PointPlace] = []
                for point in d.points {
                    let at = ((point.at + by) * 1000).rounded() / 1000
                    let value = point.scale.value(at: point.fraction + up)
                    heldPoints[point.key] = HeldPoint(at: at, value: value, until: nil)
                    places.append(PointPlace(point: point.key, at: at, value: value))
                }
                model.drag(.pointsSet(points: places), gesture: d.gesture)
            }
            drag = .points(d)
        case .bend(var d):
            // The curve comes to the pointer: the shape that takes the
            // segment through the pointer's place, to a hundredth and within
            // -1 to 1, which the ends of the lane reach; past the segment's
            // ends in time it keeps its bend.
            let t = Double((p.x - d.from.x) / (d.to.x - d.from.x))
            let along = min(max(Double((p.y - d.from.y) / (d.to.y - d.from.y)), 0.001), 0.999)
            if let shape = shapeThrough(t: t, along: along) {
                let bent = (shape * 100).rounded() / 100
                if bent != d.shape {
                    d.shape = bent
                    d.moved = true
                    heldShapes[d.key] = HeldShape(shape: bent, until: nil)
                    model.drag(.pointSet(point: d.key, at: nil, value: nil, hold: nil, shape: bent), gesture: d.gesture)
                }
            }
            drag = .bend(d)
        case .marker(var d):
            // The marker goes to the grid line under the pointer, or with ⌘
            // anywhere, as a point does.
            if !d.moved, abs(p.x - d.startX) < 3 { return }
            let at = layout.snapped(d.origin + Double((p.x - d.startX) / layout.pixelsPerBeat), free: model.free(event.modifierFlags))
            if at != d.at {
                d.at = at
                d.moved = true
                heldMarkers[d.key] = HeldMarker(at: at, until: nil)
                model.drag(.markerMove(marker: d.key, at: at), gesture: d.gesture)
            }
            drag = .marker(d)
        case .time(var d):
            if !d.moved, abs(p.x - d.startX) < 3, abs(p.y - d.startY) < 3 { return }
            d.moved = true
            drag = .time(d)
            selectTime(d, to: layout.target(atX: p.x, free: model.free(event.modifierFlags)), y: p.y)
        case .marquee(let origin, _, let base):
            drag = .marquee(origin: origin, now: p, base: base)
            let box = CGRect(x: min(origin.x, p.x), y: min(origin.y, p.y), width: abs(p.x - origin.x), height: abs(p.y - origin.y))
            model.select(points: base.union(pointKeys(in: box)))
        case .reorder(var r):
            if r.slot == nil, r.landing == nil, abs(p.y - r.startY) < 4 { return }
            if let rows = r.rows, let dragged = r.row.dropRow {
                // The gap the pointer is nearest, and the group by how far in it is.
                let middles = rows.entries.compactMap { frame(of: $0.row.id).map { $0.top + $0.height / 2 } }
                let slot = RowDrop.slot(at: p.y, middles: middles)
                r.landing = rows.landing(of: dragged, slot: slot, depth: RowDrop.depth(atX: p.x))
                r.slot = r.landing?.slot
            } else {
                // The gap the pointer is nearest: above the first row whose middle is below it.
                let rows = siblings(of: r.row).compactMap { frame(of: $0) }
                r.slot = rows.filter { $0.top + $0.height / 2 < p.y }.count
            }
            drag = .reorder(r)
        case nil:
            return
        }
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        let ended = drag
        drag = nil
        switch ended {
        case .height(let d):
            if d.shown != nil { model.saveRowHeights() }
        case .loop(let anchor, let region):
            if let region {
                model.setLoop(start: region.start, length: region.length)
            } else {
                // A click in the loop strip sets the start position like any other.
                model.locate(layout.target(atX: anchor, free: model.free(event.modifierFlags)))
            }
        case .slider(let s):
            model.endDrag()
            // The level stays as dragged until the host's song has it.
            if s.moved { held[s.slider]?.until = CACurrentMediaTime() + 1 }
        case .clips(let d):
            if d.moved, event.modifierFlags.contains(.option) {
                // Copies where the clips would have gone, which are then the selection.
                show(model.arrangement, animated: false)
                model.edit(.clipsCopy(clips: d.origin.keys.sorted(), by: d.by, rows: Int32(d.rows))) { [weak self] made in
                    if !made.isEmpty { self?.model.select(clips: Set(made)) }
                }
            } else if d.moved {
                model.edit(.clipsMove(clips: d.origin.keys.sorted(), by: d.by, rows: Int32(d.rows)))
            } else if let key = d.collapse {
                model.select(clips: [key])
            }
        case .trim(let d):
            // Sent when the drag ends, as a move is: each trim has the engine
            // prepare another part of the file.
            // The start dragged is where the sound starts; the clip's beat is
            // its lead after that, so the lead stays with the clip.
            if d.moved { model.edit(.audioTrim(clip: d.clip.key, start: d.start ? d.beat + d.layout.lead : nil, end: d.start ? nil : d.beat)) }
        case .noteTrim(let d):
            if d.moved { model.edit(.clipTrim(clip: d.clip.key, start: d.start ? d.beat : nil, end: d.start ? nil : d.beat)) }
        case .fade(let d):
            if d.moved {
                let ms = (AudioClipLayout.ms(beats: d.beats, tempo: model.arrangement.tempo) * 10).rounded() / 10
                model.edit(.audioFade(clip: d.clip.key, fadeInMs: d.fadeIn ? ms : nil, fadeOutMs: d.fadeIn ? nil : ms))
            }
        case .points(let d):
            model.endDrag()
            // The points stay as dragged until the host's song has them.
            if d.moved {
                for point in d.points { heldPoints[point.key]?.until = CACurrentMediaTime() + 1 }
            } else if let key = d.collapse {
                model.select(points: [key])
            }
        case .bend(let d):
            model.endDrag()
            // The bend stays as dragged until the host's song has it.
            if d.moved { heldShapes[d.key]?.until = CACurrentMediaTime() + 1 }
        case .marker(let d):
            model.endDrag()
            if d.moved {
                // The marker stays as dragged until the host's song has it.
                heldMarkers[d.key]?.until = CACurrentMediaTime() + 1
            } else {
                // A click on a marker: play starts from it.
                model.locate(min(d.origin, max(0, layout.lengthBeats - 0.001)))
            }
        case .time(let d):
            // Play and Paste start where the selection does, and Paste of
            // beats from other tracks lands from its first track down.
            if d.moved, let time = model.timeSelection {
                model.locate(time.start)
                if !time.rows.isEmpty, let first = model.tracks(of: time).first { model.cueTrack = first }
            }
        case .marquee:
            break
        case .reorder(let r):
            if let rows = r.rows, let dragged = r.row.dropRow {
                // Into a group, out of one, or to another place in its own.
                if let landing = r.landing, !rows.isStill(dragged, landing) {
                    model.edit(.place(row: r.row.row, index: UInt32(landing.index), group: landing.group))
                }
            } else if let slot = r.slot {
                // Taking the row out moves the gaps below it up by one.
                let index = slot > r.from ? slot - 1 : slot
                if index != r.from { model.edit(.move(row: r.row.row, index: UInt32(index))) }
            }
        case nil:
            return
        }
        needsDisplay = true
        link?.isPaused = false
    }

    override func mouseMoved(with event: NSEvent) {
        // The cursor is the cursor rects' (`resetCursorRects`); the pointer's
        // place only decides which audio clip shows its fades' handles and
        // which automation segment is lit for bending.
        let p = convert(event.locationInWindow, from: nil)
        var hover: UInt64?
        var segment: UInt64?
        if p.x >= TimelineLayout.headerWidth, p.y >= TimelineLayout.rulerHeight {
            if let hit = lane(at: p) {
                segment = self.segment(at: p, in: hit.lane, rect: hit.rect)?.point.key
            } else if case .audio(let clip)? = clip(at: p)?.hit {
                hover = clip.key
            }
        }
        if hover != hoverClip || segment != hoverSegment {
            hoverClip = hover
            hoverSegment = segment
            needsDisplay = true
        }
    }

    override func mouseExited(with event: NSEvent) {
        if hoverClip != nil || hoverSegment != nil {
            hoverClip = nil
            hoverSegment = nil
            needsDisplay = true
        }
    }

    /// Drops a drag that has sent nothing yet. True if there was one.
    private func cancelDrag() -> Bool {
        switch drag {
        case .clips, .trim, .noteTrim, .fade, .reorder, .loop, .marquee, .time:
            drag = nil
            show(model.arrangement, animated: true)
            return true
        case .height(let d):
            drag = nil
            for (row, height) in d.before { model.setRowHeight(height, of: [row], keep: false) }
            show(model.arrangement, animated: false)
            return true
        case .slider, .points, .bend, .marker, nil:
            return false
        }
    }

    // MARK: Dropped samples

    /// The height of the tracks and groups, among the rows: where a new
    /// track would go.
    private var tracksHeight: CGFloat {
        let ids = model.arrangement.tracks.map { RowID.track($0.key) } + model.arrangement.groups.map { RowID.group($0.key) }
        return ids.compactMap { rows[$0] }.filter { !$0.removing }.map { CGFloat($0.y.to + $0.height.to) }.max() ?? 0
    }

    /// The file a drag carries: a sample from the browser, or an audio or
    /// MIDI file from anywhere else, with its length when that is known.
    private func sample(of drag: NSDraggingInfo) -> (path: String, name: String, note: String?, seconds: Double?)? {
        if drag.draggingSource != nil, let sample = model.browser.dragged {
            return (sample.path, Browser.padName(of: sample), sample.rootNote, sample.seconds > 0 ? sample.seconds : nil)
        }
        let urls = drag.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
        guard let url = urls?.first, Browser.extensions.contains(url.pathExtension.lowercased()) || Self.isMIDI(url.path) else { return nil }
        // The file is read once for a drag, not at every move of it.
        if dropFile?.path != url.path {
            if Self.isMIDI(url.path) {
                dropFile = (url.path, nil, midiFileBeats(path: url.path, timeSignature: model.arrangement.timeSignature))
            } else {
                let file = try? AVAudioFile(forReading: url)
                let rate = file?.fileFormat.sampleRate ?? 0
                dropFile = (url.path, rate > 0 ? file.map { Double($0.length) / rate } : nil, nil)
            }
        }
        return (url.path, url.deletingPathExtension().lastPathComponent, nil, dropFile?.seconds)
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        draggingUpdated(sender)
    }

    /// Where a sample at a point would land: on the timeline as an audio
    /// clip at the grid line nearest the point, or with `free` off the grid;
    /// in the headers in a Sampler on a MIDI track, on another track's header
    /// as an audio clip at the start position, and under the tracks in a
    /// Sampler on a new MIDI track.
    private func landing(at p: CGPoint, free: Bool) -> DropTarget {
        var track: TrackView?
        if p.y >= TimelineLayout.rulerHeight, let (id, _) = row(atY: p.y), case .track(let key) = id {
            track = model.arrangement.tracks.first { $0.key == key }
        }
        if p.x < TimelineLayout.headerWidth {
            guard let track else { return .newSampler }
            return track.midi ? .sampler(track.key) : .clip(track: track.key, at: model.transport.cue)
        }
        let beat = snappedBeat(atX: p.x, free: free)
        // A MIDI track holds note clips only: an audio clip dropped on one
        // lands on a new track.
        guard let track, !track.midi else { return .newClip(at: beat) }
        return .clip(track: track.key, at: beat)
    }

    /// Where a MIDI file at a point would land: on a MIDI track's lane as a
    /// note clip there, elsewhere on the timeline on a new MIDI track, and in
    /// the headers or the ruler nowhere.
    private func midiLanding(at p: CGPoint, free: Bool) -> DropTarget? {
        guard p.x >= TimelineLayout.headerWidth, p.y >= TimelineLayout.rulerHeight else { return nil }
        let beat = snappedBeat(atX: p.x, free: free)
        if let (id, _) = row(atY: p.y), case .track(let key) = id, model.arrangement.tracks.first(where: { $0.key == key })?.midi == true {
            return .clip(track: key, at: beat)
        }
        return .newClip(at: beat)
    }

    static func isMIDI(_ path: String) -> Bool {
        ["mid", "midi"].contains(URL(fileURLWithPath: path).pathExtension.lowercased())
    }

    private func land(path: String, name: String, note: String?, on target: DropTarget) {
        if Self.isMIDI(path) {
            switch target {
            case .clip(let track, let at): model.importMIDI(path: path, to: track, at: at)
            case .newClip(let at): model.importMIDI(path: path, to: nil, at: at)
            case .sampler, .newSampler: break
            }
            return
        }
        switch target {
        case .sampler(let track): model.addSampler(path: path, name: name, note: note, to: track)
        case .newSampler: model.addSampler(path: path, name: name, note: note, to: nil)
        case .clip(let track, let at): model.addClip(path: path, name: name, note: note, to: track, at: at)
        case .newClip(let at): model.addClip(path: path, name: name, note: note, to: nil, at: at)
        }
    }

    /// Lands an audio or MIDI file at a point of the view, as a drag from
    /// the Finder that ends there does. False for another kind of file, or a
    /// MIDI file where it cannot land.
    @discardableResult
    func drop(file url: URL, at p: CGPoint) -> Bool {
        let name = url.deletingPathExtension().lastPathComponent
        if Self.isMIDI(url.path) {
            guard let target = midiLanding(at: p, free: false) else { return false }
            land(path: url.path, name: name, note: nil, on: target)
            return true
        }
        guard Browser.extensions.contains(url.pathExtension.lowercased()) else { return false }
        land(path: url.path, name: name, note: nil, on: landing(at: p, free: false))
        return true
    }

    /// Lands a device from the browser at a point of the view, as a drag
    /// that ends there does: on the row under it, or an instrument under
    /// the tracks on a new track. False where it cannot land.
    @discardableResult
    func drop(device: DraggedDevice, at p: CGPoint) -> Bool {
        guard let landing = deviceLanding(device.kind, at: p) else { return false }
        let row: RowID?
        if case .row(let r) = landing { row = r } else { row = nil }
        model.addBrowserDevice(device.kind, to: row, patch: device.patch, rack: device.rack)
        return true
    }

    /// The types a device dragged out of the browser carries, one of them
    /// at least.
    private static let deviceTypes: Set<NSPasteboard.PasteboardType> = Set(
        [Browser.deviceType, Browser.patchType, Browser.rackType, Browser.pluginType, Browser.instrumentRackType].map { NSPasteboard.PasteboardType($0) })

    /// The device being dragged from the browser: its kind, for a Synth
    /// patch the patch's name, and for a rack (kind "rack") or an
    /// instrument rack the rack's. The browser holds it from when the drag
    /// began, since the drag's data is not readable until it is let go.
    private func device(of sender: NSDraggingInfo) -> DraggedDevice? {
        guard sender.draggingSource != nil, let types = sender.draggingPasteboard.types,
              types.contains(where: { Self.deviceTypes.contains($0) || $0.rawValue.hasPrefix(Browser.deviceType + ".") }) else { return nil }
        return model.browser.draggedDevice
    }

    /// Where a device from the browser at a point lands: on the row under
    /// it, its header or its lane, when the row takes that kind; under the
    /// tracks, an instrument on a new track; nil elsewhere.
    private func deviceLanding(_ kind: String, at point: CGPoint) -> DeviceDrop? {
        guard point.y >= TimelineLayout.rulerHeight else { return nil }
        if let (row, _) = row(atY: point.y) {
            return model.canAddBrowserDevice(kind, to: row) ? .row(row) : nil
        }
        return model.isInstrumentKind(kind) && point.y >= TimelineLayout.rulerHeight + tracksHeight ? .newTrack : nil
    }

    /// The effect being dragged by its title out of the device panel, which
    /// the model holds from when the drag began.
    private func draggedEffect(of sender: NSDraggingInfo) -> UInt64? {
        guard sender.draggingSource != nil,
              sender.draggingPasteboard.types?.contains(NSPasteboard.PasteboardType(DeviceChain.effectType)) == true else { return nil }
        return model.draggedEffect
    }

    /// The row under a point, header or lane, where a dragged effect moves
    /// to, or with Option is copied to, and what it does there.
    private func effectLanding(_ effect: UInt64, at point: CGPoint, copying: Bool = NSEvent.modifierFlags.contains(.option)) -> (row: RowID, landing: EffectLanding)? {
        guard point.y >= TimelineLayout.rulerHeight, let row = row(atY: point.y)?.id,
              let landing = model.effectLanding(effect, on: row, copying: copying) else { return nil }
        return (row, landing)
    }

    /// Lets go of an effect dragged out of the device panel at a point of
    /// the view, as a drag that ends there does. False where it cannot land.
    @discardableResult
    func drop(effect: UInt64, at p: CGPoint, copying: Bool) -> Bool {
        guard let landing = effectLanding(effect, at: p, copying: copying) else { return false }
        model.dropEffect(effect, on: landing.row, copying: landing.landing == .copy)
        return true
    }

    /// Lights where a dragged device or effect would land.
    private func light(_ drop: DeviceDrop?) {
        guard drop != deviceDrop else { return }
        deviceDrop = drop
        needsDisplay = true
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        if let effect = draggedEffect(of: sender) {
            let landing = effectLanding(effect, at: convert(sender.draggingLocation, from: nil))
            light(landing.map { .row($0.row) })
            return landing.map { $0.landing == .copy ? .copy : .move } ?? []
        }
        if let device = device(of: sender) {
            let landing = deviceLanding(device.kind, at: convert(sender.draggingLocation, from: nil))
            light(landing)
            return landing == nil ? [] : .copy
        }
        guard let file = sample(of: sender) else { return [] }
        let p = convert(sender.draggingLocation, from: nil)
        let free = model.free(NSEvent.modifierFlags)
        let target = Self.isMIDI(file.path) ? midiLanding(at: p, free: free) : landing(at: p, free: free)
        if target != dropTarget {
            dropTarget = target
            needsDisplay = true
        }
        return target == nil ? [] : .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        dropTarget = nil
        dropFile = nil
        deviceDrop = nil
        needsDisplay = true
    }

    override func draggingEnded(_ sender: NSDraggingInfo) {
        light(nil)
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        light(nil)
        let point = convert(sender.draggingLocation, from: nil)
        if let effect = draggedEffect(of: sender) {
            guard let landing = effectLanding(effect, at: point) else { return false }
            model.dropEffect(effect, on: landing.row, copying: landing.landing == .copy)
            return true
        }
        if let device = device(of: sender) {
            return drop(device: device, at: point)
        }
        defer {
            dropTarget = nil
            dropFile = nil
            model.browser.dragged = nil
            needsDisplay = true
        }
        guard let sample = sample(of: sender), let target = dropTarget else { return false }
        land(path: sample.path, name: sample.name, note: sample.note, on: target)
        return true
    }

    // MARK: Keys

    override func keyDown(with event: NSEvent) {
        guard event.modifierFlags.intersection([.command, .control]).isEmpty else {
            super.keyDown(with: event)
            return
        }
        // The menus have most of these keys; this is for when they do not act.
        switch event.specialKey {
        case .delete?, .backspace?, .deleteForward?: model.deleteSelection()
        case .leftArrow?: nudge(by: -layout.grid, rows: 0)
        case .rightArrow?: nudge(by: layout.grid, rows: 0)
        case .upArrow?: nudge(by: 0, rows: -1)
        case .downArrow?: nudge(by: 0, rows: 1)
        case .carriageReturn?, .enter?: model.returnToStart()
        default:
            switch event.charactersIgnoringModifiers {
            case " ": model.togglePlay()
            case "l": model.toggleLoop()
            // Record the armed tracks, or end the take.
            case "r": model.toggleRecord()
            // Every row's automation lanes, as Ableton's A.
            case "a": model.toggleAutomation()
            // A marker where the song is playing; with Shift, one to name.
            case "m": model.addMarker()
            case "M": model.addMarker(ask: true)
            // Deactivate the selected clips, or activate them, as Ableton's 0.
            case "0": model.toggleClipsActive()
            case "\u{1b}":
                if !cancelDrag() {
                    model.select(clips: [])
                    model.select(points: [])
                    model.select(marker: nil)
                }
            default: super.keyDown(with: event)
            }
        }
    }

    override func selectAll(_ sender: Any?) {
        model.selectAllClips()
    }

    /// Moves the selected clips by a grid step or to the next track, if they
    /// stay after the song's start and on its tracks. A clip may pass the
    /// song's end, which moves to hold it.
    private func nudge(by: Double, rows: Int) {
        // The clips move; the beats selected around them stay behind.
        model.dropTimeSelection()
        let placed = model.placedClips().filter { model.selectedClips.contains($0.key) }
        let tracks = placed.map(\.track)
        guard let first = placed.map(\.at).min(), let top = tracks.min(), let bottom = tracks.max() else { return }
        guard first + by >= 0, top + rows >= 0, bottom + rows < model.arrangement.tracks.count else {
            NSSound.beep()
            return
        }
        model.edit(.clipsMove(clips: placed.map(\.key).sorted(), by: by, rows: Int32(rows)))
    }

    // MARK: Names

    /// Lets the person type a track's or a return's name where it is shown.
    private func beginRename(_ id: RowID) {
        endRename(commit: true)
        guard id != .master, let row = rows[id], let frame = frame(of: id) else { return }
        let name = header(id, row, top: frame.top).name
        let field = NSTextField(string: row.name)
        field.font = Self.nameFont
        field.isBordered = false
        field.focusRingType = .none
        field.drawsBackground = true
        field.backgroundColor = Theme.gray(0.08)
        field.textColor = Theme.text
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.delegate = self
        field.frame = CGRect(x: name.minX - 2, y: name.minY - 1, width: name.width + 4, height: 18)
        addSubview(field)
        renaming = (id, field)
        window?.makeFirstResponder(field)
    }

    private func endRename(commit: Bool) {
        if let (marker, field) = noting {
            // What a marker says, typed at its flag.
            noting = nil
            let text = field.stringValue
            field.delegate = nil
            field.removeFromSuperview()
            if window?.firstResponder !== self { window?.makeFirstResponder(self) }
            if commit { model.setMarkerText(marker, to: text.trimmingCharacters(in: .whitespacesAndNewlines)) }
            needsDisplay = true
        }
        guard let (row, field) = renaming else { return }
        renaming = nil
        let name = field.stringValue.trimmingCharacters(in: .whitespaces)
        field.delegate = nil
        field.removeFromSuperview()
        if window?.firstResponder !== self { window?.makeFirstResponder(self) }
        if commit, !name.isEmpty, name != rows[row]?.name {
            model.edit(.rename(row: row.row, to: name))
        }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(insertNewline(_:)): endRename(commit: true)
        case #selector(cancelOperation(_:)): endRename(commit: false)
        default: return false
        }
        return true
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        endRename(commit: true)
    }

    // MARK: Drawing

    private static let nameFont = NSFont.systemFont(ofSize: 12, weight: .semibold)
    private static let smallFont = NSFont.systemFont(ofSize: 10, weight: .regular)
    private static let numberFont = NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .regular)
    private static let clipFont = NSFont.systemFont(ofSize: 10, weight: .medium)
    private static let badgeFont = NSFont.systemFont(ofSize: 9, weight: .bold)

    private static func paragraph(_ alignment: NSTextAlignment) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        style.alignment = alignment
        return style
    }

    private static let styles: [NSTextAlignment: NSParagraphStyle] = [
        .left: paragraph(.left), .right: paragraph(.right), .center: paragraph(.center),
    ]

    /// One line of text, shortened with an ellipsis where it does not fit.
    private func text(_ string: String, in rect: CGRect, font: NSFont, color: NSColor, align: NSTextAlignment = .left) {
        guard rect.width > 4 else { return }
        // Text that fits is drawn from a line laid out once.
        if TextLines.shared.draw(string, in: rect, font: font, color: color, align: align) { return }
        (string as NSString).draw(
            with: rect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine],
            attributes: [.font: font, .foregroundColor: color, .paragraphStyle: Self.styles[align]!]
        )
    }

    private func fill(_ rect: CGRect, _ color: NSColor) {
        color.setFill()
        rect.fill(using: .sourceOver)
    }

    private func fill(rounded rect: CGRect, radius: CGFloat = 3, _ color: NSColor) {
        color.setFill()
        NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
    }

    private func clipped(to rect: CGRect, _ body: () -> Void) {
        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(rect: rect).addClip()
        body()
        NSGraphicsContext.restoreGraphicsState()
    }

    /// How lit a touched object still is, from 1 down to 0.
    private func glow(_ key: GlowKey, at now: CFTimeInterval) -> (level: CGFloat, color: NSColor)? {
        guard let g = glows[key] else { return nil }
        let level = 1 - (now - g.start) / Self.glowTime
        return level > 0 ? (CGFloat(level), g.color) : nil
    }

    private var loopShown: (region: LoopRegion, active: Bool)? {
        if case .loop(_, let region?) = drag {
            return (LoopRegion(start: region.start, length: region.length), true)
        }
        if let region = model.transport.loopRegion { return (region, true) }
        return model.idleLoop.map { ($0, false) }
    }

    override func draw(_ dirtyRect: NSRect) {
        let now = CACurrentMediaTime()
        defer {
            if measuring != nil { measuring?.times.draws.append((CACurrentMediaTime() - now) * 1000) }
        }
        let header = TimelineLayout.headerWidth
        let ruler = TimelineLayout.rulerHeight
        fill(bounds, Theme.background)
        let order = rows.sorted { $0.value.y.to < $1.value.y.to }

        clipped(to: CGRect(x: header, y: ruler, width: bounds.width - header, height: bounds.height - ruler)) {
            drawLanes(order, at: now)
            drawTimeSelection(order)
            drawCopies()
            drawMarquee()
        }
        clipped(to: CGRect(x: 0, y: ruler, width: header, height: bounds.height - ruler)) {
            for (id, row) in order { drawHeader(id, row, at: now) }
        }
        clipped(to: CGRect(x: header, y: 0, width: bounds.width - header, height: ruler)) {
            drawRuler(at: now)
            if let time = model.timeSelection {
                let x = layout.x(time.start)
                fill(CGRect(x: x, y: TimelineLayout.barTop, width: max(1, layout.x(time.end) - x),
                            height: TimelineLayout.rulerHeight - TimelineLayout.barTop), Theme.gray(1, 0.16))
            }
        }
        fill(CGRect(x: 0, y: 0, width: header, height: ruler), Theme.ruler)
        text("\(model.arrangement.tracks.count) tracks",
             in: CGRect(x: 12, y: ruler - 17, width: header - 24, height: 14), font: Self.smallFont, color: Theme.faintText)
        fill(CGRect(x: header - 1, y: 0, width: 1, height: bounds.height), Theme.separator)
        fill(CGRect(x: 0, y: ruler - 1, width: bounds.width, height: 1), Theme.separator)

        // Where a dragged file would land: in a MIDI track's header, in its
        // Sampler; on a lane as a clip; or under the tracks on a new track,
        // drawn as the header the new MIDI track would have, so that it is
        // told from the line across the timeline that a new audio track is.
        let under = max(ruler, layout.y(tracksHeight))
        switch dropTarget {
        case .sampler(let key):
            if let frame = frame(of: .track(key)) {
                let top = max(frame.top, ruler)
                fill(CGRect(x: 0, y: top, width: header - 1, height: frame.top + frame.height - 1 - top), Theme.insertion.withAlphaComponent(0.3))
            }
        case .newSampler:
            let band = CGRect(x: 0, y: under, width: header - 1, height: TimelineLayout.trackHeight - 1)
            fill(band, Theme.insertion.withAlphaComponent(0.3))
            fill(CGRect(x: 0, y: under - 1.5, width: header - 1, height: 2), Theme.insertion)
            if let name = dropName {
                text(name, in: CGRect(x: 12, y: under + 8, width: header - 24, height: 16), font: Self.nameFont, color: Theme.text)
                text("Sampler", in: CGRect(x: 12, y: under + 26, width: header - 24, height: 14), font: Self.smallFont, color: Theme.faintText)
            }
        case .clip(let key, let at):
            if let frame = frame(of: .track(key)) { drawDropped(at: at, top: frame.top, line: line(of: .track(key))) }
        case .newClip(let at):
            fill(CGRect(x: 0, y: under - 1.5, width: bounds.width, height: 2), Theme.insertion)
            drawDropped(at: at, top: under, line: TimelineLayout.trackHeight)
        case nil: break
        }

        // Where a dragged device or effect would land: the row lit, its
        // header more than its lane; an instrument under the tracks, the
        // header a new track would have.
        switch deviceDrop {
        case .row(let id):
            if let frame = frame(of: id) {
                let top = max(frame.top, ruler)
                let height = frame.top + frame.height - 1 - top
                if height > 0 {
                    fill(CGRect(x: 0, y: top, width: header - 1, height: height), Theme.insertion.withAlphaComponent(0.3))
                    fill(CGRect(x: header, y: top, width: bounds.width - header, height: height), Theme.insertion.withAlphaComponent(0.12))
                }
            }
        case .newTrack:
            fill(CGRect(x: 0, y: under, width: header - 1, height: TimelineLayout.trackHeight - 1), Theme.insertion.withAlphaComponent(0.3))
            fill(CGRect(x: 0, y: under - 1.5, width: header - 1, height: 2), Theme.insertion)
        case nil: break
        }

        // Where a dragged row would land.
        if case .reorder(let r) = drag, let rows = r.rows, let landing = r.landing {
            // Set in under the group it joins, at the group's depth.
            let frames = rows.entries.compactMap { frame(of: $0.row.id) }
            let slot = landing.slot
            if let y = slot < frames.count ? frames[slot].top : frames.last.map({ $0.top + $0.height }), y >= ruler {
                let x = 8 + CGFloat(landing.depth) * HeaderLayout.indent
                fill(CGRect(x: x, y: y - 1.5, width: bounds.width - x, height: 2), Theme.insertion)
                fill(CGRect(x: x, y: y - 4, width: 2, height: 8), Theme.insertion)
            }
        } else if case .reorder(let r) = drag, let slot = r.slot {
            let frames = siblings(of: r.row).compactMap { frame(of: $0) }
            if let y = slot < frames.count ? frames[slot].top : frames.last.map({ $0.top + $0.height }), y >= ruler {
                fill(CGRect(x: 0, y: y - 1.5, width: bounds.width, height: 2), Theme.insertion)
            }
        }
    }

    /// Where an Option-drag puts its copies: outlined, at the clips' length.
    private func drawCopies() {
        guard case .clips(let d) = drag, d.moved, d.copy else { return }
        let tracks = model.arrangement.tracks
        for (key, origin) in d.origin {
            guard let clip = clips[key], tracks.indices.contains(origin.track + d.rows),
                  let frame = frame(of: .track(tracks[origin.track + d.rows].key)) else { continue }
            // An audio clip's block starts its lead before its beat.
            let lead = clip.audio.map { max(0, $0.leadBeats) } ?? 0
            let rect = clipRect(at: origin.at + d.by - lead, length: clip.length.to, top: frame.top,
                                line: line(of: .track(tracks[origin.track + d.rows].key)))
            let shape = NSBezierPath(roundedRect: rect.insetBy(dx: 0.75, dy: 0.75), xRadius: 3, yRadius: 3)
            clip.color.withAlphaComponent(0.3).setFill()
            shape.fill()
            Theme.selectedClip.setStroke()
            shape.lineWidth = 1.5
            shape.stroke()
        }
    }

    /// The selected beats, lit on the rows they cover, with their edges.
    private func drawTimeSelection(_ order: [(key: RowID, value: RowVisual)]) {
        guard let time = model.timeSelection else { return }
        let shown = timeRowsShown(time)
        let x0 = layout.x(time.start)
        let width = max(1, layout.x(time.end) - x0)
        for (id, _) in order {
            switch id {
            case .track, .group: break
            case .bus, .master: continue
            }
            guard shown?.contains(id) ?? true, let frame = frame(of: id) else { continue }
            let rect = CGRect(x: x0, y: frame.top, width: width, height: frame.height)
            fill(rect, Theme.gray(1, 0.12))
            fill(CGRect(x: rect.minX, y: rect.minY, width: 1, height: rect.height), Theme.gray(1, 0.55))
            fill(CGRect(x: rect.maxX - 1, y: rect.minY, width: 1, height: rect.height), Theme.gray(1, 0.55))
        }
    }

    private func drawMarquee() {
        guard case .marquee(let origin, let now, _) = drag, origin != now else { return }
        let box = CGRect(x: min(origin.x, now.x), y: min(origin.y, now.y), width: abs(now.x - origin.x), height: abs(now.y - origin.y))
        fill(box, Theme.gray(1, 0.08))
        Theme.gray(1, 0.6).setStroke()
        NSBezierPath(rect: box.insetBy(dx: 0.5, dy: 0.5)).stroke()
    }

    /// The outline of the clip a dragged file would make: from its beat for
    /// its length, or for a bar when its length is not known.
    private func drawDropped(at beat: Double, top: CGFloat, line: CGFloat) {
        let beats = dropLength ?? layout.beatsPerBar
        let rect = clipRect(at: beat, length: beats, top: top, line: line)
        clipped(to: CGRect(x: TimelineLayout.headerWidth, y: TimelineLayout.rulerHeight,
                           width: bounds.width - TimelineLayout.headerWidth, height: bounds.height - TimelineLayout.rulerHeight)) {
            let shape = NSBezierPath(roundedRect: rect.insetBy(dx: 0.75, dy: 0.75), xRadius: 3, yRadius: 3)
            Theme.insertion.withAlphaComponent(0.25).setFill()
            shape.fill()
            Theme.insertion.setStroke()
            shape.lineWidth = 1.5
            shape.stroke()
        }
    }

    /// What the dragged file is called, as a new track would be named.
    private var dropName: String? {
        if let sample = model.browser.dragged { return Browser.padName(of: sample) }
        return dropFile.map { URL(fileURLWithPath: $0.path).deletingPathExtension().lastPathComponent }
    }

    /// The beats the dragged file would cover: a MIDI file's clip, or an
    /// audio file at its own tempo.
    private var dropLength: Double? {
        if model.browser.dragged == nil, let beats = dropFile?.beats { return beats }
        let seconds = model.browser.dragged.map(\.seconds) ?? dropFile?.seconds
        return seconds.flatMap { $0 > 0 ? $0 * model.arrangement.tempo / 60 : nil }
    }

    private func drawLanes(_ order: [(key: RowID, value: RowVisual)], at now: CFTimeInterval) {
        let header = TimelineLayout.headerWidth
        let ruler = TimelineLayout.rulerHeight
        let width = bounds.width - header
        for (_, row) in order {
            let y = layout.y(CGFloat(row.y.value(at: now)))
            let alpha = CGFloat(row.alpha.value(at: now))
            let color: NSColor = switch row.kind {
            case .track: Theme.lane
            case .group: Theme.groupLane
            case .bus, .master: Theme.busLane
            }
            fill(CGRect(x: header, y: y, width: width, height: CGFloat(row.height.value(at: now)) - 1), color.withAlphaComponent(alpha))
        }
        // Automation lanes are a shade darker than the row they belong to.
        var lanes: [(lane: LaneView, rect: CGRect, alpha: CGFloat)] = []
        for (id, row) in order {
            let alpha = CGFloat(row.alpha.value(at: now))
            for item in laneRects(id, row, top: layout.y(CGFloat(row.y.value(at: now)))) {
                fill(item.rect, Theme.automationLane.withAlphaComponent(alpha))
                lanes.append((item.lane, item.rect, alpha))
            }
        }

        // Grid: every bar, each beat a shade lighter, and the finer lines of
        // the grid once they have room.
        let grid = layout.drawnGrid
        let bar = layout.beatsPerBar
        let perBar = bar / grid
        let first = max(0, (layout.beat(atX: header) / grid).rounded(.down))
        let last = (layout.beat(atX: bounds.width) / grid).rounded(.up)
        if last >= first {
            for k in Int(first)...Int(last) {
                let beat = Double(k) * grid
                let onBar = perBar < 1 || k % Int(perBar.rounded()) == 0
                let onBeat = abs(beat / layout.beatUnit - (beat / layout.beatUnit).rounded()) < 1e-6
                fill(CGRect(x: layout.x(beat).rounded(), y: ruler, width: 1, height: bounds.height - ruler),
                     onBar ? Theme.barLine : onBeat ? Theme.beatLine : Theme.gridLine)
            }
        }
        // The transport bar shows what the grid is while it follows the zoom.
        if model.zoomGrid != layout.zoomGrid { model.zoomGrid = layout.zoomGrid }
        if let (region, active) = loopShown, active {
            fill(CGRect(x: layout.x(region.start), y: ruler,
                        width: CGFloat(region.length) * layout.pixelsPerBeat, height: bounds.height - ruler),
                 Theme.gray(1, 0.035))
        }

        // A group's lane shows its tracks' clips small, a strip a track.
        for (id, row) in order {
            guard case .group(let key) = id, let group = model.arrangement.groups.first(where: { $0.key == key }) else { continue }
            let top = layout.y(CGFloat(row.y.value(at: now)))
            drawOverview(of: group, in: CGRect(x: header, y: top + 2, width: width, height: row.line - 5),
                         alpha: CGFloat(row.alpha.value(at: now)))
        }

        // Selected clips over the others, as a dragged clip should be, and
        // newer clips over older.
        let selected = model.selectedClips
        for chosen in [false, true] {
            for key in clipOrder where selected.contains(key) == chosen {
                if let clip = clips[key] { drawClip(key, clip, selected: chosen, at: now) }
            }
        }
        for item in lanes { drawLane(item.lane, in: item.rect, alpha: item.alpha) }

        // The song's end, the next whole bar after its last sound: a thin
        // line, where the loop set to the whole song stops. The bars past it
        // are drawn as the bars before it, since a clip may be put there.
        let end = layout.x(layout.lengthBeats)
        if end >= header, end < bounds.width {
            fill(CGRect(x: end.rounded(), y: ruler, width: 1, height: bounds.height - ruler), Theme.gray(1, 0.25))
        }
        // A faint line under each marker, so what it marks is found below it.
        for flag in markerFlags() where flag.rect.minX >= header && flag.rect.minX <= bounds.width {
            let chosen = model.selectedMarker == flag.marker.key
            fill(CGRect(x: flag.rect.minX, y: ruler, width: 1, height: bounds.height - ruler),
                 Theme.marker.withAlphaComponent(chosen ? 0.5 : 0.22))
        }
        fill(CGRect(x: layout.x(model.transport.cue).rounded(), y: ruler, width: 1, height: bounds.height - ruler),
             Theme.cue.withAlphaComponent(0.85))
    }

    /// The clips of the tracks under a group drawn small in the group's
    /// lane, in their colors, so that a folded group still shows what it
    /// holds.
    private func drawOverview(of group: GroupView, in rect: CGRect, alpha: CGFloat) {
        let members = model.tracks(under: group.key)
        guard !members.isEmpty else { return }
        let strip = rect.height / CGFloat(members.count)
        for (index, track) in members.enumerated() {
            let muted = track.mute || model.groups(over: track.group).contains { $0.mute }
            let y = rect.minY + CGFloat(index) * strip
            var spans: [(at: Double, length: Double, active: Bool, color: String)] = track.noteClips.map {
                ($0.at, $0.lengthBeats, $0.active, $0.shownColor)
            }
            spans += track.audio.map { clip in
                let shape = audioLayout(clip)
                return (shape.start, shape.length, clip.active, clip.shownColor)
            }
            for span in spans {
                let x = layout.x(span.at)
                let w = max(2, CGFloat(span.length) * layout.pixelsPerBeat - 1)
                guard x + w >= rect.minX, x <= rect.maxX else { continue }
                let color = (muted ? Theme.gray(0.45) : Theme.swatch(span.color)).withAlphaComponent(0.55 * alpha)
                fill(CGRect(x: x, y: y + 1, width: w, height: max(1, strip - 2)),
                     span.active ? color : Theme.inactiveClip.withAlphaComponent(0.55 * alpha))
            }
        }
    }

    private func drawClip(_ key: UInt64, _ clip: ClipVisual, selected: Bool, at now: CFTimeInterval) {
        let alpha = CGFloat(clip.alpha.value(at: now))
        let rect = clipRect(at: clip.at.value(at: now), length: clip.length.value(at: now),
                            top: layout.y(CGFloat(clip.y.value(at: now))), line: clip.line)
        guard rect.maxX >= TimelineLayout.headerWidth, rect.minX <= bounds.width,
              rect.maxY >= TimelineLayout.rulerHeight, rect.minY <= bounds.height else { return }
        // A deactivated clip is gray and darker than a muted track's, as in
        // Ableton; a frozen track's clips are iced: the file plays in their place.
        let color = !clip.active ? Theme.inactiveClip : clip.muted ? Theme.gray(0.45) : clip.frozen ? Theme.frozen : clip.color
        let shape = NSBezierPath(roundedRect: rect, xRadius: 3, yRadius: 3)
        color.withAlphaComponent((selected ? 0.62 : 0.42) * alpha).setFill()
        shape.fill()
        clipped(to: rect) {
            // A title strip in the track's color over a dimmer body.
            let title = CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: Self.titleHeight)
            NSGraphicsContext.saveGraphicsState()
            shape.addClip()
            fill(title, color.withAlphaComponent(alpha))
            // Each wrap of a loop.
            for wrap in Self.wraps(of: clip, at: now) {
                let x = layout.x(wrap).rounded()
                fill(CGRect(x: x, y: title.maxY, width: 1, height: rect.height - title.height), Theme.gray(0, 0.35 * alpha))
                fill(CGRect(x: x - 2, y: title.maxY, width: 5, height: 2), Theme.gray(0, 0.55 * alpha))
            }
            NSGraphicsContext.restoreGraphicsState()
            if let audio = clip.audio {
                drawAudio(audio, of: clip, in: body(of: rect), alpha: alpha, handles: selected || hoverClip == key, at: now)
            } else if let notes = clip.notes {
                drawNotes(notes, of: clip, in: body(of: rect), alpha: alpha, at: now)
            }
            // The name is cut where the clip ends: a clip too narrow for a
            // few letters has none.
            if rect.width >= 16 {
                let label = clip.loop != nil ? "\(clip.title) ↻" : clip.title
                _ = TextLines.shared.draw(label, in: CGRect(x: rect.minX + 4, y: rect.minY, width: rect.width - 6, height: 13),
                                          font: Self.clipFont, color: Theme.gray(0.08, alpha), cuts: true)
            }
        }
        if selected {
            Theme.selectedClip.withAlphaComponent(alpha).setStroke()
            let outline = NSBezierPath(roundedRect: rect.insetBy(dx: 0.75, dy: 0.75), xRadius: 3, yRadius: 3)
            outline.lineWidth = 1.5
            outline.stroke()
        }
        if let (level, tint) = glow(.clip(key), at: now) {
            tint.withAlphaComponent(0.3 * level).setFill()
            shape.fill()
            tint.withAlphaComponent(level).setStroke()
            let outline = NSBezierPath(roundedRect: rect.insetBy(dx: 1, dy: 1), xRadius: 3, yRadius: 3)
            outline.lineWidth = 2
            outline.stroke()
        }
    }

    /// The beats inside a looped clip where its loop wraps, from its start:
    /// the first where the loop it starts into ends, each a loop later, as
    /// far as the clip goes.
    private static func wraps(of clip: ClipVisual, at now: CFTimeInterval) -> [Double] {
        guard let every = clip.loop, every > 0 else { return [] }
        // An audio clip's loop wraps from its beat, which its lead is drawn
        // before; a note clip's stays where it is in the song while its
        // start is dragged, as a trim of a looped clip's start leaves it.
        let start = clip.at.value(at: now) + (clip.audio.map { max(0, $0.leadBeats) } ?? 0)
        let origin = (clip.notes != nil ? clip.anchor.value(at: now) : start) - clip.loopOffset
        let end = clip.at.value(at: now) + clip.length.value(at: now)
        guard (end - start) / every <= 512 else { return [] }
        let first = origin + ((start - origin) / every + 1e-9).rounded(.down) * every + every
        return stride(from: first, to: end - 1e-9, by: every).map { $0 }
    }

    /// What a note clip shows under its title: its notes, each a bar from its
    /// start to its end or the clip's, from the lowest pitch at the bottom to
    /// the highest at the top, an octave at least. Notes outside the clip do
    /// not play and are not drawn; a looped clip's notes are drawn again at
    /// each wrap, cut at the loop's end, from as far into its loop as it
    /// starts, a note sounding there from the clip's start. While an edge is
    /// dragged the notes stay where they are, and the clip shows more or
    /// fewer of them.
    private func drawNotes(_ clip: NoteClipView, of visual: ClipVisual, in body: CGRect, alpha: CGFloat,
                           at now: CFTimeInterval) {
        let origin = visual.anchor.value(at: now)
        let start = visual.at.value(at: now) - origin
        let end = start + visual.length.value(at: now)
        let every = visual.loop.flatMap { $0 > 0 ? $0 : nil }
        let playing = every.map { every in clip.notes.filter { $0.at >= 0 && $0.at < every } }
            ?? clip.notes.filter { $0.at >= start - 1e-9 && $0.at < end }
        guard body.height >= 6, let low = playing.map(\.pitch).min(), let high = playing.map(\.pitch).max() else { return }
        let span = max(high - low + 1, 12)
        let bottom = Int32(Double(low + high) / 2 - Double(span) / 2 + 0.5)
        let row = (body.height - 4) / CGFloat(span)
        let ink = Theme.gray(0.08, 0.8 * alpha)
        // Each repetition: the clip once, or a loop at each wrap, from where
        // the loop it starts into began, the first and last cut off at the
        // clip's edges. Beats are from the clip's beat as it was.
        var repetitions: [(Double, Double)] = [(0, .infinity)]
        if let every {
            guard (end - start) / every <= 512 else { return }
            let first = -visual.loopOffset + ((start + visual.loopOffset) / every + 1e-9).rounded(.down) * every
            repetitions = stride(from: first, to: end - 1e-9, by: every).map { ($0, $0 + every) }
        }
        for (from, to) in repetitions {
            for note in playing {
                let a = max(from + note.at, start)
                let b = min(from + note.at + note.duration, to, end)
                guard b > a else { continue }
                let x = layout.x(origin + a)
                let right = layout.x(origin + b)
                let y = body.maxY - 2 - CGFloat(note.pitch - bottom + 1) * row
                fill(CGRect(x: x, y: y, width: max(right - x - 1, 1), height: max(row - 1, 1)), ink)
            }
        }
    }

    /// What an audio clip shows under its title: its file's waveform at the
    /// clip's level, the beats of the file's beat map, and its fades, with
    /// their handles when the clip is selected or under the pointer.
    private func drawAudio(_ audio: AudioClipView, of clip: ClipVisual, in body: CGRect, alpha: CGFloat, handles: Bool,
                           at now: CFTimeInterval) {
        guard body.height >= 8, let context = NSGraphicsContext.current?.cgContext else { return }
        let start = clip.at.value(at: now)
        let length = clip.length.value(at: now)
        let anchor = clip.anchor.value(at: now)
        let visible = CGRect(x: TimelineLayout.headerWidth, y: body.minY, width: bounds.width - TimelineLayout.headerWidth, height: body.height)
        let perBeat = audio.secondsPerBeat

        // Where the file plays along the beats of a repetition from `from`
        // on, `into` beats into the clip's loop: through the tempo's steps
        // for a clip at its own speed, through its markers for a warped one.
        let map = model.arrangement.tempoMap
        let warp = WarpMap(audio)
        // The song's beat of the clip's own beat, where it is dragged to.
        let clipBeat = anchor + (warp == nil ? audio.sourceStartSeconds / max(perBeat, 1e-9) : audio.at - audioLayout(audio).fileStart)
        let time = { (from: Double, into: Double) -> ClipTime in
            if let warp { return ClipTime(warp: warp, origin: from - (start - clipBeat) - into) }
            return ClipTime(map: map, beat: from, seconds: (start - anchor + into) * perBeat, secondsPerBeat: perBeat,
                            clipBeat: clipBeat, follows: audio.sourceBpm != nil)
        }

        // The file from where the clip starts in it, at the clip's level; a
        // looped clip's loop again from each wrap.
        if let wave = model.fileWaveform(audio.file), perBeat > 0 {
            let wraps = Self.wraps(of: clip, at: now)
            let edges = [start] + wraps + [start + length]
            context.setFillColor(Theme.waveform.withAlphaComponent(0.78 * alpha).cgColor)
            for (from, to) in zip(edges, edges.dropFirst()) {
                // The first repetition plays the file from as far into the loop as the clip starts.
                let into = from == start ? clip.loopOffset : 0
                for piece in time(from, into).pieces(from: from, to: to) {
                    let part = CGRect(x: layout.x(piece.from), y: body.minY, width: layout.x(piece.to) - layout.x(piece.from), height: body.height)
                    guard part.width > 0 else { continue }
                    let framesPerBeat = piece.secondsPerBeat * wave.framesPerSecond
                    let columns = wave.columns(
                        in: part, clippedTo: visible, fromFrame: piece.seconds * wave.framesPerSecond,
                        framesPerPoint: framesPerBeat / Double(layout.pixelsPerBeat), step: 1 / (window?.backingScaleFactor ?? 2),
                        gain: pow(10, audio.gainDb / 20)
                    )
                    context.fill(columns)
                }
            }
        } else {
            fill(CGRect(x: body.minX, y: body.midY.rounded(), width: body.width, height: 1), Theme.waveform.withAlphaComponent(0.3 * alpha))
        }

        // The file's beats, where its beat map has them: a tick at the foot of
        // the waveform, taller on a downbeat, once they are a few points apart.
        // A looped clip's are drawn across its first repetition.
        if let file = model.file(audio.file), file.beats.count > 1, perBeat > 0 {
            // The first repetition's, which plays the file from as far into the loop as the clip starts.
            let first = time(start, clip.loopOffset)
            let seconds = { (x: CGFloat) in first.seconds(atBeat: self.layout.beat(atX: x)) }
            let last = clip.loop.map { layout.x(start + min($0 - clip.loopOffset, length)) } ?? body.maxX
            let (from, to) = (seconds(max(body.minX, visible.minX)), seconds(min(last, visible.maxX)))
            let apart = CGFloat((file.beats[1].seconds - file.beats[0].seconds) / perBeat) * layout.pixelsPerBeat
            let every = apart >= 5
            if every || apart * 4 >= 5 {
                var ticks: [CGRect] = []
                var bars: [CGRect] = []
                // The first beat in view, by halving.
                var (low, high) = (0, file.beats.count)
                while low < high {
                    let mid = (low + high) / 2
                    if file.beats[mid].seconds < from { low = mid + 1 } else { high = mid }
                }
                for beat in file.beats[low...] {
                    guard beat.seconds <= to else { break }
                    let x = layout.x(first.beat(atSeconds: beat.seconds)).rounded()
                    if beat.downbeat {
                        bars.append(CGRect(x: x, y: body.maxY - 9, width: 1, height: 9))
                    } else if every {
                        ticks.append(CGRect(x: x, y: body.maxY - 4, width: 1, height: 4))
                    }
                }
                context.setFillColor(Theme.gray(1, 0.45 * alpha).cgColor)
                context.fill(ticks)
                context.setFillColor(Theme.gray(1, 0.85 * alpha).cgColor)
                context.fill(bars)
            }
        }

        // A warped clip's markers: a small mark at the top of the waveform
        // where each is, across its first repetition.
        if let warp, body.height >= 16 {
            let origin = clipBeat - clip.loopOffset
            let last = clip.loop.map { start + min($0 - clip.loopOffset, length) } ?? start + length
            let marks = NSBezierPath()
            for marker in warp.markers {
                let beat = origin + marker.beat
                guard beat >= start - 1e-9, beat <= last + 1e-9 else { continue }
                let x = layout.x(beat).rounded() + 0.5
                guard x >= visible.minX - 4, x <= visible.maxX + 4 else { continue }
                marks.move(to: CGPoint(x: x - 3, y: body.minY))
                marks.line(to: CGPoint(x: x + 3, y: body.minY))
                marks.line(to: CGPoint(x: x, y: body.minY + 4))
                marks.close()
            }
            Theme.waveform.withAlphaComponent(0.9 * alpha).setFill()
            marks.fill()
        }

        // The fades: what each takes away is shaded, under the curve it plays.
        let tempo = model.arrangement.tempo
        let shape = AudioClipLayout(
            start: start, end: start + length, fileStart: anchor, fileEnd: nil,
            fadeIn: min(AudioClipLayout.beats(ms: audio.fadeInMs, tempo: tempo), length),
            fadeOut: min(AudioClipLayout.beats(ms: audio.fadeOutMs, tempo: tempo), length)
        )
        let marks = shape.handles(in: body)
        let linear = audio.fadeCurve == "linear"
        for (edge, mark) in [(body.minX, marks.fadeIn.x), (body.maxX, marks.fadeOut.x)] where abs(mark - edge) >= 1.5 {
            // From silence at the clip's edge to full at the handle.
            let steps = max(2, min(48, Int(abs(mark - edge) / 3)))
            let points = (0...steps).map { i -> CGPoint in
                let t = Double(i) / Double(steps)
                return CGPoint(x: edge + (mark - edge) * CGFloat(t), y: body.maxY - body.height * CGFloat(AudioClipLayout.level(t, linear: linear)))
            }
            let taken = NSBezierPath()
            taken.move(to: CGPoint(x: edge, y: body.minY))
            for point in points { taken.line(to: point) }
            taken.close()
            Theme.gray(0, 0.4 * alpha).setFill()
            taken.fill()
            let curve = NSBezierPath()
            curve.move(to: points[0])
            for point in points.dropFirst() { curve.line(to: point) }
            curve.lineWidth = 1
            Theme.gray(1, 0.75 * alpha).setStroke()
            curve.stroke()
        }
        guard handles, body.width >= 16 else { return }
        let side = AudioClipLayout.handle
        for mark in [marks.fadeIn.x, marks.fadeOut.x] {
            // Kept inside the clip, where a fade of nothing would put it half out.
            let x = min(max(mark - side / 2, body.minX + 1), body.maxX - side - 1)
            let box = NSBezierPath(rect: CGRect(x: x, y: body.minY + 1, width: side, height: side))
            Theme.gray(0.95, alpha).setFill()
            box.fill()
            Theme.gray(0.1, alpha).setStroke()
            box.lineWidth = 1
            box.stroke()
        }
    }

    /// A lane's values over time: a line through its points, which holds the
    /// first value before the first point and the last after the last.
    private func drawLane(_ lane: LaneView, in rect: CGRect, alpha: CGFloat) {
        guard rect.maxY >= TimelineLayout.rulerHeight, rect.minY <= bounds.height else { return }
        let placed = positions(lane, in: rect)
        guard let first = placed.first, let last = placed.last else { return }
        clipped(to: rect) {
            let line = NSBezierPath()
            line.move(to: CGPoint(x: min(rect.minX, first.at.x), y: first.at.y))
            line.line(to: first.at)
            // The segment under the pointer, or the one being bent, is lit.
            var lit: NSBezierPath?
            var bending: UInt64?
            if case .bend(let d) = drag { bending = d.key }
            for (a, b) in zip(placed, placed.dropFirst()) {
                // A point that holds keeps its value until the next; a shaped
                // segment is the curve it plays, bent as the engine bends it.
                let through = curve(from: a, to: b)
                for place in through { line.line(to: place) }
                if a.point.key == bending || (bending == nil && a.point.key == hoverSegment) {
                    let path = NSBezierPath()
                    path.move(to: a.at)
                    for place in through { path.line(to: place) }
                    lit = path
                }
            }
            line.line(to: CGPoint(x: max(rect.maxX, last.at.x), y: last.at.y))
            line.lineWidth = 1.5
            line.lineJoinStyle = .round
            Theme.automation.withAlphaComponent(alpha).setStroke()
            line.stroke()
            if let lit {
                lit.lineWidth = 2.5
                lit.lineJoinStyle = .round
                lit.lineCapStyle = .round
                Theme.bend.withAlphaComponent(alpha).setStroke()
                lit.stroke()
            }
            // The value shows beside the one point selected, or the one grabbed.
            var named: UInt64?
            if case .points(let d) = drag { named = d.grabbed.key } else if model.selectedPoints.count == 1 { named = model.selectedPoints.first }
            for (point, at) in placed {
                let selected = model.selectedPoints.contains(point.key)
                let radius: CGFloat = selected ? 4.5 : 3
                let dot = NSBezierPath(ovalIn: CGRect(x: at.x - radius, y: at.y - radius, width: 2 * radius, height: 2 * radius))
                (selected ? Theme.selectedClip : Theme.automation).withAlphaComponent(alpha).setFill()
                dot.fill()
                guard selected else { continue }
                Theme.automation.withAlphaComponent(alpha).setStroke()
                dot.lineWidth = 1.5
                dot.stroke()
                guard point.key == named else { continue }
                // The selected point's value, beside it.
                let value = heldPoints[point.key]?.value ?? point.value
                let x = at.x + 80 > rect.maxX ? at.x - 78 : at.x + 9
                let y = at.y - 6 < rect.minY ? rect.minY : min(at.y - 6, rect.maxY - 13)
                text(ValueScale.text(value, unit: lane.unit), in: CGRect(x: x, y: y, width: 70, height: 13),
                     font: Self.numberFont, color: Theme.text.withAlphaComponent(alpha), align: at.x + 80 > rect.maxX ? .right : .left)
            }
        }
    }

    /// The mark that shows a row's lanes: lit while they are shown, and in
    /// the lanes' color when the row has any.
    /// A mute or solo badge, lit when on.
    private func badge(_ letter: String, on: Bool, color: NSColor, in box: CGRect, alpha: CGFloat) {
        fill(rounded: box, (on ? color : Theme.gray(1)).withAlphaComponent((on ? 1 : 0.07) * alpha))
        text(letter, in: CGRect(x: box.minX, y: box.minY + 1.5, width: box.width, height: 11),
             font: Self.badgeFont, color: (on ? Theme.gray(0.08) : Theme.faintText).withAlphaComponent(alpha), align: .center)
    }

    /// A level as a bar filled from the left.
    private func bar(_ rect: CGRect, filled: CGFloat, dim: Bool, alpha: CGFloat) {
        fill(rect, Theme.gray(0, 0.4 * alpha))
        fill(CGRect(x: rect.minX, y: rect.minY, width: rect.width * filled, height: rect.height),
             (dim ? Theme.gray(0.5) : Theme.gray(0.82)).withAlphaComponent(alpha))
    }

    private func drawHeader(_ id: RowID, _ row: RowVisual, at now: CFTimeInterval) {
        let top = layout.y(CGFloat(row.y.value(at: now)))
        let alpha = CGFloat(row.alpha.value(at: now))
        let rect = CGRect(x: 0, y: top, width: HeaderLayout.width, height: CGFloat(row.height.value(at: now)) - 1)
        guard rect.maxY >= TimelineLayout.rulerHeight, rect.minY <= bounds.height else { return }
        let background: NSColor = switch row.kind {
        case .track: Theme.header
        case .group: Theme.groupHeader
        case .bus, .master: Theme.busHeader
        }
        fill(rect, background.withAlphaComponent(alpha))
        if model.isSelected(row: id) { fill(rect, Theme.selectedRow) }
        if let (level, tint) = glow(.row(id), at: now) {
            fill(rect, tint.withAlphaComponent(0.35 * level))
        }
        if let color = row.color {
            fill(CGRect(x: 0, y: top, width: 5, height: rect.height), (row.mute ? Theme.gray(0.45) : color).withAlphaComponent(alpha))
        }
        // A row in a group is set in from the edge, under a band in the
        // group's shade, once for each group it is in.
        if row.depth > 0 {
            fill(CGRect(x: 5, y: top, width: HeaderLayout.indent * CGFloat(row.depth) - 5, height: rect.height), Theme.groupHeader.withAlphaComponent(alpha))
        }
        let header = header(id, row, top: top)
        let gain = row.gain.value(at: now)
        let textColor = (row.mute ? Theme.dimText : Theme.text).withAlphaComponent(alpha)
        let dim = Theme.dimText.withAlphaComponent(alpha)

        clipped(to: rect) {
            // The name, then the effect chain for as far as there is room.
            if renaming?.row != id {
                let name = NSMutableAttributedString(
                    string: row.name, attributes: [.font: Self.nameFont, .foregroundColor: textColor]
                )
                if !row.detail.isEmpty {
                    name.append(NSAttributedString(
                        string: "  " + row.detail, attributes: [.font: Self.smallFont, .foregroundColor: dim]
                    ))
                }
                name.addAttribute(.paragraphStyle, value: Self.styles[.left]!, range: NSRange(location: 0, length: name.length))
                name.draw(with: header.name, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            }

            guard header.strip else {
                // Returns and the master: one line, with the volume as a value to drag.
                fill(rounded: header.volume, Theme.control.withAlphaComponent(0.28 * alpha))
                text(Fader.text(db: gain), in: header.volumeText, font: Self.numberFont, color: dim, align: .right)
                if row.kind == .bus { badge("M", on: row.mute, color: Theme.mute, in: header.mute, alpha: alpha) }
                return
            }

            badge("M", on: row.mute, color: Theme.mute, in: header.mute, alpha: alpha)
            badge("S", on: row.solo, color: Theme.solo, in: header.solo, alpha: alpha)
            if row.kind == .track {
                // The record arm: a dot, red while armed, faint on a track
                // that cannot be armed yet.
                let box = header.arm
                fill(rounded: box, (row.armed ? Theme.record : Theme.gray(1)).withAlphaComponent((row.armed ? 1 : 0.07) * alpha))
                let dot = CGRect(x: box.midX - 3, y: box.midY - 3, width: 6, height: 6)
                let color = row.armed ? Theme.gray(0.08) : row.hasInput ? Theme.dimText : Theme.faintText.withAlphaComponent(0.5)
                color.withAlphaComponent(alpha).setFill()
                NSBezierPath(ovalIn: dot).fill()
            }
            if row.kind == .group {
                // A mark that points down while the group's tracks are shown,
                // and right while they are folded away.
                let box = header.members.insetBy(dx: 2, dy: 2)
                let mark = NSBezierPath()
                if header.collapsed {
                    mark.move(to: CGPoint(x: box.minX + 1, y: box.minY))
                    mark.line(to: CGPoint(x: box.minX + 1, y: box.maxY))
                    mark.line(to: CGPoint(x: box.maxX, y: box.midY))
                } else {
                    mark.move(to: CGPoint(x: box.minX, y: box.minY + 1))
                    mark.line(to: CGPoint(x: box.maxX, y: box.minY + 1))
                    mark.line(to: CGPoint(x: box.midX, y: box.maxY))
                }
                mark.close()
                Theme.text.withAlphaComponent(alpha).setFill()
                mark.fill()
            }
            if header.folds {
                // A mark that points down while the sends are shown.
                let box = header.fold.insetBy(dx: 2.5, dy: 2.5)
                let mark = NSBezierPath()
                if header.sends > 0 {
                    mark.move(to: CGPoint(x: box.minX, y: box.minY + 1))
                    mark.line(to: CGPoint(x: box.maxX, y: box.minY + 1))
                    mark.line(to: CGPoint(x: box.midX, y: box.maxY))
                } else {
                    mark.move(to: CGPoint(x: box.minX + 1, y: box.minY))
                    mark.line(to: CGPoint(x: box.minX + 1, y: box.maxY))
                    mark.line(to: CGPoint(x: box.maxX, y: box.midY))
                }
                mark.close()
                (row.sends.isEmpty ? Theme.faintText : Theme.dimText).withAlphaComponent(alpha).setFill()
                mark.fill()
            }

            // Volume as a bar from −60 to +6 dB, with the value and the pan,
            // on the second line, which a row collapsed to one has not.
            if header.showsLevels {
                bar(header.volumeBar, filled: Fader.fraction(gain, in: Fader.gain), dim: row.mute, alpha: alpha)
                text(Fader.text(db: gain), in: header.volumeText, font: Self.numberFont, color: dim)
                fill(rounded: header.pan, Theme.control.withAlphaComponent(0.28 * alpha))
                text(Fader.text(pan: row.pan.value(at: now)), in: header.pan.insetBy(dx: 2, dy: 1),
                     font: Self.numberFont, color: dim, align: .center)
            }

            // A level for each return; one the track does not send to is off.
            for (index, bus) in model.arrangement.returns.enumerated() where index < header.sends {
                let level = row.sends[bus.id]?.value(at: now)
                text(bus.name, in: header.sendName(index), font: Self.smallFont, color: level == nil ? Theme.faintText.withAlphaComponent(alpha) : dim)
                bar(header.sendBar(index), filled: level.map { Fader.fraction($0, in: Fader.send) } ?? 0, dim: row.mute, alpha: alpha)
                text(level.map(Fader.text(db:)) ?? "off", in: header.sendText(index), font: Self.numberFont,
                     color: level == nil ? Theme.faintText.withAlphaComponent(alpha) : dim)
            }
        }

        // Each lane's parameter and range beside it, with the mark that
        // removes it, and under them the mark that adds one.
        guard let shown = header.lanes else { return }
        clipped(to: rect) {
            for (index, lane) in model.lanes(of: id).enumerated() where index < shown {
                let box = header.lane(index)
                fill(CGRect(x: 5, y: box.minY, width: box.width - 5, height: box.height - 1),
                     Theme.automationLane.withAlphaComponent(alpha))
                text(lane.label, in: header.laneName(index), font: Self.smallFont, color: Theme.text.withAlphaComponent(alpha))
                text("\(ValueScale.text(lane.min, unit: lane.unit)) to \(ValueScale.text(lane.max, unit: lane.unit))",
                     in: header.laneRange(index), font: Self.smallFont, color: Theme.faintText.withAlphaComponent(alpha))
                let mark = header.laneRemove(index)
                text("×", in: CGRect(x: mark.minX, y: mark.minY - 1, width: mark.width, height: 14),
                     font: Self.nameFont, color: dim, align: .center)
            }
            text("+ Lane", in: header.laneAdd, font: Self.smallFont, color: dim)
        }
    }

    private func drawRuler(at now: CFTimeInterval) {
        let header = TimelineLayout.headerWidth
        let loopStrip = TimelineLayout.loopStrip
        let sectionTop = loopStrip
        let barTop = TimelineLayout.barTop
        let timeTop = TimelineLayout.timeTop
        let ruler = TimelineLayout.rulerHeight
        fill(CGRect(x: header, y: 0, width: bounds.width - header, height: ruler), Theme.ruler)
        fill(CGRect(x: header, y: 0, width: bounds.width - header, height: loopStrip), Theme.gray(0, 0.22))

        if let (region, active) = loopShown {
            let rect = CGRect(x: layout.x(region.start), y: 3,
                              width: max(3, CGFloat(region.length) * layout.pixelsPerBeat), height: loopStrip - 6)
            fill(rounded: rect, radius: 2, Theme.loop.withAlphaComponent(active ? 0.95 : 0.25))
        }

        for section in model.arrangement.sections {
            let rect = CGRect(x: layout.x(section.at) + 1, y: sectionTop + 2,
                              width: CGFloat(section.lengthBeats) * layout.pixelsPerBeat - 2,
                              height: TimelineLayout.sectionStrip - 4)
            guard rect.maxX >= header, rect.minX <= bounds.width, rect.width > 1 else { continue }
            // Opaque, so a section that overlaps another covers its name.
            let path = NSBezierPath(roundedRect: rect, xRadius: 2, yRadius: 2)
            Theme.section.setFill()
            path.fill()
            if let (level, tint) = glow(.section(section.key), at: now) {
                tint.withAlphaComponent(0.8 * level).setFill()
                path.fill()
            }
            clipped(to: rect) {
                // The name stays in view while its section is.
                let x = max(rect.minX, header) + 4
                text(section.id, in: CGRect(x: x, y: rect.minY, width: rect.maxX - x - 2, height: 13),
                     font: Self.smallFont, color: Theme.text)
            }
        }

        // The person's markers: a flag on a line to the foot of the ruler,
        // with what it says in it, as far as the next marker leaves room.
        for flag in markerFlags() where flag.rect.maxX >= header && flag.rect.minX <= bounds.width {
            let chosen = model.selectedMarker == flag.marker.key
            let color = chosen ? Theme.marker.blended(withFraction: 0.45, of: .white) ?? Theme.marker : Theme.marker
            fill(CGRect(x: flag.rect.minX, y: flag.rect.minY, width: 1, height: ruler - flag.rect.minY), color)
            let body = NSBezierPath()
            body.move(to: CGPoint(x: flag.rect.minX, y: flag.rect.minY))
            body.line(to: CGPoint(x: flag.rect.maxX - 2, y: flag.rect.minY))
            body.curve(to: CGPoint(x: flag.rect.maxX, y: flag.rect.minY + 2), controlPoint1: CGPoint(x: flag.rect.maxX, y: flag.rect.minY),
                       controlPoint2: CGPoint(x: flag.rect.maxX, y: flag.rect.minY))
            body.line(to: CGPoint(x: flag.rect.maxX, y: flag.rect.maxY - 2))
            body.curve(to: CGPoint(x: flag.rect.maxX - 2, y: flag.rect.maxY), controlPoint1: CGPoint(x: flag.rect.maxX, y: flag.rect.maxY),
                       controlPoint2: CGPoint(x: flag.rect.maxX, y: flag.rect.maxY))
            body.line(to: CGPoint(x: flag.rect.minX, y: flag.rect.maxY))
            body.close()
            color.setFill()
            body.fill()
            if let (level, tint) = glow(.marker(flag.marker.key), at: now) {
                tint.withAlphaComponent(0.85 * level).setFill()
                body.fill()
            }
            if !flag.marker.text.isEmpty, noting?.marker != flag.marker.key {
                text(flag.marker.text, in: CGRect(x: flag.rect.minX + TimelineLayout.markerPad, y: flag.rect.minY, width: flag.rect.width - TimelineLayout.markerPad - 2, height: 12),
                     font: Self.markerFont, color: Theme.markerText)
            }
        }

        // Bars, beats and sixteenths, labelled as finely as the zoom leaves
        // room for and ticked between down to the grid's: a bar's number
        // brighter than a beat's, a beat's than a sixteenth's.
        let bar = layout.beatsPerBar
        let unit = layout.beatUnit
        let steps = layout.rulerSteps
        let firstBeatTick = max(0, Int((layout.beat(atX: header) / steps.tick).rounded(.down)))
        let lastBeatTick = Int((layout.beat(atX: bounds.width) / steps.tick).rounded(.up))
        if lastBeatTick >= firstBeatTick {
            for i in firstBeatTick...lastBeatTick {
                let beat = Double(i) * steps.tick
                let x = layout.x(beat).rounded()
                let labeled = TimelineLayout.divides(beat, steps.label)
                let level = TimelineLayout.divides(beat, bar) ? 0 : TimelineLayout.divides(beat, unit) ? 1 : 2
                if labeled {
                    fill(CGRect(x: x, y: barTop, width: 1, height: timeTop - barTop), Theme.gray(1, [0.3, 0.2, 0.14][level]))
                    text(TimelineLayout.rulerLabel(beat, beatsPerBar: bar, beatUnit: unit, count: steps.count),
                         in: CGRect(x: x + 4, y: barTop + 2, width: CGFloat(steps.label) * layout.pixelsPerBeat - 6, height: 13),
                         font: Self.numberFont, color: [Theme.dimText, Theme.faintText, Theme.gray(0.34)][level])
                } else {
                    fill(CGRect(x: x, y: timeTop - 5, width: 1, height: 5), Theme.gray(1, level == 2 ? 0.1 : 0.16))
                }
            }
        }

        // The time from the song's start, under the bars and at the session
        // tempo, so that how long the song is can be read off the ruler. Its
        // labels follow the zoom as the bar numbers do: minutes zoomed out,
        // tenths of a second zoomed in, with ticks between them.
        fill(CGRect(x: header, y: timeTop, width: bounds.width - header, height: 1), Theme.gray(1, 0.08))
        let labelStep = layout.timeLabelStep
        let tickStep = layout.timeTickStep
        let firstTick = max(0, Int((layout.seconds(atX: header) / tickStep).rounded(.down)))
        let lastTick = Int((layout.seconds(atX: bounds.width) / tickStep).rounded(.up))
        if lastTick >= firstTick {
            for i in firstTick...lastTick {
                let seconds = Double(i) * tickStep
                let x = layout.x(seconds: seconds).rounded()
                let labels = seconds / labelStep
                let labeled = abs(labels - labels.rounded()) < 1e-6
                fill(CGRect(x: x, y: labeled ? timeTop + 1 : ruler - 4, width: 1, height: labeled ? ruler - timeTop - 1 : 4),
                     Theme.gray(1, labeled ? 0.3 : 0.16))
                if labeled {
                    text(TimelineLayout.clock(seconds, step: labelStep), in: CGRect(x: x + 4, y: timeTop + 1, width: 60, height: 13),
                         font: Self.numberFont, color: Theme.dimText)
                }
            }
        }

        // The start position: where space plays from.
        let cue = layout.x(model.transport.cue).rounded() + 0.5
        let flag = NSBezierPath()
        flag.move(to: CGPoint(x: cue - 5, y: barTop))
        flag.line(to: CGPoint(x: cue + 5, y: barTop))
        flag.line(to: CGPoint(x: cue, y: barTop + 7))
        flag.close()
        Theme.cue.setFill()
        flag.fill()
        fill(CGRect(x: cue - 0.5, y: barTop, width: 1, height: ruler - barTop), Theme.cue)
    }
}

/// The playhead: a line over the lanes with a marker in the ruler. A view of
/// its own, so moving it each frame redraws nothing else.
private final class PlayheadView: NSView {
    static let halfWidth: CGFloat = 5

    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func draw(_ dirtyRect: NSRect) {
        let x = Self.halfWidth
        Theme.playhead.setFill()
        let head = NSBezierPath()
        head.move(to: CGPoint(x: 0, y: 0))
        head.line(to: CGPoint(x: x * 2 + 1, y: 0))
        head.line(to: CGPoint(x: x + 0.5, y: 8))
        head.close()
        head.fill()
        CGRect(x: x, y: 0, width: 1, height: bounds.height).fill()
    }
}

enum Zoom {
    case `in`, out, fit
}

/// The arrangement view in SwiftUI.
struct ArrangementPane: NSViewRepresentable {
    let model: SongModel

    func makeNSView(context: Context) -> ArrangementView {
        ArrangementView(model: model)
    }

    func updateNSView(_ view: ArrangementView, context: Context) {}
}
