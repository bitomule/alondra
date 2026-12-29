// implements: spec-map-apps
import AlondraContract
import SwiftUI

/// A block of a node as the daemon sent it. What only the app words, a change the reader asked for
/// and a block it does not know, is drawn by the node.
public struct MapBlockView: View {
    let block: MapBlock
    /// The nodes with a change that waits to be sent.
    let requested: Set<String>
    let open: (String) -> Void
    let follow: (AlondraContract.Link) -> Void

    public init(block: MapBlock, requested: Set<String> = [], open: @escaping (String) -> Void = { _ in }, follow: @escaping (AlondraContract.Link) -> Void = { _ in }) {
        self.block = block; self.requested = requested; self.open = open; self.follow = follow
    }

    public var body: some View {
        switch block {
        case let .notice(text, tone, link): notice(text, tone, link)
        case let .facts(facts): MapFactsView(facts: facts, open: open)
        case let .text(text, mark):
            VStack(alignment: .leading, spacing: 8) {
                if let mark { MapMarkView(mark: mark) }
                ForEach(MarkdownParser.segments(from: text)) { MarkdownSegmentView(segment: $0, spacing: 8) }
            }
            .textSelection(.enabled)
        case let .diagram(diagram):
            VStack(alignment: .leading, spacing: 8) {
                MermaidBlockView(source: diagram.code, list: diagram.list)
                VStack(alignment: .leading, spacing: 2) {
                    Text(diagram.title)
                    if let origin = diagram.origin { Text(origin) }
                }
                .font(.caption).foregroundStyle(.secondary)
                if let mark = diagram.mark { MapMarkView(mark: mark) }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Text(diagram.title))
        case let .mockup(part): SheetPartView(part: part)
        case let .lines(label, lines):
            VStack(alignment: .leading, spacing: 8) {
                if let label { MapHeading(label) }
                MapRowsCard(lines, row: row)
            }
        case let .steps(lanes): MapLanesView(lanes: lanes)
        case let .table(label, rows):
            VStack(alignment: .leading, spacing: 8) {
                MapHeading(label)
                SheetTableView(rows: rows)
            }
        case let .result(result): SheetResultView(result: result)
        case .requested, .unsupported: EmptyView()
        }
    }

    @ViewBuilder private func row(_ line: MapLine) -> some View {
        let row = MapRowView(title: line.text, detail: line.detail, mark: line.mark, state: line.state, hasRequest: line.node.map(requested.contains) == true)
        if let node = line.node {
            MapRowButton(row) { open(node) }
        } else {
            row.padding(.horizontal, 14).padding(.vertical, 10)
        }
    }

    @ViewBuilder private func notice(_ text: String, _ tone: Tone, _ link: AlondraContract.Link?) -> some View {
        let label = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: SheetStyle.symbol(.notice, tone)).foregroundStyle(SheetStyle.color(tone)).accessibilityHidden(true)
            Text(text).font(.subheadline).foregroundStyle(Palette.ink).multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
        }
        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
        .background(SheetStyle.color(tone).opacity(0.10), in: .rect(cornerRadius: 12))
        if let link {
            Button { follow(link) } label: { label.contentShape(.rect) }.buttonStyle(.plain)
        } else {
            label
        }
    }
}
