import AAWCore
import CoreGraphics
import Foundation

/// An audio clip as the arrangement draws and drags it: from where its sound
/// starts, its lead before its beat, to where its sound ends, with its fades
/// inside. The song writes a lead before a clip's beat and a fade out after
/// the place it leaves; here the block is the sound, and the fade out is the
/// fade's length before the end, as other DAWs draw it. Geometry only: the
/// host works out what a drag means for the song.
public struct AudioClipLayout: Equatable {
    /// The beat the clip's sound starts on, and the beat it ends on.
    public var start: Double
    public var end: Double
    /// How long before its beat the sound starts, in beats: the clip's lead,
    /// which a trim of the start keeps.
    public var lead: Double
    /// The beats its file starts and ends on, where its edges can go no
    /// further; nil for a file that cannot be read.
    public var fileStart: Double
    public var fileEnd: Double?
    /// The fades, in beats.
    public var fadeIn: Double
    public var fadeOut: Double

    /// How near an edge a press trims, in points.
    public static let edge: CGFloat = 5
    /// The side of a fade's handle, and how near it a press takes it.
    public static let handle: CGFloat = 7
    public static let reach: CGFloat = 6
    /// The least a clip can be trimmed to, in beats.
    public static let least = 1.0 / 64

    public enum Part: Equatable {
        case body, start, end, fadeIn, fadeOut
    }

    public init(start: Double, end: Double, lead: Double = 0, fileStart: Double, fileEnd: Double?, fadeIn: Double, fadeOut: Double) {
        self.start = start
        self.end = end
        self.lead = lead
        self.fileStart = fileStart
        self.fileEnd = fileEnd
        self.fadeIn = fadeIn
        self.fadeOut = fadeOut
    }

    /// The beats a fade of so many milliseconds lasts.
    public static func beats(ms: Double, tempo: Double) -> Double {
        ms / 1000 * tempo / 60
    }

    /// A clip's transpose as Ableton shows one: whole semitones, the nearer,
    /// and the cents from there, −50 to 50.
    public static func pitch(_ transpose: Double) -> (semitones: Double, cents: Double) {
        let semitones = transpose.rounded()
        return (semitones, ((transpose - semitones) * 100).rounded())
    }

    public static func ms(beats: Double, tempo: Double) -> Double {
        guard tempo > 0 else { return 0 }
        return beats * 60_000 / tempo
    }

    /// A clip of the song at `tempo`, whose file is `seconds` long when it
    /// can be read.
    public init(_ clip: AudioClipView, tempo: Double, seconds: Double?) {
        let perBeat = clip.secondsPerBeat > 0 ? clip.secondsPerBeat : 1
        let lead = max(0, clip.leadBeats)
        let length = lead + clip.lengthBeats + clip.tailBeats
        // A warped clip's file starts and ends where its markers put them.
        let warp = WarpMap(clip)
        let fileStart = warp.map { clip.at + $0.beat(atSeconds: 0) } ?? clip.at - clip.sourceStartSeconds / perBeat
        self.init(
            start: clip.at - lead, end: clip.at + clip.lengthBeats + clip.tailBeats, lead: lead, fileStart: fileStart,
            fileEnd: seconds.map { seconds in warp.map { clip.at + $0.beat(atSeconds: seconds) } ?? fileStart + seconds / perBeat },
            fadeIn: min(Self.beats(ms: clip.fadeInMs, tempo: tempo), length),
            fadeOut: min(Self.beats(ms: clip.fadeOutMs, tempo: tempo), length)
        )
    }

    public var length: Double { end - start }

    /// The clip's beat: where its start in the file plays, after its lead.
    public var beat: Double { start + lead }

    /// Where the fades' handles are, in a clip's rectangle: at the top, where
    /// the fade in ends and where the fade out begins.
    public func handles(in rect: CGRect) -> (fadeIn: CGPoint, fadeOut: CGPoint) {
        let perBeat = length > 0 ? rect.width / CGFloat(length) : 0
        return (CGPoint(x: rect.minX + CGFloat(fadeIn) * perBeat, y: rect.minY),
                CGPoint(x: rect.maxX - CGFloat(fadeOut) * perBeat, y: rect.minY))
    }

