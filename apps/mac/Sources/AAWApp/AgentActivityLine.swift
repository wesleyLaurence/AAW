import AAWCore
import AppKit
import SwiftUI

/// The live line at the conversation's foot while the agent works: a small
/// picture in the agent's color that moves the way the work does, and the
/// step in words with a lighter band crossing them once a bar at the song's
/// tempo. A new step rises in as the last one rises out, and a step stays
/// at least `AgentActivity.hold`, so quick commands do not flicker. With
/// Reduce Motion the picture and the words hold still.
struct ActivityLine: View {
    let step: AgentActivity.Step
    let tempo: Double
    @State private var shown: AgentActivity.Step?
    @State private var since = Date.distantPast
    @State private var pending: Task<Void, Never>?
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        let current = shown ?? step
        ZStack(alignment: .leading) {
            HStack(spacing: AgentText.points(7)) {
                ActivityGlyph(kind: current.kind, tempo: tempo, still: still)
                    .frame(width: AgentText.points(14), height: AgentText.points(14))
                ShimmerText(text: current.label, period: AgentActivity.period(tempo: tempo), still: still)
            }
            .id(current)
            .transition(still ? .opacity : .asymmetric(
                insertion: .offset(y: AgentText.points(10)).combined(with: .opacity),
                removal: .offset(y: -AgentText.points(10)).combined(with: .opacity)
            ))
        }
        .frame(height: AgentText.points(20), alignment: .leading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .padding(.horizontal, 12)
        .onChange(of: step, initial: true) { _, step in take(step) }
        .onDisappear { pending?.cancel() }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(current.label)
        .accessibilityAddTraits(.updatesFrequently)
    }

    /// Shows a step now, or when the one shown has had its time.
    private func take(_ step: AgentActivity.Step) {
        pending?.cancel()
        guard step != shown else { return }
        let wait = shown == nil ? 0 : AgentActivity.wait(shownAt: since, now: Date())
        if wait <= 0 { show(step); return }
        pending = Task { @MainActor in
            try? await Task.sleep(for: .seconds(wait))
            guard !Task.isCancelled else { return }
            show(step)
        }
    }

    private func show(_ step: AgentActivity.Step) {
        withAnimation(.easeOut(duration: 0.28)) { shown = step }
        since = Date()
    }
}

/// The step's words in the dim text color, with a band of near-white
/// crossing them left to right once a period.
private struct ShimmerText: View {
    let text: String
    let period: Double
    let still: Bool

    static let dim = Color(nsColor: Theme.dimText)
    static let bright = Color(red: 0.97, green: 0.94, blue: 1)

    var body: some View {
        let label = Text(text)
            .font(AgentText.font(12, weight: .medium))
        if still {
            label.foregroundStyle(Self.dim).lineLimit(1).truncationMode(.tail)
        } else {
            TimelineView(.animation) { context in
                let phase = (context.date.timeIntervalSinceReferenceDate / period).truncatingRemainder(dividingBy: 1)
                let x = -0.35 + phase * 1.7
                label
                    .foregroundStyle(LinearGradient(
                        colors: [Self.dim, Self.bright, Self.dim],
                        startPoint: UnitPoint(x: x - 0.22, y: 0.5),
                        endPoint: UnitPoint(x: x + 0.22, y: 0.5)
                    ))
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
        }
    }
}

/// A kind of work's picture, drawn on a 14-point square and moving with
/// the clock; still, it is its first frame.
struct ActivityGlyph: View {
    let kind: AgentActivity.Kind
    let tempo: Double
    let still: Bool

    var body: some View {
        TimelineView(.animation(paused: still)) { context in
            let t = still ? 0 : context.date.timeIntervalSinceReferenceDate
            Canvas { ctx, size in
                ctx.scaleBy(x: size.width / 14, y: size.height / 14)
                Self.draw(kind, at: t, beat: 60 / max(tempo, 20), in: &ctx)
            }
        }
        .accessibilityHidden(true)
    }

    static let color = Who.agent.color

    /// 0 to 1 and back, once a period, `delay` later.
    static func pulse(_ t: Double, _ period: Double, delay: Double = 0) -> Double {
        0.5 - 0.5 * cos(2 * .pi * (t - delay) / period)
    }

