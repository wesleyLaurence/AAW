import AAWCore
import Foundation

/// The song's tempo through time, as the host gives it: a step from each
/// beat on, the first at beat 0, one for a song that keeps one tempo. The
/// timeline is drawn in beats, so bars keep their width; the map turns a
/// beat into its time and back, for the ruler's time strip and the tempo at
/// the playhead.
public struct TempoMap: Equatable {
    public struct Step: Equatable {
        public var beat: Double
        public var seconds: Double
        public var bpm: Double

        public init(beat: Double, seconds: Double, bpm: Double) {
            self.beat = beat
            self.seconds = seconds
            self.bpm = bpm
        }
    }

    public private(set) var steps: [Step]

    public init(_ steps: [Step]) {
        self.steps = steps.isEmpty ? [Step(beat: 0, seconds: 0, bpm: 120)] : steps
    }

    public static func constant(_ bpm: Double) -> TempoMap {
        TempoMap([Step(beat: 0, seconds: 0, bpm: bpm)])
    }

    /// The tempo of a song that keeps one; nil where it changes.
    public var constantTempo: Double? { steps.count == 1 ? steps[0].bpm : nil }

    /// The slowest tempo: where a second takes the fewest points.
    public var slowest: Double { steps.map(\.bpm).min() ?? 120 }

    private func step(atBeat beat: Double) -> Step {
        steps.last { $0.beat <= beat } ?? steps[0]
    }

    private func step(atSeconds seconds: Double) -> Step {
        steps.last { $0.seconds <= seconds } ?? steps[0]
    }

    /// The tempo playing at a beat.
    public func tempo(atBeat beat: Double) -> Double { step(atBeat: beat).bpm }

    /// The second a beat falls on: `beat * 60 / tempo` with one tempo.
    public func seconds(_ beat: Double) -> Double {
        let s = step(atBeat: beat)
        return s.seconds + (beat - s.beat) * 60 / s.bpm
    }

    /// The beat a second of the song falls on: `seconds * tempo / 60` with one tempo.
    public func beat(_ seconds: Double) -> Double {
        let s = step(atSeconds: seconds)
        return s.beat + (seconds - s.seconds) * s.bpm / 60
    }

    /// The beats from `from` to `to` cut where the tempo steps: a piece a
    /// step, each with its tempo; one piece where it keeps one.
    public func pieces(from: Double, to: Double) -> [(from: Double, to: Double, bpm: Double)] {
        guard to > from else { return [] }
        var out: [(from: Double, to: Double, bpm: Double)] = []
        var at = from
        for (i, s) in steps.enumerated() {
            let end = i + 1 < steps.count ? steps[i + 1].beat : .infinity
            guard end > at else { continue }
            out.append((at, min(end, to), s.bpm))
            at = end
            if at >= to { break }
        }
        return out
    }
}

/// An audio clip's warp markers as numbers: each pins a second of its file
/// to a beat counted from the clip's beat, the beats and the seconds both
/// rising. Between two the clip plays at the one speed that takes each
/// second to its beat; before the first and after the last, the nearest
/// pair's speed holds, as the engine plays it (`aaw_model::warp`).
public struct WarpMap: Equatable {
    public struct Marker: Equatable {
        public var beat: Double
        public var seconds: Double

        public init(beat: Double, seconds: Double) {
            self.beat = beat
            self.seconds = seconds
        }
    }

    public private(set) var markers: [Marker]

    /// The least a dragged marker keeps from its neighbors: a sixty-fourth
    /// of a beat, and a millisecond of the file.
    public static let leastBeats = 1.0 / 64
    public static let leastSeconds = 0.001

    /// The markers' warp, or nil for fewer than two: an unwarped clip.
    public init?(_ markers: [Marker]) {
        guard markers.count >= 2 else { return nil }
        self.markers = markers
    }

    /// The pair of markers whose speed holds at a beat, and at a second.
    private func pair(atBeat b: Double) -> Int {
        (0..<markers.count - 1).first { b < markers[$0 + 1].beat } ?? markers.count - 2
    }

    private func pair(atSeconds s: Double) -> Int {
        (0..<markers.count - 1).first { s < markers[$0 + 1].seconds } ?? markers.count - 2
    }

    /// Seconds of the file a beat plays in the stretch after marker `i`.
    private func secondsPerBeat(pair i: Int) -> Double {
        let (a, b) = (markers[i], markers[i + 1])
        return b.beat > a.beat ? (b.seconds - a.seconds) / (b.beat - a.beat) : 0
    }

    /// The second of the file that plays on a beat of the clip.
    public func seconds(atBeat b: Double) -> Double {
        let i = pair(atBeat: b)
        return markers[i].seconds + (b - markers[i].beat) * secondsPerBeat(pair: i)
    }

    /// The beat of the clip a second of its file plays on.
    public func beat(atSeconds s: Double) -> Double {
        let i = pair(atSeconds: s)
        let per = secondsPerBeat(pair: i)
        return per > 0 ? markers[i].beat + (s - markers[i].seconds) / per : markers[i].beat
    }

    /// Seconds of the file a beat of the clip plays at a beat.
    public func secondsPerBeat(atBeat b: Double) -> Double { secondsPerBeat(pair: pair(atBeat: b)) }

    /// The second the clip's beat 0, its start, plays.
    public var startSeconds: Double { seconds(atBeat: 0) }

