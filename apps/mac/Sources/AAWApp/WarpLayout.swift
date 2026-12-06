import CoreGraphics
import Foundation

/// The clip panel's warp editor as geometry: the song's beats across its
/// width, from `first` at the left edge, over the beats its clip's file
/// plays on; a ruler, a strip of warp markers under it, and the waveform
/// under that. Geometry only: what a drag means for the song is the host's.
public struct WarpLayout: Equatable {
    public static let rulerHeight: CGFloat = 16
    public static let stripHeight: CGFloat = 14
    /// How near a marker a press takes it, and a beat of the file's map, in points.
    public static let reach: CGFloat = 4
    /// The closest and the furthest the view zooms, in points a beat.
    public static let closest: CGFloat = 2000
    public static let furthest: CGFloat = 0.5
    /// How far apart the grid's lines are drawn at least, in points.
    public static let gridSpacing: CGFloat = 12

    public var width: CGFloat = 0
    /// The beat at the left edge, and the points a beat.
    public var first: Double = 0
    public var pixelsPerBeat: CGFloat = 20
    /// The beats the view scrolls over: where the file plays, no earlier
    /// than the song's start.
    public var spanFrom: Double = 0
    public var spanTo: Double = 4
    public var beatsPerBar: Double = 4
    public var beatUnit: Double = 1

    public init() {}

    public func x(_ beat: Double) -> CGFloat { CGFloat(beat - first) * pixelsPerBeat }

    public func beat(atX x: CGFloat) -> Double { first + Double(x / pixelsPerBeat) }

    /// The last beat in view.
    public var last: Double { beat(atX: width) }

    /// Shows the beats from `from` to `to`, with a little room either side.
    public mutating func fit(from: Double, to: Double) {
        guard width > 0, to > from else { return }
        let room = (to - from) * 0.03
        pixelsPerBeat = min(max(width / CGFloat(to - from + 2 * room), Self.furthest), Self.closest)
        first = from - room
        clamp()
    }

    /// Zooms by `factor` about the beat at `anchorX`, which stays there.
    public mutating func zoom(by factor: CGFloat, anchorX: CGFloat) {
        guard factor > 0 else { return }
        let anchor = beat(atX: anchorX)
        pixelsPerBeat = min(max(pixelsPerBeat * factor, Self.furthest), Self.closest)
        first = anchor - Double(anchorX / pixelsPerBeat)
        clamp()
    }

    public mutating func scroll(byX dx: CGFloat) {
        first += Double(dx / pixelsPerBeat)
        clamp()
    }

    /// Keeps some of the span in view: the left edge no earlier than a
    /// little before it starts, and no later than a little before it ends.
    public mutating func clamp() {
        let shown = Double(width / pixelsPerBeat)
        let room = min(shown * 0.25, 8)
        let lowest = spanFrom - room
        let highest = max(lowest, spanTo - shown + room)
        first = min(max(first, lowest), highest)
    }

    /// The grid the lines are drawn on and markers dragged to: a sixteenth
    /// of the beat, an eighth, the beat, the bar, or bars doubling, the
    /// finest at least `gridSpacing` points apart.
    public var grid: Double {
        let unit = beatUnit > 0 ? beatUnit : 1
        let bar = beatsPerBar > 0 ? beatsPerBar : 4
        for step in [unit / 4, unit / 2, unit] where step < bar && CGFloat(step) * pixelsPerBeat >= Self.gridSpacing {
            return step
        }
        var step = bar
        while CGFloat(step) * pixelsPerBeat < Self.gridSpacing { step *= 2 }
        return step
    }

    /// A beat on the grid, or with `free` to a thousandth.
    public func snapped(_ beat: Double, free: Bool) -> Double {
        if free { return (beat * 1000).rounded() / 1000 }
        let g = grid
        return (beat / g).rounded() * g
    }

    /// The nearest of `beats` to `x`, within `reach` points: its index.
    public func nearest(_ beats: [Double], toX x: CGFloat, within reach: CGFloat = WarpLayout.reach) -> Int? {
        beats.indices
            .map { (index: $0, distance: abs(self.x(beats[$0]) - x)) }
            .filter { $0.distance <= reach }
            .min { $0.distance < $1.distance }?
            .index
    }
}
