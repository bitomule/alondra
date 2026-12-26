// implements: card-reading
import AlondraContract
import AlondraDesign
import SwiftUI

/// What the card needs of you, why, and who sent it; tapping it opens the detail.
struct CardSummary: View {
    let card: Card
    let why: Bool
    let planLines: CardFit.PlanLines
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
            // A cramped plan card gives the request's line to its points: the button already says it.
            if let need = card.need, need != card.title, card.contentRow?.kind != "plan" || planLines != .shortest {
                Text(MarkdownBlock.line(need)).font(.subheadline).foregroundStyle(Palette.ink)
                    .lineLimit(large ? 2 : 3)
            }
            if card.contentRow?.kind == "plan", let plan = card.why {
                PlanMessage(text: plan, lines: planLines).layoutPriority(-1)
            } else if why, let why = card.why {
                Text(MarkdownBlock.line(why)).font(.subheadline).foregroundStyle(Palette.ink).lineLimit(large ? 2 : 4)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(.rect)
        .onTapGesture(perform: open)
    }
}

/// The message of a plan card: its prose, then one line of its own for each point. With less room
/// than that it gives up whole lines from the end and says there is more.
private struct PlanMessage: View {
    let text: String
    let lines: CardFit.PlanLines

    var body: some View {
        let blocks = MarkdownParser.blocks(from: text).filter { !$0.content.characters.isEmpty }
        // A ForEach is one fitting candidate; each fallback must be a direct child.
        ViewThatFits(in: .vertical) {
            message(blocks, dropping: 0)
            message(blocks, dropping: 1)
            message(blocks, dropping: 2)
            message(blocks, dropping: 3)
            message(blocks, dropping: 4)
            message(blocks, dropping: 5)
            message(blocks, dropping: 6)
            message(blocks, dropping: 7)
        }
        .font(.subheadline)
        .foregroundStyle(Palette.ink)
    }

    private func message(_ blocks: [MarkdownBlock], dropping: Int) -> some View {
        let shown = blocks.prefix(max(1, blocks.count - dropping))
        return VStack(alignment: .leading, spacing: 6) {
            ForEach(shown) { block in
                if case .listItem = block.kind {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(verbatim: "•").accessibilityHidden(true)
                        Text(block.content).lineLimit(lines.point)
                    }
                } else {
                    Text(block.content).lineLimit(lines.prose)
                }
            }
            if shown.count < blocks.count {
                Text(verbatim: "…").accessibilityHidden(true)
            }
        }
    }
}
