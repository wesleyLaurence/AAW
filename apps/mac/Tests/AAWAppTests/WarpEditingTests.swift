import AAWCore
import XCTest
@testable import AAWApp

final class WarpEditingTests: XCTestCase {
    /// Markers a song played live gives: a second at beat 0, half a second a
    /// beat to beat 8, then 0.4 s a beat to beat 16 where the band sped up.
    private let live = WarpMap([
        .init(beat: 0, seconds: 1), .init(beat: 8, seconds: 5), .init(beat: 16, seconds: 8.2),
    ])!

    func testAWarpPlaysEachStretchAtItsOwnSpeedAndTheNearestPairsOutside() {
        XCTAssertNil(WarpMap([.init(beat: 0, seconds: 0)]), "one marker is no warp")
        XCTAssertEqual(live.startSeconds, 1)
        XCTAssertEqual(live.seconds(atBeat: 4), 3, accuracy: 1e-12)
        XCTAssertEqual(live.seconds(atBeat: 12), 6.6, accuracy: 1e-12)
        XCTAssertEqual(live.beat(atSeconds: 6.6), 12, accuracy: 1e-12)
        // Before the first and after the last, the nearest pair's speed holds.
        XCTAssertEqual(live.seconds(atBeat: -2), 0, accuracy: 1e-12)
        XCTAssertEqual(live.seconds(atBeat: 20), 9.8, accuracy: 1e-12)
        XCTAssertEqual(live.beat(atSeconds: 0), -2, accuracy: 1e-12)
        XCTAssertEqual(live.secondsPerBeat(atBeat: 20), 0.4, accuracy: 1e-12)
    }

    func testAWarpIsCutIntoAPieceAStretch() {
        let pieces = live.pieces(from: 2, to: 20)
        XCTAssertEqual(pieces.map(\.from), [2, 8])
        XCTAssertEqual(pieces.map(\.to), [8, 20])
        XCTAssertEqual(pieces[0].seconds, 2, accuracy: 1e-12)
        XCTAssertEqual(pieces[1].secondsPerBeat, 0.4, accuracy: 1e-12)
        // The first and last markers start no piece: their pair's speed goes on.
        XCTAssertEqual(live.pieces(from: -4, to: 4).count, 1)
        XCTAssertEqual(live.pieces(from: 4, to: 4).count, 0)
    }

    func testAWarpedClipPlaysThroughItsMarkersOnTheSongsBeats() {
        // The clip on beat 32: its markers count from there, whatever the tempo.
        let time = ClipTime(warp: live, origin: 32)
        XCTAssertEqual(time.seconds(atBeat: 44), 6.6, accuracy: 1e-12)
        XCTAssertEqual(time.beat(atSeconds: 6.6), 44, accuracy: 1e-12)
        XCTAssertEqual(time.pieces(from: 34, to: 52).map(\.from), [34, 40])
        XCTAssertEqual(time.pieces(from: 34, to: 52).map { ($0.secondsPerBeat * 1e9).rounded() / 1e9 }, [0.5, 0.4])
    }

    func testAMarkerDraggedKeepsFromItsNeighborsAndTheFilesStart() {
        // Along the beats, its second with it.
        let moved = live.moving(1, toBeat: 9)!
        XCTAssertEqual(moved.markers[1], .init(beat: 9, seconds: 5))
        XCTAssertEqual(moved.seconds(atBeat: 4.5), 3, accuracy: 1e-12, "the stretch before it slower")
        // No further than a sixty-fourth of a beat from the next.
        XCTAssertEqual(live.moving(1, toBeat: 40)?.markers[1].beat, 16 - WarpMap.leastBeats)
        XCTAssertEqual(live.moving(2, toBeat: 2)?.markers[2].beat, 8 + WarpMap.leastBeats)
        // The first marker later pins its second later: beat 0 plays earlier
        // in the file, and no earlier than its start.
        XCTAssertEqual(live.moving(0, toBeat: 1)!.startSeconds, 1 - 4.0 / 7, accuracy: 1e-12)
        XCTAssertNil(live.moving(0, toBeat: 4), "beat 0 would play before the file")
        // The audio slid under it: another second at its beat, between its neighbors'.
        XCTAssertEqual(live.sliding(1, toSeconds: 4.5)?.markers[1], .init(beat: 8, seconds: 4.5))
        XCTAssertEqual(live.sliding(1, toSeconds: 0)?.markers[1].seconds, 1 + WarpMap.leastSeconds)
        XCTAssertEqual(live.sliding(1, toSeconds: 99)?.markers[1].seconds, 8.2 - WarpMap.leastSeconds)
        XCTAssertNil(live.moving(5, toBeat: 1))
    }