    static func draw(_ kind: AgentActivity.Kind, at t: Double, beat: Double, in ctx: inout GraphicsContext) {
        let ink = GraphicsContext.Shading.color(color)
        let faint = GraphicsContext.Shading.color(color.opacity(0.45))
        let line = StrokeStyle(lineWidth: 1.3, lineCap: .round, lineJoin: .round)
        func stroke(_ path: Path, _ shading: GraphicsContext.Shading = ink) { ctx.stroke(path, with: shading, style: line) }
        func segment(_ a: CGPoint, _ b: CGPoint) -> Path { Path { $0.move(to: a); $0.addLine(to: b) } }
        func drawing(_ points: [CGPoint], period: Double) -> Path {
            let path = Path { $0.addLines(points) }
            return path.trimmedPath(from: 0, to: (t / period).truncatingRemainder(dividingBy: 1))
        }
        func tray() { stroke(Path { $0.addLines([CGPoint(x: 2, y: 9.5), CGPoint(x: 2, y: 12), CGPoint(x: 12, y: 12), CGPoint(x: 12, y: 9.5)]) }, faint) }
        func arrow(down: Bool) {
            let p = (t / 1.2).truncatingRemainder(dividingBy: 1)
            var c = ctx
            c.opacity = min(1, p * 2.5)
            c.translateBy(x: 0, y: down ? -3 + 4 * p : 3 - 4 * p)
            let tip: CGFloat = down ? 8 : 1.5, tail: CGFloat = down ? 1.5 : 8, wing: CGFloat = down ? 5.5 : 4
            c.stroke(Path { $0.move(to: CGPoint(x: 7, y: tail)); $0.addLine(to: CGPoint(x: 7, y: tip)); $0.move(to: CGPoint(x: 4.5, y: wing)); $0.addLine(to: CGPoint(x: 7, y: tip)); $0.addLine(to: CGPoint(x: 9.5, y: wing)) }, with: ink, style: line)
        }
        switch kind {
        case .thinking, .working:
            for i in 0..<3 {
                ctx.fill(Path(ellipseIn: CGRect(x: 1.1 + 4.5 * Double(i), y: 5.6, width: 2.8, height: 2.8)),
                         with: .color(color.opacity(0.25 + 0.75 * pulse(t, 1.2, delay: 0.2 * Double(i)))))
            }
        case .reading, .lookingUp, .files:
            stroke(Path(roundedRect: CGRect(x: 2, y: 1.5, width: 10, height: 11), cornerRadius: 2), faint)
            let y = 4.5 + 5 * pulse(t, 1.4)
            stroke(segment(CGPoint(x: 4.5, y: y), CGPoint(x: 9.5, y: y)))
        case .listening:
            for i in 0..<5 {
                let h = 10 * (0.3 + 0.7 * pulse(t, 0.9, delay: 0.15 * Double(i)))
                ctx.fill(Path(roundedRect: CGRect(x: 0.6 + 3 * Double(i), y: 7 - h / 2, width: 1.8, height: h), cornerRadius: 0.9), with: ink)
            }
        case .rendering:
            stroke(drawing([CGPoint(x: 1, y: 7), CGPoint(x: 3, y: 4), CGPoint(x: 5, y: 10), CGPoint(x: 7, y: 2.5), CGPoint(x: 9, y: 11.5), CGPoint(x: 11, y: 5), CGPoint(x: 13, y: 7)], period: 1.5))
        case .levels:
            for (i, period) in [1.3, 1.7, 1.1].enumerated() {
                let x = 3 + 4 * Double(i)
                stroke(segment(CGPoint(x: x, y: 1.5), CGPoint(x: x, y: 12.5)), faint)
                let y = 7 + 3 * sin(2 * .pi * t / period + Double(i))
                ctx.fill(Path(roundedRect: CGRect(x: x - 1.7, y: y - 1.1, width: 3.4, height: 2.2), cornerRadius: 0.8), with: ink)
            }
        case .sound:
            stroke(Path(ellipseIn: CGRect(x: 1.8, y: 1.8, width: 10.4, height: 10.4)), faint)
            let angle = 2 * .pi * t / 1.8
            stroke(segment(CGPoint(x: 7, y: 7), CGPoint(x: 7 + 4 * sin(angle), y: 7 - 4 * cos(angle))))
        case .notes:
            for i in 0..<3 {
                ctx.fill(Path(roundedRect: CGRect(x: 1 + 4.2 * Double(i), y: 9 - 3 * Double(i), width: 3.5, height: 2), cornerRadius: 1),
                         with: .color(color.opacity(0.25 + 0.75 * pulse(t, 1.2, delay: 0.25 * Double(i)))))
            }
        case .arranging:
            ctx.fill(Path(roundedRect: CGRect(x: 1, y: 2.5, width: 5, height: 3.5), cornerRadius: 1), with: faint)
            ctx.fill(Path(roundedRect: CGRect(x: 8 - 4 * pulse(t, 1.6), y: 8, width: 5, height: 3.5), cornerRadius: 1), with: ink)
        case .automation:
            stroke(drawing([CGPoint(x: 1, y: 11), CGPoint(x: 4, y: 11), CGPoint(x: 8, y: 4), CGPoint(x: 13, y: 4)], period: 1.5))
        case .tempo:
            stroke(Path { $0.addLines([CGPoint(x: 4, y: 12.5), CGPoint(x: 6, y: 1.5), CGPoint(x: 8, y: 1.5), CGPoint(x: 10, y: 12.5)]); $0.closeSubpath() }, faint)
            let angle = 0.42 * sin(.pi * t / beat)
            stroke(segment(CGPoint(x: 7, y: 11), CGPoint(x: 7 + 7.5 * sin(angle), y: 11 - 7.5 * cos(angle))))
        case .searching:
            var c = ctx
            c.translateBy(x: 1.5 * cos(2 * .pi * t / 1.6), y: 1.5 * sin(2 * .pi * t / 1.6))
            c.stroke(Path(ellipseIn: CGRect(x: 2.2, y: 2.2, width: 7.6, height: 7.6)), with: ink, style: line)
            c.stroke(segment(CGPoint(x: 8.8, y: 8.8), CGPoint(x: 12.5, y: 12.5)), with: ink, style: line)
        case .importing, .downloading:
            tray()
            arrow(down: true)
        case .exporting:
            tray()
            arrow(down: false)
        case .beats:
            for i in 0..<4 {
                ctx.fill(Path(roundedRect: CGRect(x: 1 + 3.3 * Double(i), y: 3, width: 1.6, height: 8), cornerRadius: 0.8),
                         with: .color(color.opacity(0.25 + 0.75 * pulse(t, 4 * beat, delay: beat * Double(i)))))
            }
        case .stems:
            let gap = 2.5 * pulse(t, 1.4)
            ctx.fill(Path(roundedRect: CGRect(x: 1.5, y: 5.2 - gap, width: 11, height: 1.8), cornerRadius: 0.9), with: ink)
            ctx.fill(Path(roundedRect: CGRect(x: 1.5, y: 7 + gap, width: 11, height: 1.8), cornerRadius: 0.9), with: faint)
        case .transcribing:
            stroke(Path { $0.move(to: CGPoint(x: 1, y: 9)); $0.addQuadCurve(to: CGPoint(x: 5, y: 9), control: CGPoint(x: 3, y: 3)); $0.addQuadCurve(to: CGPoint(x: 9, y: 9), control: CGPoint(x: 7, y: 15)) }, faint)
            var c = ctx
            c.opacity = 0.3 + 0.7 * pulse(t, 1.2)
            c.fill(Path(ellipseIn: CGRect(x: 9.2, y: 9.2, width: 3.6, height: 2.6)), with: ink)
            c.stroke(segment(CGPoint(x: 12.7, y: 10.3), CGPoint(x: 12.7, y: 3)), with: ink, style: line)
        case .generating:
            var c = ctx
            let s = 0.6 + 0.4 * pulse(t, 1.4)
            c.translateBy(x: 7, y: 7)
            c.scaleBy(x: s, y: s)
            c.opacity = 0.5 + 0.5 * pulse(t, 1.4)
            c.stroke(Path { p in
                for (a, b) in [((0.0, -5.5), (0.0, 5.5)), ((-5.5, 0.0), (5.5, 0.0)), ((-3.8, -3.8), (3.8, 3.8)), ((3.8, -3.8), (-3.8, 3.8))] {
                    p.move(to: CGPoint(x: a.0, y: a.1)); p.addLine(to: CGPoint(x: b.0, y: b.1))
                }
            }, with: ink, style: line)
        case .writing:
            stroke(segment(CGPoint(x: 2, y: 12.5), CGPoint(x: 12, y: 12.5)), faint)
            var c = ctx
            c.translateBy(x: -2 + 4 * pulse(t, 1), y: 0)
            c.stroke(Path { $0.addLines([CGPoint(x: 3, y: 10), CGPoint(x: 9.5, y: 3.5), CGPoint(x: 11, y: 5), CGPoint(x: 4.5, y: 11.5), CGPoint(x: 2.8, y: 11.8)]); $0.closeSubpath() }, with: ink, style: line)
        case .waiting:
            stroke(Path(ellipseIn: CGRect(x: 1.8, y: 1.8, width: 10.4, height: 10.4)), faint)
            let angle = 2 * .pi * t / 4
            stroke(segment(CGPoint(x: 7, y: 7), CGPoint(x: 7 + 3.5 * sin(angle), y: 7 - 3.5 * cos(angle))))
            stroke(segment(CGPoint(x: 7, y: 7), CGPoint(x: 9.5, y: 7)))
        }
    }
}
