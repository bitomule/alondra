// implements: spec-map-apps
import SwiftUI

/// Rows that open nodes, one under another on one surface.
public struct MapRowsCard<Item, Content: View>: View {
    let items: [Item]
    let row: (Item) -> Content

    public init(_ items: [Item], @ViewBuilder row: @escaping (Item) -> Content) { self.items = items; self.row = row }

    public var body: some View {
        VStack(spacing: 0) {
            ForEach(items.indices, id: \.self) { index in
                row(items[index])
                if index < items.count - 1 { Rectangle().fill(Palette.hairline).frame(height: 1).padding(.leading, 14) }
            }
        }
        .background(Palette.card, in: .rect(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Palette.hairline))
    }
}

/// A row that opens a node when it is chosen.
public struct MapRowButton: View {
    let row: MapRowView
    let depth: Int
    let open: () -> Void

    public init(_ row: MapRowView, depth: Int = 0, open: @escaping () -> Void) { self.row = row; self.depth = depth; self.open = open }

    public var body: some View {
        Button(action: open) {
            HStack(spacing: 10) {
                row
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary).accessibilityHidden(true)
            }
            .padding(.leading, 14 + CGFloat(depth) * 16).padding(.trailing, 14).padding(.vertical, 10)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}
