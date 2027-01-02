// implements: diagram-marks
import AlondraDesign
import AlondraMermaid
import CoreGraphics
import XCTest

/// The flowchart of `ClientScreenTexts.marks` as the app lays it out.
@MainActor
func marksLayout(textSize: CGFloat = 14, file: StaticString = #filePath, line: UInt = #line) async throws -> MermaidLayout {
    let rendering = await MermaidRenderCache.shared.rendering(.init(source: ClientScreenTexts.marks, size: textSize))
    guard case .diagram(let layout, _) = rendering else {
        XCTFail("the diagram is not drawn: \(rendering)", file: file, line: line)
        throw CancellationError()
    }
    return layout
}

/// The labels with their symbols are the only texts, and each marked box and arrow has a paint of its own.
func assertMarks(_ layout: MermaidLayout, file: StaticString = #filePath, line: UInt = #line) {
    var texts: [String: MermaidLayout.Paint] = [:], drawn: [String] = [], borders: [MermaidLayout.Paint] = [], arrows: [MermaidLayout.Paint] = []
    for item in layout.items {
        switch item {
        case .text(let text):
            let words = text.lines.joined(separator: " ")
            drawn.append(words)
            texts[words] = text.paint
        case .shape(let shape): borders.append(shape.stroke)
        case .line(let line): arrows.append(line.paint)
        case .actor: XCTFail("a flowchart has no actors", file: file, line: line)
        }
    }
    XCTAssertEqual(drawn.sorted(), ["Orders", "~ Payments", "+ Refunds", "− Old log", "+", "−"].sorted(), file: file, line: line)
    let marks: [MermaidLayout.Paint] = [.added, .changed, .removed]
    for (text, paint) in [("~ Payments", MermaidLayout.Paint.changed), ("+ Refunds", .added), ("− Old log", .removed), ("+", .added), ("−", .removed)] {
        XCTAssertEqual(texts[text], paint, "the text «\(text)»", file: file, line: line)
    }
    XCTAssertFalse(texts["Orders"].map(marks.contains) ?? true, "the unmarked box reads as marked", file: file, line: line)
    for mark in marks { XCTAssertEqual(borders.count { $0 == mark }, 1, "boxes with the border of \(mark)", file: file, line: line) }
    XCTAssertEqual(borders.count { !marks.contains($0) }, 1, "the unmarked box", file: file, line: line)
    XCTAssertEqual([arrows.count { $0 == .added }, arrows.count { $0 == .removed }], [1, 1], "the marked arrows", file: file, line: line)
    XCTAssertEqual(arrows.count { !marks.contains($0) }, 1, "the unmarked arrow", file: file, line: line)
}

/// Every marked box is drawn with a colour, and the unmarked one with none. `area` is where the whole
/// diagram is in the picture.
func assertMarkColours(_ layout: MermaidLayout, in picture: DrawnPicture, at area: CGRect, textSize: CGFloat = 14,
                       file: StaticString = #filePath, line: UInt = #line) throws {
    let scale = MermaidScale.fitting(layout.size.width, in: area.width, textSize: textSize)
    XCTAssertLessThanOrEqual(layout.size.width * scale, area.width, "part of the diagram is out of the picture", file: file, line: line)
    XCTAssertEqual(layout.nodes.map(\.id).sorted(), ["A", "B", "C", "D"], file: file, line: line)
    for node in layout.nodes {
        let box = CGRect(x: area.minX + node.frame.minX * scale, y: area.minY + node.frame.minY * scale,
                         width: node.frame.width * scale, height: node.frame.height * scale)
        let coloured = try picture.vivid(within: box, over: 40)
        if node.id == "A" {
            XCTAssertEqual(coloured, 0, "the unmarked box has a colour", file: file, line: line)
        } else {
            XCTAssertGreaterThan(coloured, 20, "the box \(node.id) has no colour of its own", file: file, line: line)
        }
    }
}
