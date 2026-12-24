import AAWCore
import XCTest
@testable import AAWApp

/// The project index, the close decision, and a project named by Save As…
/// through the app's own model and host.
final class ProjectsTests: XCTestCase {
    private var scratch: URL!

    /// The registry of hosts in a short folder, as socket paths are short,
    /// and a data folder that is not the person's. Set once: the Rust core
    /// reads them from the environment.
    private static let folders: URL = {
        let root = URL(fileURLWithPath: "/tmp/aaw-\(UUID().uuidString.prefix(8))")
        setenv("AAW_HOST_DIR", root.appendingPathComponent("hosts").path, 1)
        setenv("AAW_DATA_DIR", root.appendingPathComponent("data").path, 1)
        setenv("AAW_WORKSPACE", root.appendingPathComponent("workspace").path, 1)
        return root
    }()

    override func setUpWithError() throws {
        _ = Self.folders
        // A project's panel starts its agent when shown; a program that
        // ends at once stands in, so no test runs the person's Claude Code.
        setenv(ClaudeCode.override, "/usr/bin/true", 1)
        scratch = SongModel.normal(FileManager.default.temporaryDirectory.appendingPathComponent("aaw projects \(UUID().uuidString)"))
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: scratch)
    }

    override class func tearDown() {
        try? FileManager.default.removeItem(at: folders)
    }

    /// A project's folder with a song file in it.
    private func project(_ name: String) throws -> URL {
        let song = scratch.appendingPathComponent(name).appendingPathComponent("song.yaml")
        try FileManager.default.createDirectory(at: song.deletingLastPathComponent(), withIntermediateDirectories: true)
        try "session: {length_beats: 16}\n".write(to: song, atomically: true, encoding: .utf8)
        return song
    }

    private func index() -> ProjectIndex {
        ProjectIndex(file: scratch.appendingPathComponent("data/projects.json"))
    }

    func testTheIndexKeepsProjectsNewestFirst() throws {
        var index = index()
        XCTAssertFalse(index.existed)
        XCTAssertEqual(index.entries, [])
        let (one, two) = (try project("One"), try project("Two"))
        index.note(one, title: "One", untitled: false, id: "one-id", at: Date(timeIntervalSince1970: 100))
        index.note(two, title: "Second", untitled: true, at: Date(timeIntervalSince1970: 200))
        XCTAssertEqual(index.entries.map(\.title), ["Second", "One"])
        XCTAssertEqual(index.entries.map(\.name), ["Two", "One"])
        // Opened again, a project comes first and takes its new title.
        index.note(one, title: "First", untitled: false, at: Date(timeIntervalSince1970: 300))
        XCTAssertEqual(index.entries.map(\.title), ["First", "Second"])
        XCTAssertEqual(index.entries.map(\.untitled), [false, true])
        // Kept is for a project that should be listed without being opened.
        index.keep(two, title: "Other", untitled: false, at: Date(timeIntervalSince1970: 400))
        XCTAssertEqual(index.entries.map(\.title), ["First", "Second"])

        // What is written is what is read, and what `daw projects --all` reads.
        try index.save()
        let read = self.index()
        XCTAssertTrue(read.existed)
        XCTAssertEqual(read.entries, index.entries)
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: index.file)) as? [String: [[String: Any]]]
        let first = try XCTUnwrap(json?["projects"]?.first)
        XCTAssertEqual(first["path"] as? String, one.path)
        XCTAssertEqual(first["title"] as? String, "First")
        XCTAssertEqual(first["untitled"] as? Bool, false)
        XCTAssertEqual(first["opened"] as? Double, 300)
        XCTAssertNotNil(first["bookmark"] as? String)
        // The ID is kept when a later note has none, and left out when unknown.
        XCTAssertEqual(first["id"] as? String, "one-id")
        XCTAssertNil(try XCTUnwrap(json?["projects"]?.last)["id"])

        index.remove(one)
        XCTAssertEqual(index.entries.map(\.title), ["Second"])
        // A file that does not read is an empty index, and one with only the
        // fields another writer gave is read.
        try "not json".write(to: index.file, atomically: true, encoding: .utf8)
        XCTAssertEqual(self.index().entries, [])
        try #"{"projects": [{"path": "/music/Beat/song.yaml"}]}"#.write(to: index.file, atomically: true, encoding: .utf8)
        XCTAssertEqual(self.index().entries, [ProjectIndex.Entry(path: "/music/Beat/song.yaml", title: "", untitled: false, opened: 0)])
    }

    func testAMovedProjectIsFoundAgainAndALostOneIsMarked() throws {
        var index = index()
        let (moving, staying, going) = (try project("Moving"), try project("Staying"), try project("Going"))
        for (n, song) in [moving, staying, going].enumerated() {
            index.note(song, title: ProjectIndex.name(of: song), untitled: n == 1, at: Date(timeIntervalSince1970: Double(n)))
        }
        // The Finder renames one folder into another, and one is deleted.
        let files = FileManager.default
        let renamed = scratch.appendingPathComponent("Elsewhere/Moved")
        try files.createDirectory(at: renamed.deletingLastPathComponent(), withIntermediateDirectories: true)
        try files.moveItem(at: moving.deletingLastPathComponent(), to: renamed)
        try files.removeItem(at: going.deletingLastPathComponent())

        index.resolve { $0 == renamed.appendingPathComponent("song.yaml") }
        let found = Dictionary(uniqueKeysWithValues: index.entries.map { ($0.title, $0) })
        XCTAssertEqual(found["Moving"]?.path, renamed.appendingPathComponent("song.yaml").path)
        XCTAssertEqual(found["Moving"]?.missing, false)
        // Whether it has a name is asked of where it is now.
        XCTAssertEqual(found["Moving"]?.untitled, true)
        XCTAssertEqual(found["Staying"]?.path, staying.path)
        XCTAssertEqual(found["Staying"]?.untitled, false)
        XCTAssertEqual(found["Going"]?.missing, true)
        XCTAssertEqual(found["Going"]?.path, going.path)
        // Its bookmark is the moved project's, so a second move is followed too.
        let again = scratch.appendingPathComponent("Again")
        try files.moveItem(at: renamed, to: again)
        index.resolve { _ in false }
        XCTAssertEqual(index.entries.first { $0.title == "Moving" }?.path, again.appendingPathComponent("song.yaml").path)
        // A project put back is found where it was.
        _ = try project("Going")
        index.resolve { _ in false }
        XCTAssertEqual(index.entries.first { $0.title == "Going" }?.missing, false)

        // Clear Menu keeps what is open and what has no name yet.
        index.note(staying, title: "Staying", untitled: true)
        index.clear(keeping: [again.appendingPathComponent("song.yaml").path])
        XCTAssertEqual(Set(index.entries.map(\.title)), ["Moving", "Staying"])
    }

    func testAProjectMovedWhileTheAppWasClosedIsKnownByItsID() throws {
        var index = index()
        let (moving, staying) = (try project("Moving"), try project("Staying"))
        index.note(moving, title: "Moving", untitled: false, id: "m", at: Date(timeIntervalSince1970: 1))
        index.note(staying, title: "Staying", untitled: false, id: "s", at: Date(timeIntervalSince1970: 2))
        // Copied to another disk and the original deleted: no bookmark finds
        // it, and the ID does. Its row moves rather than a missing one staying.
        let elsewhere = scratch.appendingPathComponent("Elsewhere/Moved/song.yaml")
        try FileManager.default.createDirectory(at: elsewhere.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: moving, to: elsewhere)
        try FileManager.default.removeItem(at: moving.deletingLastPathComponent())
        XCTAssertFalse(index.taken("m", byAnotherThan: elsewhere), "the original is gone")
        index.note(elsewhere, title: "Moved", untitled: false, id: "m", at: Date(timeIntervalSince1970: 3))
        XCTAssertEqual(index.entries.map(\.path), [elsewhere.path, staying.path])
        // Duplicated in the Finder with the original still there: the copy's
        // ID is taken, and the app gives the copy one of its own.
        let copy = scratch.appendingPathComponent("Staying copy/song.yaml")
        try FileManager.default.copyItem(at: staying.deletingLastPathComponent(), to: copy.deletingLastPathComponent())
        XCTAssertTrue(index.taken("s", byAnotherThan: copy))
        XCTAssertFalse(index.taken("s", byAnotherThan: staying))
        XCTAssertFalse(index.taken("new", byAnotherThan: copy))
        index.note(copy, title: "Staying copy", untitled: false, id: "new", at: Date(timeIntervalSince1970: 4))
        XCTAssertEqual(index.entries.map(\.id), ["new", "m", "s"])
    }

    @MainActor
    func testAProjectFileNamesItsSong() throws {
        let song = try project("Beat")
        let file = song.deletingLastPathComponent().appendingPathComponent("Beat.aaw")
        try "# An AAW project.\nformat: 1\nid: abc\nsong: song.yaml\n".write(to: file, atomically: true, encoding: .utf8)
        XCTAssertEqual(try AppDelegate.songFile(file), song)
        XCTAssertEqual(try AppDelegate.songFile(song.deletingLastPathComponent()), song)
        XCTAssertEqual(try AppDelegate.songFile(song), song)
        XCTAssertEqual(projectId(song: song.path), "abc")
        // One that is gone names the folder's song; one that does not read says why.
        XCTAssertEqual(try AppDelegate.songFile(song.deletingLastPathComponent().appendingPathComponent("Gone.aaw")), song)
        try "format: 1\nid: abc\nsong: ../other.yaml\n".write(to: file, atomically: true, encoding: .utf8)
        XCTAssertThrowsError(try AppDelegate.songFile(file)) { error in
            XCTAssertTrue(SongModel.reason(error).contains("not a file in its folder"), SongModel.reason(error))
        }
        // The extension comes from the bundle's declaration, which the test process has none of.
        XCTAssertEqual(AppDelegate.projectType.identifier, "local.aaw.project")
    }

    func testClosingAsksOnlyAboutAnUntitledProjectThatHoldsSomething() {
        XCTAssertEqual(Closing.of(untitled: false, untouched: false), .close)
        XCTAssertEqual(Closing.of(untitled: false, untouched: true), .close)
        XCTAssertEqual(Closing.of(untitled: true, untouched: true), .delete)
        XCTAssertEqual(Closing.of(untitled: true, untouched: false), .ask)
    }

    /// Lets what the host reported reach the model, until `done`.
    @MainActor
    private func wait(for what: String, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(10)
        while !done(), Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertTrue(done(), what)
    }

    @MainActor
    func testBrowserAddsDevicesAndRefusesIncompatibleRows() throws {
        let model = try SongModel(url: project("Browser"))
        defer { model.close() }
        XCTAssertFalse(model.canAddBrowserDevice("reverb", to: nil))
        XCTAssertFalse(model.canAddBrowserDevice("sampler", to: .master))
        model.addBrowserDevice("sampler", to: nil)
        wait(for: "new sampler track") { model.arrangement.tracks.count == 1 }
        let track = model.arrangement.tracks[0]
        XCTAssertTrue(track.midi)
        XCTAssertEqual(track.instrument, "sampler")
        model.addBrowserDevice("delay", to: .track(track.key))
        wait(for: "delay") { model.arrangement.tracks[0].effects.count == 1 }
        model.addBrowserDevice("filter", to: .track(track.key), index: 0)
        wait(for: "inserted filter") { model.arrangement.tracks[0].effects.count == 2 }
        XCTAssertEqual(model.arrangement.tracks[0].effects.map(\.kind), ["filter", "delay"])
        model.addBrowserDevice("reverb", to: .master)
        wait(for: "master reverb") { model.arrangement.master.effects.count == 1 }
        model.addTrack()
        wait(for: "audio track") { model.arrangement.tracks.count == 2 }
        let audio = try XCTUnwrap(model.arrangement.tracks.first { !$0.midi })
        XCTAssertFalse(model.canAddBrowserDevice("sampler", to: .track(audio.key)))
        XCTAssertEqual(model.browser.library, libraryPath(song: "/another/project/song.yaml"))
    }

    @MainActor
    func testTheBrowsersSynthAndPatchesMakeTracksAndLoadIntoThem() throws {
        let model = try SongModel(url: project("Patches"))
        defer { model.close() }
        // The factory patches are listed, and a search narrows them by name and tag.
        model.browser.refreshPatches()
        wait(for: "the patches read") { !model.browser.patches.isEmpty }
        let patches = model.browser.patches
        XCTAssertEqual(patches.prefix(3).map(\.name), ["Init", "Sub Bass", "Reese"])
        XCTAssertTrue(patches.allSatisfy(\.factory))
        let kick = try XCTUnwrap(patches.first { $0.name == "Kick" })
        XCTAssertTrue(Browser.matches(kick, "") && Browser.matches(kick, "drum") && Browser.matches(kick, "KICK perc"))
        XCTAssertFalse(Browser.matches(kick, "kick pad"))
        XCTAssertFalse(model.canAddBrowserDevice("synth", to: .master))
        // Synth under the tracks, then a patch on the track it made.
        model.addBrowserDevice("synth", to: nil)
        wait(for: "new synth track") { model.arrangement.tracks.count == 1 }
        let track = model.arrangement.tracks[0]
        XCTAssertEqual(track.id, "synth-1")
        XCTAssertEqual(track.instrument, "synth")
        XCTAssertNil(track.synth?.patch)
        model.addBrowserDevice("synth", to: .track(track.key), patch: "Soft Pad")
        wait(for: "the patch loaded") { model.arrangement.tracks[0].synth?.patch == "Soft Pad" }
        XCTAssertEqual(model.arrangement.tracks[0].synth?.oscillators.map(\.name), ["a", "sub"])
        // A patch under the tracks makes a track named after it.
        model.addBrowserDevice("synth", to: nil, patch: "Bright Lead")
        wait(for: "a track named after the patch") { model.arrangement.tracks.count == 2 }
        XCTAssertEqual(model.arrangement.tracks[1].id, "bright-lead")
        XCTAssertEqual(model.arrangement.tracks[1].synth?.patch, "Bright Lead")
        XCTAssertEqual(model.detail, .devices)
    }

    @MainActor
    func testAVersionIsSavedAndRevertedTo() throws {
        let model = try SongModel(url: project("Versions"))
        defer { model.close() }
        XCTAssertEqual(model.versions(), [])
        XCTAssertEqual(SongModel.nextVersionName(after: []), "Mix 1")
        try model.saveVersion("Mix 1", replace: false)
        XCTAssertThrowsError(try model.saveVersion("Mix 1", replace: false))
        model.addTrack()
        wait(for: "the track") { model.arrangement.tracks.count == 1 }
        XCTAssertEqual(model.versions().map(\.current), [false])
        model.restoreVersion("Mix 1")
        wait(for: "the version") { model.arrangement.tracks.isEmpty }
        let versions = model.versions()
        XCTAssertEqual(versions.map(\.name), ["Mix 1", "Before Mix 1"])
        XCTAssertEqual(versions.map(\.current), [true, false])
        XCTAssertTrue(SongModel.versionTip(versions[0]).hasPrefix("Saved "))
        XCTAssertTrue(SongModel.versionTip(versions[0]).hasSuffix("the song is this version now"))
        XCTAssertEqual(SongModel.nextVersionName(after: versions.map(\.name)), "Mix 2")
        XCTAssertEqual(SongModel.nextVersionName(after: ["Mix 9", "Notes 1", "Mix 10a"]), "Mix 10")
        XCTAssertEqual(SongModel.nextVersionName(after: ["Mix 3", "Mix \(Int.max)"]), "Mix 4", "a number past any count is no count")
        // One undo takes the song back to what it was.
        model.undo()
        wait(for: "undone") { model.arrangement.tracks.count == 1 }
    }

    @MainActor
    func testSaveAsMovesAnUntitledProjectAndCopiesANamedOne() throws {
        let made = SongModel.normal(URL(fileURLWithPath: try projectNewUntitled()))
        XCTAssertEqual(ProjectIndex.name(of: made), "Untitled")
        let model = try SongModel(url: made)
        XCTAssertEqual(model.arrangement.title, "Untitled")
        XCTAssertEqual(model.arrangement.tempo, 120)
        // The project file is named for the folder and carries the ID.
        let id = try XCTUnwrap(model.projectID)
        XCTAssertEqual(id.count, 36)
        XCTAssertTrue(FileManager.default.fileExists(atPath: made.deletingLastPathComponent().appendingPathComponent("Untitled.aaw").path))
        XCTAssertEqual(model.arrangement.lengthBeats, 32, "an empty song is eight bars")
        XCTAssertTrue(model.untitled && model.untouched)
        XCTAssertEqual(Closing.of(untitled: model.untitled, untouched: model.untouched), .delete)

        model.addTrack()
        wait(for: "the track") { model.arrangement.tracks.count == 1 }
        XCTAssertFalse(model.untouched)
        XCTAssertEqual(Closing.of(untitled: model.untitled, untouched: model.untouched), .ask)

        // The model knows its new place when Save As… returns.
        var moves: [URL] = []
        model.onMoved = { moves.append($0) }
        let named = scratch.appendingPathComponent("My Beat")
        try model.saveAs(named)
        XCTAssertEqual(model.url, named.appendingPathComponent("song.yaml"))
        XCTAssertFalse(model.untitled)
        XCTAssertEqual(moves, [made])
        XCTAssertEqual(model.formerURLs, [made])
        XCTAssertFalse(FileManager.default.fileExists(atPath: made.deletingLastPathComponent().path))
        // The file moved with it, named for the new folder, with the same ID.
        XCTAssertEqual(model.projectID, id)
        XCTAssertEqual(try AppDelegate.songFile(named.appendingPathComponent("My Beat.aaw")), model.url)
        XCTAssertFalse(FileManager.default.fileExists(atPath: named.appendingPathComponent("Untitled.aaw").path))
        wait(for: "the title") { model.arrangement.title == "My Beat" }
        XCTAssertEqual(model.activity.first?.label, "Saved as My Beat")
        // The host's own report of the move is not a second one.
        XCTAssertEqual(moves, [made])
        // Undo is still the track.
        XCTAssertEqual(model.undoStep?.label, "Add track track-1")
        XCTAssertEqual(Closing.of(untitled: model.untitled, untouched: model.untouched), .close)

        // With a name, Save As… is a copy that the model carries on in.
        let copy = scratch.appendingPathComponent("My Beat copy")
        try model.saveAs(copy)
        XCTAssertEqual(model.url, copy.appendingPathComponent("song.yaml"))
        XCTAssertEqual(model.formerURLs, [made, named.appendingPathComponent("song.yaml")])
        // The copy's file is its own, with an ID of its own, and the original keeps its.
        let copyID = try XCTUnwrap(model.projectID)
        XCTAssertNotEqual(copyID, id)
        XCTAssertEqual(projectId(song: copy.appendingPathComponent("song.yaml").path), copyID)
        XCTAssertEqual(projectId(song: named.appendingPathComponent("song.yaml").path), id)
        try model.renewProjectID()
        XCTAssertNotEqual(model.projectID, copyID)
        XCTAssertEqual(projectId(song: model.url.path), model.projectID)
        XCTAssertTrue(FileManager.default.fileExists(atPath: named.appendingPathComponent("song.yaml").path))
        wait(for: "the copy's title") { model.arrangement.title == "My Beat copy" }
        // A name that is taken is refused, in the host's words.
        XCTAssertThrowsError(try model.saveAs(named)) { error in
            XCTAssertTrue(SongModel.reason(error).contains("already there"), SongModel.reason(error))
        }
        XCTAssertEqual(model.url, copy.appendingPathComponent("song.yaml"))

        // The original opens once the copy stops answering for its path.
        XCTAssertThrowsError(try SongModel(url: named.appendingPathComponent("song.yaml")))
        model.release(named.appendingPathComponent("song.yaml"))
        XCTAssertEqual(model.formerURLs, [made])
        let original = try SongModel(url: named.appendingPathComponent("song.yaml"))
        XCTAssertEqual(original.arrangement.title, "My Beat")
        original.close()
        model.close()
    }
}
