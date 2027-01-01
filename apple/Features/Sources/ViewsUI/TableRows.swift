// implements: card-reading
import AlondraDesign
import SwiftUI

/// A table whose rows can be chosen to write about them.
struct TableRows: View {
    let rows: [MarkdownBlock]
    let comments: [String: String]
    let tint: Color
    let purpose: PassagePurpose
    let onTap: (MarkdownBlock) -> Void

    var body: some View {
        TableBlock(rows: rows) { [comments, tint, purpose, onTap] block, cell in
            let comment = comments[block.anchor]
            let hint = purpose.hint(written: comment != nil)
            let label = cell
                .frame(maxHeight: .infinity, alignment: .top)
                .background(comment == nil ? .clear : tint.opacity(0.14))
            if cell.text.runs[\.link].contains(where: { link, _ in link != nil }) || TableCellPart.holdsImage(cell.text) {
                label
                    .contentShape(.rect)
                    .onTapGesture { onTap(block) }
                    .accessibilityAction(named: Text(hint)) { onTap(block) }
            } else {
                Button { onTap(block) } label: { label }
                    .buttonStyle(.plain)
                    .accessibilityHint(hint)
            }
        } below: { [comments, tint, onTap] block in
            if let comment = comments[block.anchor] {
                CommentBubble(comment: comment, tint: tint)
                    .padding(.vertical, 4)
                    .gridCellUnsizedAxes(.horizontal)
                    .onTapGesture { onTap(block) }
            }
        } card: { [comments, tint, purpose, onTap] block, card in
            let comment = comments[block.anchor]
            let hint = purpose.hint(written: comment != nil)
            let label = VStack(alignment: .leading, spacing: 6) {
                card
                    .overlay {
                        if comment != nil {
                            RoundedRectangle(cornerRadius: 12).strokeBorder(tint, lineWidth: 1.5)
                        }
                    }
                if let comment {
                    CommentBubble(comment: comment, tint: tint)
                }
            }
            .contentShape(.rect(cornerRadius: 12))
            if card.card.holdsImage {
                label
                    .onTapGesture { onTap(block) }
                    .accessibilityAction(named: Text(hint)) { onTap(block) }
            } else {
                Button { onTap(block) } label: { label }
                    .buttonStyle(BlockButtonStyle(tint: tint))
                    .accessibilityHint(hint)
            }
        }
        .foregroundStyle(Palette.ink)
    }
}

private struct CommentBubble: View {
    let comment: String
    let tint: Color

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "text.bubble.fill")
                .foregroundStyle(tint)
            Text(comment)
                .font(.subheadline)
                .foregroundStyle(Palette.ink)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(tint.opacity(0.14), in: .rect(cornerRadius: 10))
    }
}
