import AAWCore
import AppKit
import SwiftUI

/// The clip panel's editor of an audio clip: its file's waveform along the
/// song's beats, as it plays, the clip's part of it lit and the rest dim,
/// the beats of the file's beat map at its foot and the clip's warp markers
/// in a strip over it. As in Ableton's clip view, a marker is dragged along
/// the grid with its second of the file, the audio stretching either side;
/// with Shift the audio slides under it instead. A double-click adds one,
/// on a beat of the file's map when it is near one, and a double-click on
/// one removes it. Each is a command to the host, as `daw audio warp` is,
/// and a drag is one undo step.
final class WarpEditor: NSView {
    private struct MarkerDrag {
        var index: Int
        /// Slides the audio under the marker rather than moving it.
        var slide: Bool
        var startX: CGFloat
        var from: WarpMap
        var gesture: String
        var moved = false
    }

    private let model: SongModel
    private var context: AudioContext?
    private var layout = WarpLayout()
    /// The clip the view was last fitted to.
    private var fitted: UInt64?
    private var drag: MarkerDrag?
    /// The markers where a drag has them, ahead of the host.
    private var held: WarpMap?

    init(model: SongModel) {
        self.model = model
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        // A file's waveform arrives after the clip that plays it.
        if window != nil { model.onClipWaveforms = { [weak self] in self?.needsDisplay = true } }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        relayout()
        needsDisplay = true
    }

    // MARK: What is shown

    func show(_ context: AudioContext) {
        let changed = context.clip != self.context?.clip
        if context.clip.key != self.context?.clip.key {
            drag = nil
            held = nil
        }
        self.context = context
        // What was shown ahead of the host has arrived, or was refused.
        if changed, drag == nil { held = nil }
        relayout()
        needsDisplay = true
    }

    private var clip: AudioClipView? { context?.clip }

    /// The clip's geometry: its block, and where its file starts and ends.
    private var shape: AudioClipLayout? {
        guard let context else { return nil }
        return AudioClipLayout(context.clip, tempo: model.arrangement.tempo, seconds: context.file?.seconds)
    }

    /// The markers drawn: where a drag has them, or the song's.
    private var warp: WarpMap? {
        held ?? clip.flatMap { WarpMap($0) }
    }

    /// Where the file plays along the song's beats.
    private var time: ClipTime? {
        guard let clip else { return nil }
        if let warp { return ClipTime(warp: warp, origin: clip.at) }
        guard clip.secondsPerBeat > 0 else { return nil }
        return ClipTime(map: model.arrangement.tempoMap, beat: clip.at, seconds: clip.sourceStartSeconds,
                        secondsPerBeat: clip.secondsPerBeat, clipBeat: clip.at, follows: clip.sourceBpm != nil)
    }

    private func relayout() {
        guard let clip, let shape else { return }
        layout.width = bounds.width
        layout.beatsPerBar = model.arrangement.barBeats
        layout.beatUnit = model.arrangement.beatUnit
        layout.spanFrom = max(0, min(shape.fileStart, shape.start))
        layout.spanTo = max(shape.fileEnd ?? shape.end, shape.end)
        if fitted != clip.key, bounds.width > 0 {
            fitted = clip.key
            layout.fit(from: shape.start, to: shape.end)
        } else {
            layout.clamp()
        }
    }

    // MARK: Geometry

    private var waveTop: CGFloat { WarpLayout.rulerHeight + WarpLayout.stripHeight }

    /// The song's beats the markers are on.
    private func markerBeats() -> [Double] {
        guard let clip, let warp else { return [] }
        return warp.markers.map { clip.at + $0.beat }
    }

    /// The beat of the file's map near `x`, as the song's beat and the
    /// file's second.
    private func fileBeat(near x: CGFloat) -> (beat: Double, seconds: Double)? {
        guard let clip, let time, let file = model.file(clip.file), !file.beats.isEmpty else { return nil }
        let wanted = time.seconds(atBeat: layout.beat(atX: x))
        // The nearest by halving, then the one either side.
        var (low, high) = (0, file.beats.count)
        while low < high {
            let mid = (low + high) / 2
            if file.beats[mid].seconds < wanted { low = mid + 1 } else { high = mid }
        }
        let near = [low - 1, low].filter { file.beats.indices.contains($0) }.map { file.beats[$0].seconds }
        let beats = near.map { time.beat(atSeconds: $0) }
        guard let i = layout.nearest(beats, toX: x) else { return nil }
        return (beats[i], near[i])
    }

