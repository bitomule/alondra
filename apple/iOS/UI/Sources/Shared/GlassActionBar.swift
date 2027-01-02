// implements: card-reading
import AlondraDesign
import SwiftUI

/// The buttons floating at the foot of a review screen, as one Liquid Glass group: every button
/// one line and one height, the main action prominent and tinted, the rest plain glass.
struct GlassActionBar<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        GlassEffectContainer(spacing: 10) {
            VStack(spacing: 10) { content }
                .controlSize(.large)
                .buttonBorderShape(.capsule)
                .font(.headline)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 8)
    }
}

/// The bar's buttons in the roomiest layout that fits: all on one line; else the main button
/// alone with the rest and the accessory under it; else one per line (large text, long labels).
/// The accessory is told whether it sits in a line (compact) or stacked, to draw itself to match.
struct GlassBarRow<Primary: View, Secondary: View, Accessory: View>: View {
    @ViewBuilder let primary: Primary
    @ViewBuilder let secondary: Secondary
    @ViewBuilder let accessory: (_ stacked: Bool) -> Accessory

    var body: some View {
        ViewThatFits(in: .horizontal) {
            EvenRow {
                primary
                secondary
                accessory(false)
            }
            .lineLimit(1)
            VStack(spacing: 10) {
                primary
                EvenRow {
                    secondary
                    accessory(false)
                }
                .lineLimit(1)
            }
            VStack(spacing: 10) {
                primary
                secondary
                accessory(true)
            }
        }
    }
}

/// A line of buttons that split its width evenly. Its own width gives each one the room of the widest
/// label, so the line only fits where no label is cut: a plain stack adds up the labels instead, and
/// the longest loses its end beside a short one.
private struct EvenRow: Layout {
    private static let spacing: CGFloat = 10

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let widths = widths(of: subviews, in: proposal.width)
        let height = zip(subviews, widths).map { $0.sizeThatFits(.init(width: $1, height: nil)).height }.max() ?? 0
        return CGSize(width: widths.reduce(0, +) + gaps(subviews), height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        var x = bounds.minX
        for (subview, width) in zip(subviews, widths(of: subviews, in: bounds.width)) {
            subview.place(at: CGPoint(x: x, y: bounds.midY), anchor: .leading, proposal: .init(width: width, height: bounds.height))
            x += width + Self.spacing
        }
    }

    private func gaps(_ subviews: Subviews) -> CGFloat { Self.spacing * CGFloat(max(subviews.count - 1, 0)) }

    private func widths(of subviews: Subviews, in width: CGFloat?) -> [CGFloat] {
        let own = subviews.map { $0.sizeThatFits(.unspecified).width }
        let stretches = zip(subviews, own).map { $0.sizeThatFits(.infinity).width > $1 }
        let stretching = zip(own, stretches).filter(\.1).map(\.0)
        let fixed = own.reduce(0, +) - stretching.reduce(0, +) + gaps(subviews)
        let share = width.map { max($0 - fixed, 0) / CGFloat(max(stretching.count, 1)) } ?? stretching.max() ?? 0
        return zip(own, stretches).map { $1 ? share : $0 }
    }
}

/// A bar button's label: it drops its symbol before its words when the row runs short, and
/// stretches so the buttons sharing a row split it evenly.
struct GlassBarLabel: View {
    let title: String
    let systemImage: String?
    let alignment: Alignment

    init(_ title: String, systemImage: String? = nil, alignment: Alignment = .center) {
        self.alignment = alignment
        self.title = title
        self.systemImage = systemImage
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            if let systemImage { Label { Text(MarkdownBlock.line(title)) } icon: { Image(systemName: systemImage) } }
            Text(MarkdownBlock.line(title))
        }
        .frame(maxWidth: .infinity, alignment: alignment)
    }
}
