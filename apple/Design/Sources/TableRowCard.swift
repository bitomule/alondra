import Foundation

/// A table row drawn as a card when the table is too wide for its grid: the first cell is the
/// title and every other filled cell sits under its column name. A first cell with an image is no
/// title: it sits under its column name too.
public struct TableRowCard: Hashable, Sendable {
    public struct Field: Hashable, Sendable, Identifiable {
        public let column: Int
        public let name: AttributedString
        public let value: AttributedString

        public var id: Int { column }
    }

    public let title: AttributedString
    public let fields: [Field]

    public var holdsImage: Bool { fields.contains { TableCellPart.holdsImage($0.value) } }

    public init(_ row: MarkdownBlock.TableRow) {
        let first = row.cells.first ?? AttributedString()
        let titled = !TableCellPart.holdsImage(first)
        title = titled ? first : AttributedString()
        fields = row.cells.indices.dropFirst(titled ? 1 : 0).compactMap { column in
            let value = row.cells[column]
            guard !value.characters.allSatisfy(\.isWhitespace) else { return nil }
            let name = row.header.indices.contains(column) ? row.header[column] : AttributedString()
            return Field(column: column, name: name, value: value)
        }
    }
}