    // MARK: Zoom and scroll

    override func scrollWheel(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        if event.modifierFlags.contains(.command) {
            layout.zoom(by: exp(event.scrollingDeltaY * 0.01), anchorX: p.x)
        } else {
            // A wheel without a sideways part scrolls sideways: there is nothing above or below.
            let dx = event.scrollingDeltaX != 0 ? event.scrollingDeltaX : event.scrollingDeltaY
            layout.scroll(byX: -dx)
        }
        needsDisplay = true
    }

    override func magnify(with event: NSEvent) {
        let x = convert(event.locationInWindow, from: nil).x
        layout.zoom(by: 1 + event.magnification, anchorX: x)
        needsDisplay = true
    }

    // MARK: Mouse

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard clip != nil else { return }
        let p = convert(event.locationInWindow, from: nil)
        guard p.y >= WarpLayout.rulerHeight else { return }
        let hit = layout.nearest(markerBeats(), toX: p.x)
        if event.clickCount == 2 {
            if let hit {
                remove(hit)
            } else {
                add(at: p.x, free: model.free(event.modifierFlags))
            }
            return
        }
        guard let hit, let warp else {
            select(nil)
            return
        }
        select(hit)
        drag = MarkerDrag(index: hit, slide: event.modifierFlags.contains(.shift), startX: p.x, from: warp,
                          gesture: model.newGesture())
    }

    override func mouseDragged(with event: NSEvent) {
        guard var d = drag, let clip else { return }
        let p = convert(event.locationInWindow, from: nil)
        if !d.moved, abs(p.x - d.startX) < 3 { return }
        d.moved = true
        drag = d
        let dx = Double((p.x - d.startX) / layout.pixelsPerBeat)
        let marker = d.from.markers[d.index]
        if d.slide {
            // The audio goes with the pointer, so an earlier second comes to the marker.
            let seconds = marker.seconds - dx * d.from.secondsPerBeat(atBeat: marker.beat)
            guard let moved = d.from.sliding(d.index, toSeconds: seconds) else { return }
            held = moved
            model.drag(.audioWarpMove(clip: clip.key, index: UInt32(d.index), beat: nil, seconds: moved.markers[d.index].seconds),
                       gesture: d.gesture)
        } else {
            let beat = layout.snapped(clip.at + marker.beat + dx, free: model.free(event.modifierFlags)) - clip.at
            guard let moved = d.from.moving(d.index, toBeat: beat) else { return }
            held = moved
            model.drag(.audioWarpMove(clip: clip.key, index: UInt32(d.index), beat: moved.markers[d.index].beat, seconds: nil),
                       gesture: d.gesture)
        }
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        guard let d = drag else { return }
        drag = nil
        if d.moved {
            model.endDrag()
        } else {
            held = nil
        }
        needsDisplay = true
    }

    private func select(_ index: Int?) {
        model.selectedWarpMarker = index.flatMap { i in clip.map { ($0.key, i) } }
        needsDisplay = true
    }

    /// A marker at `x`: on the file's beat there when one is near, pinning
    /// that second where it plays now; else on the grid, pinning the second
    /// playing there.
    private func add(at x: CGFloat, free: Bool) {
        guard let clip else { return }
        if let near = fileBeat(near: x) {
            model.edit(.audioWarpAdd(clip: clip.key, beat: near.beat - clip.at, seconds: near.seconds))
        } else {
            model.edit(.audioWarpAdd(clip: clip.key, beat: layout.snapped(layout.beat(atX: x), free: free) - clip.at, seconds: nil))
        }
        select(nil)
    }

    private func remove(_ index: Int) {
        guard let clip else { return }
        guard clip.warp.count > 2 else {
            model.refuse("A warped clip keeps two warp markers at least: Unwarp takes them all away.")
            return
        }
        select(nil)
        model.edit(.audioWarpRemove(clip: clip.key, index: UInt32(index)))
    }

    // MARK: Menu and keys

    private final class WarpChoice: NSObject {
        let action: ContextMenu.WarpAction
        let marker: Int?
        let x: CGFloat
        let free: Bool

        init(action: ContextMenu.WarpAction, marker: Int?, x: CGFloat, free: Bool) {
            self.action = action
            self.marker = marker
            self.x = x
            self.free = free
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let clip else { return nil }
        window?.makeFirstResponder(self)
        let p = convert(event.locationInWindow, from: nil)
        let hit = layout.nearest(markerBeats(), toX: p.x)
        select(hit)
        let free = model.free(event.modifierFlags)
        let menu = NSMenu()
        for item in ContextMenu.warp(onMarker: hit != nil, canDelete: clip.warp.count > 2, warped: !clip.warp.isEmpty,
                                     free: !model.runningDaw) {
            guard let action = item.action else {
                menu.addItem(.separator())
                continue
            }
            let entry = NSMenuItem(title: item.title, action: item.enabled ? #selector(choose(_:)) : nil, keyEquivalent: "")
            entry.target = self
            entry.isEnabled = item.enabled
            entry.representedObject = WarpChoice(action: action, marker: hit, x: p.x, free: free)
            menu.addItem(entry)
        }
        menu.autoenablesItems = false
        return menu
    }

    @objc private func choose(_ sender: NSMenuItem) {
        guard let choice = sender.representedObject as? WarpChoice, let clip else { return }
        switch choice.action {
        case .add: add(at: choice.x, free: choice.free)
        case .delete: if let marker = choice.marker { remove(marker) }
        case .warpToBeats: model.warpToBeats(clip: clip.key)
        case .unwarp:
            select(nil)
            model.edit(.audioWarpClear(clip: clip.key))
        }
    }

    override func keyDown(with event: NSEvent) {
        guard event.modifierFlags.intersection([.command, .control]).isEmpty else {
            super.keyDown(with: event)
            return
        }
        switch event.specialKey {
        case .delete?, .backspace?, .deleteForward?:
            // Here, the selected warp marker and nothing else: not the clip.
            if let marker = model.warpMarkerInHand {
                remove(marker.index)
            } else {
                NSSound.beep()
            }
        case .carriageReturn?, .enter?: model.returnToStart()
        default:
            switch event.charactersIgnoringModifiers {
            case " ": model.togglePlay()
            case "l": model.toggleLoop()
            case "m": model.addMarker()
            case "M": model.addMarker(ask: true)
            case "\u{1b}": select(nil)
            default: super.keyDown(with: event)
            }
        }
    }

    // MARK: Drawing

    private static let numberFont = NSFont.monospacedDigitSystemFont(ofSize: 9, weight: .regular)
    private static let hintFont = NSFont.systemFont(ofSize: 9)

    private func fill(_ rect: CGRect, _ color: NSColor) {
        color.setFill()
        rect.fill(using: .sourceOver)
    }

    private func text(_ string: String, in rect: CGRect, font: NSFont, color: NSColor) {
        guard rect.width > 4 else { return }
        if TextLines.shared.draw(string, in: rect, font: font, color: color, align: .left) { return }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        (string as NSString).draw(with: rect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine],
                                  attributes: [.font: font, .foregroundColor: color, .paragraphStyle: style])
    }

    override func draw(_ dirtyRect: NSRect) {
        fill(bounds, Theme.background)
        guard let clip, let shape, let context = NSGraphicsContext.current?.cgContext else { return }
        let color = Theme.swatch(clip.shownColor)
        let wave = CGRect(x: 0, y: waveTop, width: bounds.width, height: max(0, bounds.height - waveTop))
        let block = CGRect(x: layout.x(shape.start), y: wave.minY, width: layout.x(shape.end) - layout.x(shape.start), height: wave.height)

        // The clip's part lit, the file's rest dim.
        fill(block.intersection(wave), Theme.lane)
        drawGrid(top: WarpLayout.rulerHeight, bottom: bounds.height)
        drawRuler()

        // The waveform: through the markers, or the tempo's steps.
        if let time, let waveform = model.fileWaveform(clip.file) {
            let from = max(shape.fileStart, layout.first)
            let to = min(shape.fileEnd ?? shape.end, layout.last)
            let regions = [
                (CGRect(x: 0, y: wave.minY, width: max(0, block.minX), height: wave.height), 0.35),
                (block, 0.95),
                (CGRect(x: block.maxX, y: wave.minY, width: max(0, bounds.width - block.maxX), height: wave.height), 0.35),
            ]
            for piece in time.pieces(from: from, to: to) {
                let part = CGRect(x: layout.x(piece.from), y: wave.minY + 2, width: layout.x(piece.to) - layout.x(piece.from), height: wave.height - 4)
                guard part.width > 0 else { continue }
                let framesPerBeat = piece.secondsPerBeat * waveform.framesPerSecond
                for (region, alpha) in regions where region.width > 0 {
                    let columns = waveform.columns(
                        in: part, clippedTo: region, fromFrame: piece.seconds * waveform.framesPerSecond,
                        framesPerPoint: framesPerBeat / Double(layout.pixelsPerBeat), step: 1 / (window?.backingScaleFactor ?? 2),
                        gain: pow(10, clip.gainDb / 20)
                    )
                    context.setFillColor(color.withAlphaComponent(alpha).cgColor)
                    context.fill(columns)
                }
            }
        }

        // The file's beats: a tick at the foot, taller on a downbeat.
        if let time, let file = model.file(clip.file), file.beats.count > 1 {
            let apart = CGFloat(time.beat(atSeconds: file.beats[1].seconds) - time.beat(atSeconds: file.beats[0].seconds)) * layout.pixelsPerBeat
            if abs(apart) * 4 >= 5 {
                var ticks: [CGRect] = []
                var bars: [CGRect] = []
                let (from, to) = (time.seconds(atBeat: layout.first), time.seconds(atBeat: layout.last))
                for beat in file.beats where beat.seconds >= from && beat.seconds <= to {
                    let x = layout.x(time.beat(atSeconds: beat.seconds)).rounded()
                    if beat.downbeat {
                        bars.append(CGRect(x: x, y: wave.maxY - 9, width: 1, height: 9))
                    } else if abs(apart) >= 5 {
                        ticks.append(CGRect(x: x, y: wave.maxY - 4, width: 1, height: 4))
                    }
                }
                context.setFillColor(Theme.gray(1, 0.4).cgColor)
                context.fill(ticks)
                context.setFillColor(Theme.gray(1, 0.75).cgColor)
                context.fill(bars)
            }
        }

        drawMarkers(wave: wave)
    }

    private func drawGrid(top: CGFloat, bottom: CGFloat) {
        let grid = layout.grid
        let bar = layout.beatsPerBar
        let first = Int((max(0, layout.first) / grid).rounded(.down))
        let last = Int((max(0, layout.last) / grid).rounded(.up))
        guard last >= first else { return }
        for i in first...last {
            let beat = Double(i) * grid
            let x = layout.x(beat).rounded()
            let color = TimelineLayout.divides(beat, bar) ? Theme.barLine : TimelineLayout.divides(beat, layout.beatUnit) ? Theme.beatLine : Theme.gridLine
            fill(CGRect(x: x, y: top, width: 1, height: bottom - top), color)
        }
    }

    /// The song's bars and beats, as the timeline's ruler labels them.
    private func drawRuler() {
        let ruler = WarpLayout.rulerHeight
        fill(CGRect(x: 0, y: 0, width: bounds.width, height: ruler), Theme.ruler)
        let bar = layout.beatsPerBar
        let unit = layout.beatUnit
        let steps = TimelineLayout.rulerSteps(pixelsPerBeat: layout.pixelsPerBeat, beatsPerBar: bar, beatUnit: unit,
                                              grid: layout.grid, lastBeat: layout.last)
        let first = Int((max(0, layout.first) / steps.tick).rounded(.down))
        let last = Int((max(0, layout.last) / steps.tick).rounded(.up))
        guard last >= first else { return }
        for i in first...last {
            let beat = Double(i) * steps.tick
            let x = layout.x(beat).rounded()
            let level = TimelineLayout.divides(beat, bar) ? 0 : TimelineLayout.divides(beat, unit) ? 1 : 2
            if TimelineLayout.divides(beat, steps.label) {
                fill(CGRect(x: x, y: 2, width: 1, height: ruler - 2), Theme.gray(1, [0.3, 0.2, 0.14][level]))
                text(TimelineLayout.rulerLabel(beat, beatsPerBar: bar, beatUnit: unit, count: steps.count),
                     in: CGRect(x: x + 3, y: 2, width: CGFloat(steps.label) * layout.pixelsPerBeat - 5, height: 12),
                     font: Self.numberFont, color: [Theme.dimText, Theme.faintText, Theme.gray(0.34)][level])
            } else {
                fill(CGRect(x: x, y: ruler - 5, width: 1, height: 5), Theme.gray(1, level == 2 ? 0.1 : 0.16))
            }
        }
    }

    /// Each marker as a flag in the strip and a line down the waveform; the
    /// selected one lighter. An unwarped clip's strip says how to begin.
    private func drawMarkers(wave: CGRect) {
        let strip = CGRect(x: 0, y: WarpLayout.rulerHeight, width: bounds.width, height: WarpLayout.stripHeight)
        fill(strip, Theme.gray(0.135))
        let beats = markerBeats()
        guard let clip, !beats.isEmpty else {
            text("Double-click to add a warp marker, or choose Warp to Beats", in: strip.insetBy(dx: 6, dy: 1),
                 font: Self.hintFont, color: Theme.faintText)
            return
        }
        let selected = model.selectedWarpMarker.flatMap { $0.clip == clip.key ? $0.index : nil }
        for (i, beat) in beats.enumerated() {
            let x = layout.x(beat).rounded() + 0.5
            guard x >= -8, x <= bounds.width + 8 else { continue }
            let color = i == selected || drag?.index == i ? Theme.gray(1) : Theme.warpMarker
            fill(CGRect(x: x - 0.5, y: wave.minY, width: 1, height: wave.height), color.withAlphaComponent(0.7))
            let flag = NSBezierPath()
            flag.move(to: CGPoint(x: x - 4, y: strip.minY + 2))
            flag.line(to: CGPoint(x: x + 4, y: strip.minY + 2))
            flag.line(to: CGPoint(x: x + 4, y: strip.maxY - 5))
            flag.line(to: CGPoint(x: x, y: strip.maxY))
            flag.line(to: CGPoint(x: x - 4, y: strip.maxY - 5))
            flag.close()
            color.setFill()
            flag.fill()
        }
    }
}

