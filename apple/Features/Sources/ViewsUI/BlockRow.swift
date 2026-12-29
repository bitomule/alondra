// implements: card-reading
import AlondraDesign
import SwiftUI

/// A block of a text that can be chosen to write about it, with what is already written.
struct BlockRow: View {
    let block: MarkdownBlock
    let comment: String?
    let tint: Color
    let purpose: PassagePurpose
    let onTap: () -> Void

    private var hint: String { purpose.hint(written: comment != nil) }

    var body: some View {
        if !block.isCommentable {
            MarkdownBlockView(block: block)
        } else if block.opensLinks {
            row
                .onTapGesture(perform: onTap)
                .accessibilityAction(named: Text(hint), onTap)
        } else {
            Button(action: onTap) { row }
                .buttonStyle(BlockButtonStyle(tint: tint))
                .accessibilityHint(hint)
        }
    }

    /// A block with links is not a button, so a tap on a link opens it and a tap elsewhere comments.
    private var row: some View {
        VStack(alignment: .leading, spacing: 10) {
            MarkdownBlockView(block: block)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let comment, !block.continues {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "text.bubble.fill")
                        .foregroundStyle(tint)
                    Text(comment)
                        .font(.subheadline)
                        .foregroundStyle(Palette.ink)
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(tint.opacity(0.14), in: .rect(cornerRadius: 12))
                .transition(.asymmetric(insertion: .scale(scale: 0.9, anchor: .top).combined(with: .opacity), removal: .opacity))
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, block.piece == 0 ? 8 : 0)
        .padding(.bottom, block.continues ? 0 : 8)
        .background {
            if comment != nil {
                HStack(spacing: 0) {
                    Capsule().fill(tint).frame(width: 3)
                    Spacer()
                }
                .padding(.vertical, 4)
                .transition(.opacity)
            }
        }
        .contentShape(.rect(cornerRadius: 12))
        .foregroundStyle(Palette.ink)
        .padding(.horizontal, -12)
    }
}
