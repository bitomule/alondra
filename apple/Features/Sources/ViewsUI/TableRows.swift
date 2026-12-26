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
        TableBlock(rows: rows) { block, cell in
            let comment = comments[block.anchor]
            let hint = purpose.hint(written: comment != nil)
            let label = cell
                .frame(maxHeight: .infinity, alignment: .top)
                .background(comment == nil ? .clear : tint.opacity(0.14))
            if cell.text.runs[\.link].contains(where: { link, _ in link != nil }) {
                label
                    .contentShape(.rect)
                    .onTapGesture { onTap(block) }
                    .accessibilityAction(named: Text(hint)) { onTap(block) }
            } else {
                Button { onTap(block) } label: { label }
                    .buttonStyle(.plain)
                    .accessibilityHint(hint)
            }
        } below: { block in
            if let comment = comments[block.anchor] {
                bubble(comment)
                    .padding(.vertical, 4)
                    .gridCellUnsizedAxes(.horizontal)
                    .onTapGesture { onTap(block) }
            }
        } card: { block, card in
            let comment = comments[block.anchor]
            Button { onTap(block) } label: {
                VStack(alignment: .leading, spacing: 6) {
                    card
                        .overlay {
                            if comment != nil {
                                RoundedRectangle(cornerRadius: 12).strokeBorder(tint, lineWidth: 1.5)
                            }
                        }
                    if let comment {
                        bubble(comment)
                    }
                }
                .contentShape(.rect(cornerRadius: 12))
            }
            .buttonStyle(BlockButtonStyle(tint: tint))
            .accessibilityHint(purpose.hint(written: comment != nil))
        }
        .foregroundStyle(Palette.ink)
    }

    private func bubble(_ comment: String) -> some View {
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
