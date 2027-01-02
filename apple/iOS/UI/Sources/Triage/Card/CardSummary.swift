// implements: card-reading
import AlondraContract
import AlondraDesign
import SwiftUI

/// What the card needs of you, why, and who sent it; tapping it opens the detail.
struct CardSummary: View {
    let card: Card
    let why: Bool
    let wholePlan: Bool
    let meta: Bool
    /// Whether the person reads at an accessibility size, before the card caps it.
    let large: Bool
    let open: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(MarkdownBlock.line(card.title)).font(.display(.title2, weight: .bold)).foregroundStyle(Palette.ink)
                .lineLimit(large ? 2 : 3)
                .accessibilityIdentifier("triage.need.\(card.id)")
            if meta, let meta = card.meta {
                Text(meta).font(.subheadline).foregroundStyle(.secondary).lineLimit(large ? 1 : 2)
            }
            // A cramped plan card gives the request's line to its summary: the button already says it.
            if let need = card.need, need != card.title, card.contentRow?.kind != "plan" || wholePlan {
                Text(MarkdownBlock.line(need)).font(.subheadline).foregroundStyle(Palette.ink)
                    .lineLimit(large ? 2 : 3)
            }
            if card.contentRow?.kind == "plan", let plan = card.why {
                PlanMessage(text: plan, whole: wholePlan)
            } else if why, let why = card.why {
                // A test followed step by step says its why whole: a fit with no room leaves it out instead.
                let steps = card.kind == .test && card.chosen != nil
                Text(MarkdownBlock.line(why)).font(.subheadline).foregroundStyle(Palette.ink).lineLimit(steps ? nil : large ? 2 : 4)
                    .fixedSize(horizontal: false, vertical: steps)
            }
            if let chosen = card.chosen {
                Text(MarkdownBlock.line(chosen)).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(.rect)
        .onTapGesture(perform: open)
    }
}

/// The message of a plan card: its paragraphs, or its points when it opens with none, each whole.
/// With less room only the first one stays.
private struct PlanMessage: View {
    let text: String
    let whole: Bool

    var body: some View {
        let blocks = MarkdownParser.blocks(from: text).filter { !$0.content.characters.isEmpty }
        let shown = blocks.prefix(whole ? blocks.count : 1)
        VStack(alignment: .leading, spacing: 6) {
            ForEach(shown) { block in
                if case .listItem = block.kind {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(verbatim: "•").accessibilityHidden(true)
                        Text(block.content)
                    }
                } else {
                    Text(block.content)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            if shown.count < blocks.count, case .listItem = blocks[0].kind {
                Text(verbatim: "…").accessibilityHidden(true)
            }
        }
        .font(.subheadline)
        .foregroundStyle(Palette.ink)
    }
}
