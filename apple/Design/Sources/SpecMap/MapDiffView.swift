// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// The diff of a changed spec as the daemon worked it out: each line after its symbol, moving
/// sideways as one block when a line is wider than the screen.
public struct MapDiffView: View {
    let diff: MapDiff
    @State private var width = 0.0
    public init(diff: MapDiff) { self.diff = diff }

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            MapHeading(diff.label)
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(diff.lines.indices, id: \.self) { line(diff.lines[$0]) }
                }
                .fixedSize(horizontal: true, vertical: false)
                .padding(.vertical, 8)
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .background(Palette.night.opacity(0.7), in: .rect(cornerRadius: 8))
            .clipShape(.rect(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Palette.hairline))
        }
        .accessibilityElement(children: .contain)
    }

    private func line(_ line: MapDiff.Line) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: line.symbol.isEmpty ? " " : line.symbol).fontWeight(.bold)
            Text(verbatim: line.text.isEmpty ? " " : line.text).textSelection(.enabled)
        }
        .font(.mono(.footnote)).foregroundStyle(color(line.kind)).lineLimit(1)
        .padding(.horizontal, 10).padding(.vertical, 2)
        .frame(minWidth: width, maxWidth: .infinity, alignment: .leading)
        .background { Rectangle().fill(line.kind == .added || line.kind == .removed ? color(line.kind).opacity(0.14) : .clear) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken(line))
        .accessibilityHidden(line.kind == .gap)
    }

    private func spoken(_ line: MapDiff.Line) -> Text {
        switch line.kind {
        case .added: Text("added: \(line.text)", tableName: "AlondraDesign", bundle: #bundle)
        case .removed: Text("removed: \(line.text)", tableName: "AlondraDesign", bundle: #bundle)
        case .context, .gap: Text(verbatim: line.text)
        }
    }

    private func color(_ kind: MapDiff.Kind) -> Color {
        switch kind {
        case .added: SheetStyle.color(SheetChange.new)
        case .removed: SheetStyle.color(SheetChange.removed)
        case .context: Palette.ink
        case .gap: Palette.slate
        }
    }
}