    /// The beats of the clip from `from` to `to` cut at the markers: a piece
    /// a stretch, each with the second of the file at its start and the
    /// file's seconds a beat in it.
    public func pieces(from: Double, to: Double) -> [(from: Double, to: Double, seconds: Double, secondsPerBeat: Double)] {
        guard to > from else { return [] }
        let inner = markers.dropFirst().dropLast().map(\.beat).filter { $0 > from && $0 < to }
        let edges = [from] + inner + [to]
        return zip(edges, edges.dropFirst()).map { ($0, $1, seconds(atBeat: $0), secondsPerBeat(atBeat: $0)) }
    }

    /// The markers with the `i`th dragged to another beat, its second with
    /// it, kept a sixty-fourth of a beat from its neighbors; nil where that
    /// would put the clip's start before its file's.
    public func moving(_ i: Int, toBeat wanted: Double) -> WarpMap? {
        guard markers.indices.contains(i) else { return nil }
        var beat = wanted
        if i > 0 { beat = max(beat, markers[i - 1].beat + Self.leastBeats) }
        if i + 1 < markers.count { beat = min(beat, markers[i + 1].beat - Self.leastBeats) }
        var out = self
        out.markers[i].beat = beat
        return out.startSeconds >= -1e-9 ? out : nil
    }

    /// The markers with another second pinned to the `i`th's beat, as the
    /// audio slid under it, kept a millisecond from its neighbors' and in
    /// the file; nil where that would put the clip's start before its file's.
    public func sliding(_ i: Int, toSeconds wanted: Double) -> WarpMap? {
        guard markers.indices.contains(i) else { return nil }
        var seconds = max(wanted, 0)
        if i > 0 { seconds = max(seconds, markers[i - 1].seconds + Self.leastSeconds) }
        if i + 1 < markers.count { seconds = min(seconds, markers[i + 1].seconds - Self.leastSeconds) }
        var out = self
        out.markers[i].seconds = seconds
        return out.startSeconds >= -1e-9 ? out : nil
    }
}

extension WarpMap {
    /// An audio clip's markers, nil when it is not warped.
    public init?(_ clip: AudioClipView) {
        self.init(clip.warp.map { Marker(beat: $0.beat, seconds: $0.seconds) })
    }
}

/// Where an audio clip's file plays along the song's beats, from a beat
/// where so many seconds of it play: a clip that follows the song's tempo
/// (one with `source_bpm`) at its seconds a beat everywhere, one that
/// plays its file at its own speed through the song's tempo steps, its
/// seconds a beat those of where it is, and a warped one through its
/// markers, whose beats are the song's whatever its tempo.
public struct ClipTime {
    public var map: TempoMap
    /// A beat, and the second of the file played there.
    public var beat: Double
    public var seconds: Double
    /// Seconds of the file a beat at the clip's start, as the host gives it.
    public var secondsPerBeat: Double
    /// Whether the clip plays at its own speed through the tempo's steps.
    public var stepped: Bool
    /// Seconds of the file a second of the song: its repitch.
    public var speed: Double
    /// A warped clip's markers, and the song's beat their beat 0 is on.
    public var warp: WarpMap?
    public var origin: Double = 0

    /// `clipBeat` is the clip's own beat, where `secondsPerBeat` is read;
    /// `follows` whether the clip has a tempo of its own that the song's
    /// stretches it to.
    public init(map: TempoMap, beat: Double, seconds: Double, secondsPerBeat: Double, clipBeat: Double, follows: Bool) {
        self.map = map
        self.beat = beat
        self.seconds = seconds
        self.secondsPerBeat = secondsPerBeat
        stepped = !follows && map.constantTempo == nil
        speed = secondsPerBeat * map.tempo(atBeat: clipBeat) / 60
    }

    /// A warped clip whose beat 0 is on the song's beat `origin`.
    public init(warp: WarpMap, origin: Double) {
        map = .constant(120)
        beat = origin
        seconds = warp.startSeconds
        secondsPerBeat = warp.secondsPerBeat(atBeat: 0)
        stepped = false
        speed = 1
        self.warp = warp
        self.origin = origin
    }

    /// The second of the file played at a beat.
    public func seconds(atBeat b: Double) -> Double {
        if let warp { return warp.seconds(atBeat: b - origin) }
        return stepped ? seconds + (map.seconds(b) - map.seconds(beat)) * speed : seconds + (b - beat) * secondsPerBeat
    }

    /// The beat a second of the file plays on.
    public func beat(atSeconds s: Double) -> Double {
        if let warp { return origin + warp.beat(atSeconds: s) }
        guard secondsPerBeat > 0, speed > 0 else { return beat }
        return stepped ? map.beat(map.seconds(beat) + (s - seconds) / speed) : beat + (s - seconds) / secondsPerBeat
    }

    /// The beats from `from` to `to` as pieces each at one rate: a piece a
    /// tempo step for a clip at its own speed, a stretch between markers
    /// for a warped one, else one; each with the second of the file at its
    /// start and the file's seconds a beat.
    public func pieces(from: Double, to: Double) -> [(from: Double, to: Double, seconds: Double, secondsPerBeat: Double)] {
        if let warp {
            return warp.pieces(from: from - origin, to: to - origin).map { ($0.from + origin, $0.to + origin, $0.seconds, $0.secondsPerBeat) }
        }
        guard stepped else { return to > from ? [(from, to, seconds(atBeat: from), secondsPerBeat)] : [] }
        return map.pieces(from: from, to: to).map { ($0.from, $0.to, seconds(atBeat: $0.from), 60 / $0.bpm * speed) }
    }
}

extension Arrangement {
    /// The song's tempo map, from the host's steps.
    public var tempoMap: TempoMap {
        TempoMap(tempoSteps.map { TempoMap.Step(beat: $0.beat, seconds: $0.seconds, bpm: $0.bpm) })
    }
}
