// implements: card-reading
import SwiftUI

/// Buttons on one line that split it evenly, except that one whose words need more than its share takes what
/// it needs and the rest split what is left. An `HStack` shares evenly to the end and cuts the longest words.
public struct ButtonRow: Layout {
    private let spacing: CGFloat = 10

    public init() {}

    public static func widths(ideal: [CGFloat], largest: [CGFloat], sharing available: CGFloat) -> [CGFloat] {
        var widths = ideal
        var sharing = ideal.indices.filter { largest[$0] > ideal[$0] }
        while !sharing.isEmpty {
            let taken = ideal.indices.filter { !sharing.contains($0) }.reduce(0) { $0 + widths[$1] }
            let share = (available - taken) / CGFloat(sharing.count)
            let fitting = sharing.filter { ideal[$0] <= share }
            if fitting.count == sharing.count {
                for index in sharing { widths[index] = share }
                break
            }
            sharing = fitting
        }
        return widths
    }

    private func widths(_ width: CGFloat?, _ subviews: Subviews) -> [CGFloat] {
        let ideal = subviews.map { $0.sizeThatFits(.unspecified).width }
        guard let width, width.isFinite else { return ideal }
        let largest = subviews.map { $0.sizeThatFits(ProposedViewSize(width: .infinity, height: nil)).width }
        return Self.widths(ideal: ideal, largest: largest, sharing: width - gaps(subviews))
    }

    private func gaps(_ subviews: Subviews) -> CGFloat { spacing * CGFloat(max(subviews.count - 1, 0)) }

    public func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let widths = widths(proposal.width, subviews)
        let heights = zip(subviews, widths).map { $0.sizeThatFits(ProposedViewSize(width: $1, height: nil)).height }
        return CGSize(width: widths.reduce(gaps(subviews), +), height: heights.max() ?? 0)
    }

    public func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        for (subview, width) in zip(subviews, widths(bounds.width, subviews)) {
            subview.place(at: CGPoint(x: x + width / 2, y: bounds.midY), anchor: .center, proposal: ProposedViewSize(width: width, height: nil))
            x += width + spacing
        }
    }
}