/// The warp editor in SwiftUI.
struct WarpPane: NSViewRepresentable {
    let model: SongModel
    let context: AudioContext
    /// What the editor draws from the model besides the clip.
    let selected: Int?
    let files: Int
    let runningDaw: Bool

    func makeNSView(context: Context) -> WarpEditor {
        WarpEditor(model: model)
    }

    func updateNSView(_ view: WarpEditor, context: Context) {
        view.show(self.context)
        view.needsDisplay = true
    }
}

/// The clip panel's right side for an audio clip: what it plays in a line,
/// Warp to Beats and Unwarp, and the warp editor under them.
struct AudioClipEditor: View {
    let model: SongModel
    let context: AudioContext

    var body: some View {
        let clip = context.clip
        let info = AudioClipInfo.caption(context, tempo: model.arrangement.tempo)
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(info.line)
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(info.whole)
                Spacer(minLength: 4)
                Button("Warp to Beats") { model.warpToBeats(clip: clip.key) }
                    .disabled(model.runningDaw)
                    .help("Measures the file's beats and pins each of its downbeats to a bar of the clip, as daw audio warp --to-beats does")
                Button("Unwarp") {
                    model.selectedWarpMarker = nil
                    model.edit(.audioWarpClear(clip: clip.key))
                }
                .disabled(clip.warp.isEmpty)
                .help("Takes the warp markers away: the clip plays at its own speed from the same second")
            }
            .controlSize(.mini)
            .frame(height: 18)
            WarpPane(model: model, context: context,
                     selected: model.selectedWarpMarker.flatMap { $0.clip == clip.key ? $0.index : nil },
                     files: model.arrangement.files.count, runningDaw: model.runningDaw)
                .clipShape(RoundedRectangle(cornerRadius: 3))
        }
        .padding(.horizontal, 10)
        .padding(.top, 6)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}
