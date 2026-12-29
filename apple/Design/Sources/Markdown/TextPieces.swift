// implements: card-reading/huge-content
import Foundation

/// A very large text comes out blank when it is drawn at once, so it is drawn in pieces cut between
/// words. The pieces joined are the text. They are all about as long: a list guesses the height of a
/// piece it has not built from the ones it has, and a short last piece left the end of the card blank.
enum TextPieces {
    static let wholeCharacters = 4_000
    static let pieceCharacters = 2_000

    static func cut(_ text: AttributedString) -> [AttributedString] {
        let view = text.characters
        guard let limit = view.index(view.startIndex, offsetBy: wholeCharacters, limitedBy: view.endIndex), limit < view.endIndex else { return [] }
        let count = view.count
        let total = (count + pieceCharacters - 1) / pieceCharacters
        var pieces: [AttributedString] = []
        var start = view.startIndex
        var mark = start
        for piece in 1...total {
            mark = view.index(mark, offsetBy: count * piece / total - count * (piece - 1) / total)
            var end = mark
            if piece < total, let space = view[start..<mark].lastIndex(where: \.isWhitespace) {
                end = view.index(after: space)
            }
            pieces.append(AttributedString(text[start..<end]))
            start = end
        }
        return pieces
    }
}
