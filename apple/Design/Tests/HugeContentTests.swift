@testable import AlondraDesign
import Foundation
import Testing

@Suite struct HugeContentTests {
    struct CodeCase: CustomTestStringConvertible, Sendable {
        let lines: Int
        let characters: Int
        let shownLines: Int?
        let shownCharacters: Int

        var testDescription: String { "\(lines) lines of \(characters)" }
    }

    static let codeCases: [CodeCase] = [
        CodeCase(lines: 100, characters: 40, shownLines: nil, shownCharacters: 40),
        CodeCase(lines: 101, characters: 40, shownLines: 30, shownCharacters: 40),
        CodeCase(lines: 8000, characters: 40, shownLines: 30, shownCharacters: 40),
        CodeCase(lines: 40, characters: 1000, shownLines: nil, shownCharacters: 1000),
        CodeCase(lines: 40, characters: 6000, shownLines: 30, shownCharacters: 1000),
    ]

    static func code(lines: Int, characters: Int) -> String {
        (0..<lines).map { line in String("\(line) " + String(repeating: "é", count: characters)).prefix(characters) }.joined(separator: "\n")
    }

    // spec: card-reading/huge-content/long-code-shows-its-start-and-a-button-that-names-its-size [unit]
    @Test(arguments: codeCases)
    func aCardShowsTheStartOfLongCode(_ testCase: CodeCase) throws {
        let source = Self.code(lines: testCase.lines, characters: testCase.characters)
        let long = LongCode(source)
        #expect(long.lineCount == testCase.lines)
        guard let shownLines = testCase.shownLines else {
            #expect(long.preview == nil)
            return
        }
        let cut = testCase.shownCharacters < testCase.characters ? "…" : ""
        let expected = source.split(separator: "\n").prefix(shownLines).map { String($0.prefix(testCase.shownCharacters)) + cut }
        let preview = try #require(long.preview)
        #expect(preview.components(separatedBy: "\n") == expected)
    }

    // spec: card-reading/huge-content/code-over-50-kb-is-drawn-in-one-colour [unit]
    @Test(arguments: [(50_000, true), (50_001, false)])
    func onlyCodeOfUpTo50KBIsColoured(bytes: Int, coloured: Bool) {
        let code = String(String(repeating: "let row = 1\n", count: bytes / 12 + 1).prefix(bytes))
        #expect(code.utf8.count == bytes)
        #expect((CodeColourKey(code: code, fence: "swift", dark: false) != nil) == coloured)
    }

    // spec: card-reading/huge-content/a-paragraph-of-300-kb-is-drawn-whole-and-stays-one-passage [unit]
    @Test func aHugeParagraphIsCutToBeDrawnAndStaysOnePassage() throws {
        let sentence = "The release waits for the archive, the notes and the last check of the cards. "
        let text = String(String(repeating: sentence, count: 4_000).prefix(299_999)) + "."
        let blocks = MarkdownParser.blocks(from: text)
        let block = try #require(blocks.first)
        #expect(blocks.count == 1)
        let pieces = MarkdownParser.segments(blocks).compactMap { segment -> MarkdownBlock? in
            if case .block(let piece) = segment { piece } else { nil }
        }
        #expect(pieces.count > 1)
        #expect(pieces.allSatisfy { (1_900...2_100).contains($0.content.characters.count) })
        #expect(pieces.map { String($0.content.characters) }.joined() == text)
        #expect(Set(pieces.map(\.anchor)) == [block.anchor])
        #expect(pieces.allSatisfy { $0.plainText == text })
        #expect(pieces.map(\.continues) == Array(repeating: true, count: pieces.count - 1) + [false])
        #expect(Set(MarkdownParser.segments(blocks).map(\.id)).count == pieces.count)
    }

    @Test func theReadersRowsAreTheWholeCode() {
        let long = String(repeating: "x", count: 1_300)
        let rows = CodeRow.cut(AttributedString("one\n\n\(long)\n\n\(long)\nlast"))
        #expect(rows.map { $0.pieces.map { String($0.characters) } } == [
            ["one\n "],
            [String(repeating: "x", count: 500), String(repeating: "x", count: 500), String(repeating: "x", count: 300)],
            [" "],
            [String(repeating: "x", count: 500), String(repeating: "x", count: 500), String(repeating: "x", count: 300)],
            ["last"],
        ])
        #expect(rows.map(\.columns).max() == 1_300)
    }
}
