import AAWCore
import AppKit
import SwiftUI

/// The app's colors. The window is always dark, as an arrangement usually is.
enum Theme {
    static func gray(_ white: CGFloat, _ alpha: CGFloat = 1) -> NSColor {
        NSColor(srgbRed: white, green: white, blue: white, alpha: alpha)
    }

    static func rgb(_ hex: UInt32, _ alpha: CGFloat = 1) -> NSColor {
        NSColor(
            srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
            green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255,
            alpha: alpha
        )
    }

    static let background = gray(0.11)
    static let lane = gray(0.165)
    static let busLane = gray(0.135)
    static let header = gray(0.2)
    /// A group's header and lane: a shade apart from its tracks'.
    static let groupHeader = gray(0.235)
    static let groupLane = gray(0.15)
    static let busHeader = gray(0.17)
    /// Over the header of the selected row.
    static let selectedRow = gray(1, 0.1)
    /// Around a selected clip.
    static let selectedClip = gray(1)
    /// Behind a value that can be dragged.
    static let control = gray(0, 0.28)
    /// Where a dragged row would land.
    static let insertion = rgb(0x4aa8ff)
    static let ruler = gray(0.15)
    static let separator = gray(0.07)
    static let barLine = gray(1, 0.13)
    static let beatLine = gray(1, 0.08)
    static let gridLine = gray(1, 0.05)
    static let pastEnd = gray(0, 0.32)
    static let text = gray(0.9)
    static let dimText = gray(0.58)
    static let faintText = gray(0.42)
    static let playhead = gray(1)
    static let cue = rgb(0xffa23a)
    static let loop = rgb(0xc9ced6)
    static let mute = rgb(0xf2b134)
    static let solo = rgb(0x4aa8ff)
    /// A frozen track's clips: iced, since its file plays in their place.
    static let frozen = rgb(0x8fb8d8)
    /// A deactivated clip: gray, darker than a muted track's clips.
    static let inactiveClip = gray(0.3)
    /// A track's arm while it is armed, and Record while a take runs.
    static let record = rgb(0xe8503a)
    static let section = rgb(0x4c525d)
    /// A marker's flag in the ruler and its line down the lanes.
    static let marker = rgb(0xe6d25c)
    /// A warp marker of an audio clip, in the clip panel's editor.
    static let warpMarker = rgb(0xf2c443)
    /// The text in a marker's flag.
    static let markerText = gray(0.1)
    /// An automation lane's line and points, and the mark of what has one.
    static let automation = rgb(0xf0884a)
    static let automationLane = gray(0.125)
    /// The segment of a lane under the pointer, which a drag bends.
    static let bend = rgb(0x4aa8ff)
    /// The fill of a knob's bar in a device panel.
    static let knob = rgb(0x4d6f96)
    /// The Synth's modulation: a source's tab, and how far an entry reaches
    /// under a control.
    static let modulation = rgb(0x4fc9b0)
    /// The gain a compressor, a limiter or a clipper takes off, as its
    /// meter and display draw it.
    static let reduction = rgb(0xf2c443)
    /// A clip's waveform, over the clip's color.
    static let waveform = gray(0.05)

    /// Whose change it was, in the activity panel and on what it touched.
    static func color(of origin: Who) -> NSColor {
        switch origin {
        case .agent: rgb(0xb78cff)
        case .user: rgb(0x4aa8ff)
        case .external: rgb(0xe0a94a)
        }
    }

    /// The colors a track, a group, a return or a clip takes, by name, in
    /// the order of the grid of swatches: the song's palette.
    static let palette: [(name: String, color: NSColor)] = AAWCore.palette().map { ($0.name, rgb($0.rgb)) }
    private static let swatches = Dictionary(palette.map { ($0.name, $0.color) }, uniquingKeysWith: { a, _ in a })

    /// A color of the palette by its name; the first for a name it has not.
    static func swatch(_ name: String) -> NSColor {
        swatches[name] ?? palette[0].color
    }
}

extension Who {
    var name: String {
        switch self {
        case .agent: "agent"
        case .user: "you"
        case .external: "file"
        }
    }

    var color: Color { Color(nsColor: Theme.color(of: self)) }
}
