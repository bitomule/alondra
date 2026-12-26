// implements: card-reading
import SwiftUI

/// What a card keeps when the stack gives it less room. Each step gives up the next thing that also
/// lives in the detail; the last steps cap the text size instead.
struct CardFit: Equatable, Identifiable {
    let id: Int
    var why = true
    var meta = true
    var chips = true
    var state = true
    var reply = true
    var largestType = DynamicTypeSize.accessibility5
    var spacing: CGFloat = 14
    var planLines = PlanLines.whole

    /// How many lines each paragraph and each point of a plan get. A plan's message is what is
    /// approved, so it shrinks and is never given up.
    struct PlanLines: Equatable {
        var prose: Int?
        var point: Int?

        static let whole = PlanLines()
        static let short = PlanLines(prose: 3, point: 2)
        static let shorter = PlanLines(prose: 2, point: 1)
        static let shortest = PlanLines(prose: 1, point: 1)
    }

    static let ladder: [CardFit] = [
        CardFit(id: 0),
        CardFit(id: 1, meta: false),
        CardFit(id: 2, why: false, meta: false, planLines: .short),
        CardFit(id: 3, why: false, meta: false, chips: false, planLines: .short),
        CardFit(id: 4, why: false, meta: false, chips: false, state: false, planLines: .shorter),
        compact(id: 5, largestType: .accessibility5),
        compact(id: 6, largestType: .accessibility2),
        compact(id: 7, largestType: .xxxLarge),
        compact(id: 8, largestType: .large, spacing: 8),
    ]

    private static func compact(id: Int, largestType: DynamicTypeSize, spacing: CGFloat = 14) -> CardFit {
        CardFit(id: id, why: false, meta: false, chips: false, state: false, reply: false, largestType: largestType, spacing: spacing, planLines: .shortest)
    }
}