    func testAWarpedClipsFileStartsAndEndsWhereItsMarkersPutThem() {
        var clip = AudioClipView(
            key: 9, reference: "@9", sample: "song", at: 32, leadBeats: 0, lengthBeats: 16, loopBeats: nil, loopOffsetBeats: 0, tailBeats: 0,
            sourceStartSeconds: 1, sourceEndSeconds: 8.2, secondsPerBeat: 0.5, gainDb: 0, fadeInMs: 0, fadeOutMs: 0, fadeCurve: "equal_power",
            sourceBpm: nil, stretch: "preserve_pitch", transpose: 0, file: 3, active: true, color: nil, shownColor: "coral", warp: []
        )
        // Unwarped, at its speed at the start: the file's 10 s are 20 beats.
        XCTAssertEqual(AudioClipLayout(clip, tempo: 120, seconds: 10).fileEnd, 50)
        clip.warp = live.markers.map { WarpMarkerView(beat: $0.beat, seconds: $0.seconds) }
        let shape = AudioClipLayout(clip, tempo: 120, seconds: 10)
        XCTAssertEqual(shape.fileStart, 30, accuracy: 1e-12)
        XCTAssertEqual(shape.fileEnd ?? 0, 32 + 16 + 1.8 / 0.4, accuracy: 1e-12)
    }

    func testTheEditorFitsTheClipZoomsAboutThePointerAndSnapsToItsGrid() {
        var layout = WarpLayout()
        layout.width = 800
        (layout.spanFrom, layout.spanTo) = (0, 200)
        layout.fit(from: 32, to: 64)
        XCTAssertEqual(layout.x(32), 800 * 0.03 / 1.06, accuracy: 1e-9)
        XCTAssertEqual(layout.beat(atX: layout.x(64)), 64, accuracy: 1e-9)
        // Zoomed in about a point, the beat there stays there.
        let anchor = layout.beat(atX: 300)
        layout.zoom(by: 4, anchorX: 300)
        XCTAssertEqual(layout.beat(atX: 300), anchor, accuracy: 1e-9)
        // Its grid is the finest whose lines are 12 points apart or more.
        layout.pixelsPerBeat = 20
        XCTAssertEqual(layout.grid, 1)
        layout.pixelsPerBeat = 100
        XCTAssertEqual(layout.grid, 0.25)
        layout.pixelsPerBeat = 1
        XCTAssertEqual(layout.grid, 16)
        layout.pixelsPerBeat = 20
        XCTAssertEqual(layout.snapped(33.4, free: false), 33)
        XCTAssertEqual(layout.snapped(33.4567, free: true), 33.457)
        // Scrolled no further than a little before the span.
        layout.scroll(byX: -100_000)
        XCTAssertEqual(layout.first, -8)
        layout.scroll(byX: 100_000)
        XCTAssertEqual(layout.first, 200 - 40 + 8)
    }

    func testAPressTakesTheNearestMarkerWithinReach() {
        var layout = WarpLayout()
        (layout.width, layout.first, layout.pixelsPerBeat) = (800, 0, 10)
        XCTAssertEqual(layout.nearest([4, 4.6, 20], toX: 42), 0)
        XCTAssertEqual(layout.nearest([4, 4.6, 20], toX: 45), 1)
        XCTAssertNil(layout.nearest([4, 20], toX: 100))
    }

    func testOneAudioClipsMenuHasWarpToBeatsAndUnwarp() {
        let items = ContextMenu.clip(editor: "Audio Clip", canSplit: false, canJoin: false, follow: true)
        let warp = items.first { $0.title == "Warp" }
        XCTAssertEqual(warp?.children?.map(\.title), ["Warp to Beats", "Unwarp"])
        XCTAssertEqual(warp?.children?.map(\.action), [.warpToBeats, .unwarp])
        XCTAssertEqual(warp?.children?.map(\.enabled), [true, false], "only a warped clip is unwarped")
        let warped = ContextMenu.clip(editor: "Audio Clip", canSplit: false, canJoin: false, follow: true, warped: true)
        XCTAssertEqual(warped.first { $0.title == "Warp" }?.children?.map(\.enabled), [true, true])
        XCTAssertEqual(warped.first { $0.title == "Tempo" }?.children?.first?.enabled, false, "the tempo does not follow a warped clip")
        XCTAssertNil(ContextMenu.clip(editor: "Notes", canSplit: false, canJoin: false).first { $0.title == "Warp" })
    }

    func testTheEditorsMenuOnAMarkerAndInTheClear() {
        let on = ContextMenu.warp(onMarker: true, canDelete: true, warped: true, free: true)
        XCTAssertEqual(on.map(\.title), ["Delete Warp Marker", "", "Warp to Beats", "Unwarp"])
        XCTAssertEqual(ContextMenu.warp(onMarker: true, canDelete: false, warped: true, free: true).first?.enabled, false,
                       "two markers stay")
        let clear = ContextMenu.warp(onMarker: false, canDelete: false, warped: false, free: false)
        XCTAssertEqual(clear.map(\.title), ["Add Warp Marker Here", "", "Warp to Beats", "Unwarp"])
        XCTAssertEqual(clear.map(\.enabled), [true, true, false, false])
    }
}
