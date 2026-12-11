import AppKit
import XCTest
@testable import AAWApp

/// The agent panel's text size: kept across launches, stepped by ⌘+ and ⌘−
/// while the panel has the keys, which otherwise zoom the timeline.
final class AgentTextTests: XCTestCase {
    private func fresh() -> UserDefaults {
        let suite = "aaw.tests.agenttext.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        return defaults
    }

    @MainActor
    func testTheSizeStepsStopsAtItsEndsAndIsKept() {
        let defaults = fresh()
        let text = AgentText(defaults: defaults)
        XCTAssertEqual(text.size, 13)
        XCTAssertEqual(text.scale, 1)
        text.grow()
        XCTAssertEqual(text.size, 14)
        XCTAssertEqual(AgentText(defaults: defaults).size, 14, "the size is kept")
        for _ in 0..<20 { text.grow() }
        XCTAssertEqual(text.size, 24)
        XCTAssertFalse(text.canGrow)
        for _ in 0..<20 { text.shrink() }
        XCTAssertEqual(text.size, 10)
        XCTAssertFalse(text.canShrink)
        XCTAssertTrue(text.canGrow)
        text.reset()
        XCTAssertEqual(text.size, 13)
        defaults.set(13.5, forKey: AgentText.sizeKey)
        XCTAssertEqual(AgentText(defaults: defaults).size, 13, "a size the menu does not offer is the usual one")
        XCTAssertEqual(AgentText.name(13), "13 pt (Default)")
        XCTAssertEqual(AgentText.name(18), "18 pt")
    }

    @MainActor
    func testTheComposerTakesTheSizeAndGrows() {
        let (_, text) = ComposerTextView.make()
        text.frame = NSRect(x: 0, y: 0, width: 300, height: 20)
        var heights: [CGFloat] = []
        text.onHeight = { heights.append($0) }
        let usual = text.wantedHeight
        text.size(20)
        XCTAssertEqual(text.font?.pointSize, 20)
        XCTAssertGreaterThan(text.wantedHeight, usual)
        XCTAssertEqual(heights.last, text.wantedHeight, "the field is told its new height")

        var focused = 0
        text.onFocused = { focused += 1 }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 100), styleMask: [.titled], backing: .buffered, defer: true)
        window.contentView?.addSubview(text)
        XCTAssertTrue(window.makeFirstResponder(text))
        XCTAssertEqual(focused, 1, "the field taking the keys says so")
    }

    /// A click in the agent panel gives it ⌘+, ⌘− and ⌘0, which the View
    /// menu then names for the text; a click elsewhere, or the panel
    /// hidden, gives them back to the timeline.
    @MainActor
    func testTheZoomKeysSizeTheTextWhileThePanelHasThem() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("aaw agent text \(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let song = folder.appendingPathComponent("song.yaml")
        try "session: {length_beats: 16, tempo: 120}\ntracks:\n- id: drums\n".write(to: song, atomically: true, encoding: .utf8)
        // Shown from the start, so the panel does not start its process.
        UserDefaults.standard.set(true, forKey: "agent.shown")
        let shared = AgentText.shared.size
        let model = try SongModel(url: song)
        let controller = SongWindowController(model: model, size: CGSize(width: 900, height: 600), asks: false)
        defer {
            AgentText.shared.size = shared
            UserDefaults.standard.removeObject(forKey: "agent.shown")
            model.close()
            try? FileManager.default.removeItem(at: folder)
        }
        let window = try XCTUnwrap(controller.window)
        let content = try XCTUnwrap(window.contentView)
        func click(x: CGFloat, y: CGFloat) {
            // y from the top, as SwiftUI's frame is.
            let point = content.convert(NSPoint(x: x, y: content.isFlipped ? y : content.bounds.height - y), to: nil)
            let event = NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: 0,
                                           windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            controller.click(event)
        }
        func item(_ action: Selector) -> NSMenuItem {
            let item = NSMenuItem(title: "", action: action, keyEquivalent: "")
            _ = controller.validateMenuItem(item)
            return item
        }
        model.agent.frame = CGRect(x: 600, y: 0, width: 300, height: 600)
        AgentText.shared.size = 13

        click(x: 100, y: 300)
        XCTAssertFalse(controller.agentHasKeys)
        XCTAssertEqual(item(#selector(SongWindowController.zoomIn(_:))).title, "Zoom In")
        controller.zoomIn(nil)
        XCTAssertEqual(AgentText.shared.size, 13, "with the timeline's keys ⌘+ zooms it")

        click(x: 700, y: 300)
        XCTAssertTrue(controller.agentHasKeys)
        XCTAssertEqual(item(#selector(SongWindowController.zoomIn(_:))).title, "Bigger Text")
        XCTAssertEqual(item(#selector(SongWindowController.zoomOut(_:))).title, "Smaller Text")
        XCTAssertEqual(item(#selector(SongWindowController.zoomToFit(_:))).title, "Default Text Size")
        XCTAssertFalse(controller.validateMenuItem(item(#selector(SongWindowController.zoomToFit(_:)))), "at the usual size ⌘0 has nothing to do")
        controller.zoomIn(nil)
        controller.zoomIn(nil)
        XCTAssertEqual(AgentText.shared.size, 15)
        controller.zoomOut(nil)
        XCTAssertEqual(AgentText.shared.size, 14)
        controller.zoomToFit(nil)
        XCTAssertEqual(AgentText.shared.size, 13)

        AgentText.shared.size = 24
        XCTAssertFalse(controller.validateMenuItem(item(#selector(SongWindowController.zoomIn(_:)))), "no bigger than the largest")
        AgentText.shared.size = 13

        // The field taking the keys gives them to the panel; a click
        // elsewhere takes them back though the field keeps its focus.
        click(x: 100, y: 300)
        func composer(_ view: NSView) -> ComposerTextView? {
            (view as? ComposerTextView) ?? view.subviews.lazy.compactMap(composer).first
        }
        // SwiftUI puts the field in once the window is laid out.
        let end = Date().addingTimeInterval(3)
        while composer(content) == nil, Date() < end {
            content.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        }
        let field = try XCTUnwrap(composer(content), "the panel's field is in the window")
        XCTAssertTrue(window.makeFirstResponder(field))
        XCTAssertTrue(controller.agentHasKeys)
        click(x: 100, y: 300)
        XCTAssertFalse(controller.agentHasKeys, "the last click decides")

        model.agent.hasKeys = true
        model.showsAgent = false
        XCTAssertFalse(controller.agentHasKeys, "a hidden panel has no keys")
        XCTAssertEqual(item(#selector(SongWindowController.zoomOut(_:))).title, "Zoom Out")
        click(x: 700, y: 300)
        XCTAssertFalse(model.agent.hasKeys)
    }
}
