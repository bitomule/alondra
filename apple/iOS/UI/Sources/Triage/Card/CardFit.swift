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
    /// Whether a plan's face shows every paragraph of its summary, or only the first: a sentence
    /// is never cut, what does not fit is left for the opened card.
    var wholePlan = true

    static let ladder: [CardFit] = [
        CardFit(id: 0),
        CardFit(id: 1, meta: false),
        CardFit(id: 2, why: false, meta: false),
        CardFit(id: 3, why: false, meta: false, chips: false),
        CardFit(id: 4, why: false, meta: false, chips: false, state: false),
        CardFit(id: 5, why: false, meta: false, chips: false, state: false, wholePlan: false),
        compact(id: 6, largestType: .accessibility5),
        compact(id: 7, largestType: .accessibility2),
        compact(id: 8, largestType: .xxxLarge),
        compact(id: 9, largestType: .large, spacing: 8),
    ]

    private static func compact(id: Int, largestType: DynamicTypeSize, spacing: CGFloat = 14) -> CardFit {
        CardFit(id: id, why: false, meta: false, chips: false, state: false, reply: false, largestType: largestType, spacing: spacing, wholePlan: false)
    }
}
