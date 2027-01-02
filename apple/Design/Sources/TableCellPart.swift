import Foundation

/// What a table cell holds, in the order it is written.
public enum TableCellPart: Hashable, Sendable {
    case text(AttributedString)
    case image(url: URL, alt: String)

    public static func holdsImage(_ cell: AttributedString) -> Bool {
        cell.runs[\.imageURL].contains { url, _ in url != nil }
    }

    // implements: node-content/apps/an-image-in-a-table-is-drawn-in-its-cell
    public static func parts(of cell: AttributedString) -> [TableCellPart] {
        cell.runs[\.imageURL].compactMap { url, range in
            if let url {
                return .image(url: url, alt: MarkdownParser.withoutPlaceholder(String(cell[range].characters)))
            }
            let text = trimmed(cell[range])
            return text.characters.isEmpty ? nil : .text(AttributedString(text))
        }
    }

    private static func trimmed(_ text: AttributedSubstring) -> AttributedSubstring {
        let characters = text.characters
        guard let first = characters.firstIndex(where: { !$0.isWhitespace }),
              let last = characters.lastIndex(where: { !$0.isWhitespace })
        else { return text[text.startIndex..<text.startIndex] }
        return text[first...last]
    }
}