    /// What a press at `p` takes hold of, in the clip's body under its title:
    /// a fade's handle at the top, an edge at the sides, or else the clip. A
    /// clip too narrow for its parts only moves.
    public func part(at p: CGPoint, in body: CGRect) -> Part {
        guard body.width >= 16 else { return .body }
        let handles = handles(in: body)
        // The top third is the handles'. Where both are near, the nearer.
        if p.y <= body.minY + max(Self.handle, body.height / 3) {
            let (near, far) = (abs(p.x - handles.fadeIn.x), abs(p.x - handles.fadeOut.x))
            if min(near, far) <= Self.reach {
                // Two handles on one spot: the side of the clip the press is on.
                if near == far { return p.x < body.midX ? .fadeIn : .fadeOut }
                return near < far ? .fadeIn : .fadeOut
            }
        }
        if p.x <= body.minX + Self.edge { return .start }
        if p.x >= body.maxX - Self.edge { return .end }
        return .body
    }

    /// Where the pointer becomes the resize cursor: wherever a press takes
    /// an edge or a handle, as `part(at:in:)` reads it. The edges run the
    /// height of the clip's whole rectangle `rect`, title strip included, and
    /// each handle's reach runs from the clip's top to the bottom of the
    /// body's top third. Nothing for a clip too narrow for its parts.
    public func grabRects(in body: CGRect, clip rect: CGRect) -> [CGRect] {
        guard body.width >= 16 else { return [] }
        let handles = handles(in: body)
        let band = body.minY + max(Self.handle, body.height / 3) - rect.minY
        return [
            CGRect(x: body.minX, y: rect.minY, width: Self.edge, height: rect.height),
            CGRect(x: body.maxX - Self.edge, y: rect.minY, width: Self.edge, height: rect.height),
            CGRect(x: handles.fadeIn.x - Self.reach, y: rect.minY, width: 2 * Self.reach, height: band),
            CGRect(x: handles.fadeOut.x - Self.reach, y: rect.minY, width: 2 * Self.reach, height: band),
        ]
    }

    /// Where the start can be dragged to: no earlier than the file starts or
    /// the song does, and short of where the fade out begins. The lead comes
    /// with it: the clip's beat lands the lead after the start dragged to.
    public func start(draggedTo beat: Double) -> Double {
        min(max(beat, fileStart, 0), end - fadeOut - lead - Self.least)
    }

    /// Where the end can be dragged to: no later than the file ends, and
    /// after the clip's beat.
    public func end(draggedTo beat: Double) -> Double {
        max(min(beat, fileEnd ?? end), self.beat + Self.least)
    }

    /// The fade in a handle dragged to `beat` gives, in beats: from none to
    /// where the fade out begins.
    public func fadeIn(draggedTo beat: Double) -> Double {
        min(max(beat - start, 0), length - fadeOut)
    }

    /// The fade out a handle dragged to `beat` gives: from none to where the
    /// fade in ends, and short of the whole clip, which has to play before it
    /// leaves.
    public func fadeOut(draggedTo beat: Double) -> Double {
        max(0, min(end - beat, length - max(fadeIn, Self.least)))
    }

    /// A fade's level at `x` of the way from silence to full, as the engine
    /// plays it.
    public static func level(_ x: Double, linear: Bool) -> Double {
        let x = min(max(x, 0), 1)
        return linear ? x : sin(x * .pi / 2)
    }
}

/// How far along a segment of automation is at `t` of its time, from 0 to 1,
/// for a point's `shape`: the engine's formula. Above zero the segment starts
/// slowly, as its progress to the power 4 to the shape; below zero it is the
/// mirror; zero is a straight line.
public func shapedProgress(_ t: Double, shape: Double) -> Double {
    let t = min(max(t, 0), 1)
    guard shape != 0 else { return t }
    let power = pow(4, abs(shape))
    return shape > 0 ? pow(t, power) : 1 - pow(1 - t, power)
}

/// The shape that takes a segment `along` its values at `t` of its time: the
/// inverse of `shapedProgress`, for a segment dragged so that its curve
/// passes under the pointer. Within -1 to 1, zero where that place is on the
/// straight line; nothing at the segment's ends, where every shape passes.
public func shapeThrough(t: Double, along: Double) -> Double? {
    guard t > 0, t < 1, along > 0, along < 1 else { return nil }
    if abs(along - t) < 1e-9 { return 0 }
    // t to the power is along; the power is 4 to the shape.
    let power = along < t ? log(along) / log(t) : log(1 - along) / log(1 - t)
    let shape = min(max(log(power) / log(4), 0), 1)
    return along < t ? shape : -shape
}
