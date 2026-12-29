// implements: card-reading/huge-content
import Foundation

/// What the reader draws at once: a few short lines together, or one long line cut in pieces that
/// go side by side.
struct CodeRow: Identifiable, Hashable, Sendable {
    static let lines = 40
    static let pieceCharacters = 500

    let id: Int
    let pieces: [AttributedString]
    /// How many characters wide its longest line is, a wide character counting as two.
    let columns: Int

    init(id: Int, pieces: [AttributedString]) {
        self.id = id
        self.pieces = pieces
        var longest = 0
        var current = 0
        for scalar in pieces.lazy.flatMap(\.unicodeScalars) {
            if scalar == "\n" {
                longest = max(longest, current)
                current = 0
            } else {
                current += scalar == "\t" ? 8 : scalar.value < 0x1100 ? 1 : 2
            }
        }
        columns = max(longest, current)
    }

    @concurrent
    static func rows(of code: AttributedString) async -> [CodeRow] {
        cut(code)
    }

    private static func isBreak(_ character: Character) -> Bool { character == "\n" || character == "\r\n" }

    static func cut(_ code: AttributedString) -> [CodeRow] {
        let characters = code.characters
        var rows: [CodeRow] = []
        var pending: Range<AttributedString.Index>?
        var pendingLines = 0

        func flush() {
            if let range = pending { rows.append(CodeRow(id: rows.count, pieces: [keepingLastLine(range)])) }
            pending = nil
            pendingLines = 0
        }

        /// A text that ends in an empty line is drawn without it.
        func keepingLastLine(_ range: Range<AttributedString.Index>) -> AttributedString {
            let text = AttributedString(code[range])
            return text.characters.last.map(isBreak) ?? true ? text + AttributedString(" ") : text
        }

        func add(_ line: Range<AttributedString.Index>, length: Int) {
            if length > pieceCharacters {
                flush()
                rows.append(CodeRow(id: rows.count, pieces: sideBySide(line)))
            } else {
                pending = (pending?.lowerBound ?? line.lowerBound)..<line.upperBound
                pendingLines += 1
                if pendingLines == lines { flush() }
            }
        }

        func sideBySide(_ line: Range<AttributedString.Index>) -> [AttributedString] {
            var pieces: [AttributedString] = []
            var start = line.lowerBound
            while start < line.upperBound {
                let end = characters.index(start, offsetBy: pieceCharacters, limitedBy: line.upperBound) ?? line.upperBound
                pieces.append(AttributedString(code[start..<end]))
                start = end
            }
            return pieces
        }

        var start = characters.startIndex
        var index = start
        var length = 0
        while index < characters.endIndex {
            let next = characters.index(after: index)
            if isBreak(characters[index]) {
                add(start..<index, length: length)
                start = next
                length = 0
            } else {
                length += 1
            }
            index = next
        }
        add(start..<characters.endIndex, length: length)
        flush()
        return rows
    }
}
