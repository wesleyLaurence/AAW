import AAWCore
import AppKit
import XCTest
@testable import AAWApp

/// The loop L turns on with nothing selected and no earlier loop.
final class LoopTests: XCTestCase {
    /// A 16-bar song in 4/4 with a verse over bars 5–8.
    private let verse = SectionView(key: 1, id: "verse", at: 16, lengthBeats: 16)

    private func loop(cue: Double, sections: [SectionView] = [], end: Double = 64) -> LoopRegion? {
        SongModel.defaultLoop(cue: cue, sections: sections, barBeats: 4, lengthBeats: end)
    }

    func testTheSectionAtTheCueIsLooped() {
        XCTAssertEqual(loop(cue: 21, sections: [verse]), LoopRegion(start: 16, length: 16))
    }

    func testOutsideASectionTheBarAtTheCueIsLooped() {
        XCTAssertEqual(loop(cue: 9.5, sections: [verse]), LoopRegion(start: 8, length: 4))
    }

    func testABarCutByTheEndIsLoopedToTheEnd() {
        XCTAssertEqual(loop(cue: 61, end: 62), LoopRegion(start: 60, length: 2))
    }

    func testPastTheEndTheLastBarIsLooped() {
        XCTAssertEqual(loop(cue: 64), LoopRegion(start: 60, length: 4), "at the end")
        XCTAssertEqual(loop(cue: 150), LoopRegion(start: 60, length: 4), "far past it")
        XCTAssertEqual(loop(cue: 70, end: 62), LoopRegion(start: 60, length: 2), "an end inside a bar")
    }

    func testTheLoopIsAlwaysInsideTheSong() {
        for cue in stride(from: 0.0, through: 200, by: 0.75) {
            guard let r = loop(cue: cue, sections: [verse], end: 62) else { return XCTFail("none at \(cue)") }
            XCTAssertGreaterThan(r.length, 0, "at \(cue)")
            XCTAssertGreaterThanOrEqual(r.start, 0, "at \(cue)")
            XCTAssertLessThanOrEqual(r.start + r.length, 62, "at \(cue)")
        }
    }

    func testASongWithNoLengthHasNoLoop() {
        XCTAssertNil(loop(cue: 0, end: 0))
    }
}

/// ⌘L loops, as Ableton's Loop Selection, and L alone still does.
final class LoopKeyTests: XCTestCase {
    @MainActor
    func testTransportsLoopIsCommandL() throws {
        _ = NSApplication.shared
        let menu = AppDelegate(launch: Launch(arguments: []))
            .mainMenu().items.compactMap(\.submenu).first { $0.title == "Transport" }
        let loop = try XCTUnwrap(menu?.items.first { $0.title == "Loop" })
        XCTAssertEqual(loop.keyEquivalent, "l")
        XCTAssertEqual(loop.keyEquivalentModifierMask, .command)
    }

    @MainActor
    func testLAloneLoopsThroughTheWindowAndLeavesOtherKeys() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("aaw loop key \(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let song = folder.appendingPathComponent("song.yaml")
        try "session: {length_beats: 16, tempo: 120}\ntracks:\n- id: drums\n".write(to: song, atomically: true, encoding: .utf8)
        let model = try SongModel(url: song)
        let controller = SongWindowController(model: model, size: CGSize(width: 900, height: 600), asks: false)
        defer {
            model.close()
            try? FileManager.default.removeItem(at: folder)
        }
        let window = try XCTUnwrap(controller.window)
        func key(_ characters: String, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                             windowNumber: window.windowNumber, context: nil, characters: characters,
                             charactersIgnoringModifiers: characters, isARepeat: false, keyCode: 37)!
        }
        func wait(_ done: () -> Bool) {
            let end = Date().addingTimeInterval(2)
            while !done(), Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        }
        XCTAssertNil(model.transport.loopRegion)
        // With ⌘ it is the menu's, and with Shift nobody's.
        XCTAssertFalse(window.performKeyEquivalent(with: key("l", .command)))
        XCTAssertFalse(window.performKeyEquivalent(with: key("L", .shift)))
        XCTAssertTrue(window.performKeyEquivalent(with: key("l")))
        wait { model.transport.loopRegion != nil }
        XCTAssertNotNil(model.transport.loopRegion)
        XCTAssertTrue(window.performKeyEquivalent(with: key("l")))
        wait { model.transport.loopRegion == nil }
        XCTAssertNil(model.transport.loopRegion)
    }
}
