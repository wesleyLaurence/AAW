import AppKit
import Observation
import SwiftUI

/// The size of the agent panel's text: the conversation, its cards and
/// lists, and the field, for every song, kept in the app's defaults across
/// launches. ⌘+ and ⌘− step it while the panel has the keys, ⌘0 puts it
/// back, and Settings › Agent chooses it. Every size in the panel is drawn
/// at its usual points times `scale`, so the panel grows as a whole; its
/// header and the conversations' popover stay at the window's size.
@MainActor
@Observable
public final class AgentText {
    public static let shared = AgentText(defaults: .standard)

    /// The sizes offered, in points of the conversation's text.
    public nonisolated static let sizes: [CGFloat] = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24]
    public nonisolated static let usual: CGFloat = 13
    static let sizeKey = "agent.textSize"

    @ObservationIgnored private let defaults: UserDefaults

    /// The conversation's text in points, one of `sizes`.
    public var size: CGFloat {
        didSet { if size != oldValue { defaults.set(Double(size), forKey: Self.sizeKey) } }
    }

    public init(defaults: UserDefaults) {
        self.defaults = defaults
        let kept = (defaults.object(forKey: Self.sizeKey) as? Double).map { CGFloat($0) }
        size = kept.flatMap { Self.sizes.contains($0) ? $0 : nil } ?? Self.usual
    }

    /// How much bigger than usual the panel is drawn.
    public var scale: CGFloat { size / Self.usual }

    public var canGrow: Bool { size < Self.sizes.last! }
    public var canShrink: Bool { size > Self.sizes.first! }

    /// The next size up, or down; at either end it stays.
    public func grow() { size = Self.sizes.first { $0 > size } ?? size }
    public func shrink() { size = Self.sizes.last { $0 < size } ?? size }
    public func reset() { size = Self.usual }

    /// A size as the Settings menu names it: "13 pt (Default)".
    public nonisolated static func name(_ size: CGFloat) -> String {
        "\(Int(size)) pt" + (size == usual ? " (Default)" : "")
    }

    /// Points drawn at the usual size, at the chosen one.
    static func points(_ usual: CGFloat) -> CGFloat {
        usual * shared.scale
    }

    /// The system font at the chosen size of what is usually `size` points.
    static func font(_ size: CGFloat, weight: Font.Weight = .regular, design: Font.Design = .default) -> Font {
        .system(size: points(size), weight: weight, design: design)
    }
}
