// implements: card-reading
import AlondraContract
import AlondraDesign
import SwiftUI

struct MacCardButtonLabel: View {
    let action: AlondraContract.Action
    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 4) {
                Text(MarkdownBlock.line(action.label)).font(.body.weight(.semibold))
                if let description = action.description {
                    Text(MarkdownBlock.line(description)).font(.callout).opacity(0.85)
                }
            }
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            if action.enabled, let key = action.key, key.count == 1 { MacKeyHint(key: key) }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
    }
}
