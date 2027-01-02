import AlondraDesign
import Foundation
import Testing

@Suite struct TableCellPartTests {
    struct Case: CustomTestStringConvertible, Sendable {
        let name: String
        let cell: String
        let parts: [String]

        var testDescription: String { name }
    }

    static let stored = "/files?path=files/images/\(String(repeating: "a", count: 64)).png"
    static let other = "/files?path=files/images/\(String(repeating: "b", count: 64)).png"

    static let cases: [Case] = [
        Case(name: "an image", cell: "![after.png](\(stored))", parts: ["after.png -> \(stored)"]),
        Case(name: "two images", cell: "![one](\(stored)) ![two](\(other))", parts: ["one -> \(stored)", "two -> \(other)"]),
        Case(name: "text and an image", cell: "Dark ![after.png](\(stored))", parts: ["Dark", "after.png -> \(stored)"]),
        Case(name: "an image without a name", cell: "![](\(stored))", parts: [" -> \(stored)"]),
        Case(name: "an image on another server", cell: "![badge](https://ci.example.com/badge.png)", parts: ["badge -> https://ci.example.com/badge.png"]),
        Case(name: "an HTML image", cell: "<img src=\"\(stored)\" alt=\"after.png\" width=\"300\">", parts: ["after.png -> \(stored)"]),
        Case(name: "only text", cell: "Dark **mode**", parts: ["Dark mode"]),
    ]

    // spec: node-content/apps/an-image-in-a-table-is-drawn-in-its-cell
    @Test(arguments: cases)
    func aCellIsItsTextAndItsImages(_ testCase: Case) throws {
        let row = try #require(MarkdownParser.blocks(from: "| Before | After |\n|---|---|\n| Old | \(testCase.cell) |").compactMap(\.tableRow).last)
        let parts = TableCellPart.parts(of: row.cells[1]).map { part in
            switch part {
            case .text(let text): String(text.characters)
            case .image(let url, let alt): "\(alt) -> \(url.absoluteString)"
            }
        }
        #expect(parts == testCase.parts)
        #expect(TableCellPart.holdsImage(row.cells[1]) == testCase.parts.contains { $0.contains(" -> ") })
    }

    // spec: node-content/apps/an-image-in-a-table-is-drawn-in-its-cell
    @Test func aRowThatStartsWithAnImageKeepsItsColumnName() throws {
        let source = "| Before | After |\n|---|---|\n| ![before.png](\(Self.stored)) | ![after.png](\(Self.other)) |"
        let card = TableRowCard(try #require(MarkdownParser.blocks(from: source).compactMap(\.tableRow).last))
        #expect(card.title.characters.isEmpty)
        #expect(card.fields.map { String($0.name.characters) } == ["Before", "After"])
        #expect(card.holdsImage)
    }
}
