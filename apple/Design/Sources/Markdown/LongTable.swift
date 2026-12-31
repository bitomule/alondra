// implements: card-reading/huge-content/opening-a-long-card-builds-only-what-is-near-the-screen
import SwiftUI

/// A table of many rows, built row by row as the reader comes to them: as columns where they fit and
/// as a card per row where they do not. The widest cell of each column says how wide it is, so the
/// rest are never measured.
public struct LongTable<Cell: View, Below: View, Card: View>: View {
    private let rows: [MarkdownBlock]
    private let cell: (MarkdownBlock, TableCell) -> Cell
    private let below: (MarkdownBlock) -> Below
    private let card: (MarkdownBlock, MarkdownBlock.TableRow) -> Card
    @State private var longest: [Measured] = []
    @State private var measures: [Measured.ID: CGFloat] = [:]
    @State private var available: CGFloat?

    public init(
        rows: [MarkdownBlock],
        @ViewBuilder cell: @escaping (MarkdownBlock, TableCell) -> Cell,
        @ViewBuilder below: @escaping (MarkdownBlock) -> Below,
        @ViewBuilder card: @escaping (MarkdownBlock, MarkdownBlock.TableRow) -> Card
    ) {
        self.rows = rows
        self.cell = cell
        self.below = below
        self.card = card
    }

    public var body: some View {
        Group {
            if let widths, let available {
                let width = widths.reduce(0, +)
                if width + 2 * Self.margin <= available {
                    columns(widths).frame(width: width).padding(Self.margin)
                        .background(Palette.night.opacity(0.5), in: .rect(cornerRadius: 12))
                } else {
                    cards
                }
            } else {
                Color.clear.frame(height: 1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { available = $0 }
        .background(alignment: .topLeading) { ruler }
        .onChange(of: rows, initial: true) {
            measures = [:]
            longest = Self.longestCells(rows)
        }
    }

    private var widths: [CGFloat]? {
        guard !longest.isEmpty, longest.allSatisfy({ measures[$0.id] != nil }) else { return nil }
        return longest.reduce(into: []) { widths, cell in
            let width = Self.withSlack(measures[cell.id] ?? 0)
            if cell.id.column == widths.count { widths.append(width) } else { widths[cell.id.column] = max(widths[cell.id.column], width) }
        }
    }

    private var ruler: some View {
        ZStack(alignment: .topLeading) {
            ForEach(longest) { cell in
                cell.view
                    .fixedSize()
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { measures[cell.id] = $0 }
            }
        }
        .hidden()
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }

    private func columns(_ widths: [CGFloat]) -> some View {
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(rows) { block in
                if let row = block.tableRow {
                    LongTableRow(block: block, row: row, widths: widths, cell: cell, below: below)
                }
            }
        }
    }

    private var cards: some View {
        LazyVStack(alignment: .leading, spacing: 8) {
            ForEach(rows.filter { $0.tableRow?.isHeader == false }) { block in
                if let row = block.tableRow { card(block, row) }
            }
        }
    }

    private static func longestCells(_ rows: [MarkdownBlock]) -> [Measured] {
        let rows = rows.compactMap(\.tableRow)
        let columns = rows.map(\.cells.count).max() ?? 0
        return (0..<columns).flatMap { column in
            let filled = rows.filter { $0.cells.indices.contains(column) }
            let header = filled.prefix { $0.isHeader }
            let body = filled.dropFirst(header.count)
                .map { (row: $0, length: Self.roughLength($0.cells[column])) }
                .sorted { $0.length > $1.length }
                .prefix(40)
                .map { (row: $0.row, width: Self.roughWidth($0.row.cells[column])) }
                .sorted { $0.width > $1.width }
                .prefix(6).map(\.row)
            return (header + body).enumerated().map { place, row in
                Measured(id: .init(column: column, place: place),
                         view: TableCell(text: row.cells[column], alignment: row.alignment(of: column), isHeader: row.isHeader))
            }
        }
    }
}

/// A row holds only what it draws: SwiftUI compares it whole, and with the table inside it compared
/// every row once per row.
private struct LongTableRow<Cell: View, Below: View>: View {
    let block: MarkdownBlock
    let row: MarkdownBlock.TableRow
    let widths: [CGFloat]
    let cell: (MarkdownBlock, TableCell) -> Cell
    let below: (MarkdownBlock) -> Below

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                ForEach(row.cells.indices, id: \.self) { column in
                    let content = TableCell(text: row.cells[column], alignment: row.alignment(of: column), isHeader: row.isHeader)
                    cell(block, content)
                        .frame(width: widths.indices.contains(column) ? widths[column] : nil, alignment: Alignment(horizontal: content.horizontalAlignment, vertical: .center))
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            if row.isHeader { Divider() }
            below(block)
        }
    }
}

private struct Measured: Identifiable {
    struct ID: Hashable {
        let column: Int
        let place: Int
    }

    let id: ID
    let view: TableCell
}

extension LongTable {
    private static var margin: CGFloat { 6 }

    /// An image is as wide as its column lets it, so its cell counts as a text of its ideal width.
    private static var imageLength: Int { 24 }

    private static func roughLength(_ cell: AttributedString) -> Int {
        TableCellPart.holdsImage(cell) ? max(cell.characters.count, imageLength) : cell.characters.count
    }

    /// Two texts of the same length differ in width by their letters, so the ones to measure are
    /// chosen by a guess and the column leaves room for one a little wider.
    private static func roughWidth(_ text: AttributedString) -> Double {
        let width = text.characters.reduce(0) { width, character in
            width + ("1ijltfrI.,;:'|!()[] ".contains(character) ? 0.5 : character.isUppercase || "mw%@—".contains(character) ? 1.3 : 1)
        }
        return TableCellPart.holdsImage(text) ? max(width, Double(imageLength)) : width
    }

    private static func withSlack(_ width: CGFloat) -> CGFloat {
        max(width, min(TableCell.widest, (width * 1.05).rounded(.up)))
    }
}

extension [MarkdownBlock] {
    public var isLongTable: Bool { count > 40 }

    /// Images of a row start at the same height, so one can be compared with the next.
    public var gridAlignment: Alignment {
        contains { $0.tableRow?.cells.contains(where: TableCellPart.holdsImage) == true } ? .topLeading : .leading
    }
}
