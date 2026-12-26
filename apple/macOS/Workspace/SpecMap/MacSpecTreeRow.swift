// implements: spec-map-apps
import AlondraDesign
import AlondraFeatures
import SwiftUI

struct MacSpecTreeRow: View {
    let row: SpecMapPosition.TreeRow
    let selected: Bool
    let hasRequest: Bool
    let select: () -> Void
    let toggle: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            Button(action: toggle) {
                Image(systemName: "chevron.right").font(.caption2.weight(.bold)).foregroundStyle(.secondary)
                    .rotationEffect(.degrees(row.isOpen ? 90 : 0)).frame(width: 16, height: 16).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .opacity(row.isExpandable ? 1 : 0).disabled(!row.isExpandable)
            .accessibilityHidden(!row.isExpandable)
            .accessibilityLabel(row.isOpen ? Text("Close \(row.node.title)") : Text("Open \(row.node.title)"))
            Button(action: select) { MapRowView(node: row.node, hasRequest: hasRequest).contentShape(.rect) }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
        }
        .padding(.leading, CGFloat(row.depth) * 14 + 4).padding(.trailing, 8).padding(.vertical, 5)
        .background(selected ? Palette.dawn.opacity(0.18) : .clear, in: .rect(cornerRadius: 8, style: .continuous))
    }
}
