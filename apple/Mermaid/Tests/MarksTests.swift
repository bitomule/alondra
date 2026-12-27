// spec: diagram-marks/apps/boxes [unit]
// spec: diagram-marks/apps/symbol-once [unit]
// spec: diagram-marks/apps/arrows [unit]
// spec: diagram-marks/apps/own-colours [unit]
// spec: diagram-marks/apps/unmarked-as-before [unit]
@testable import AlondraMermaid
import Testing

@Suite struct MarksTests {
    private static func layout(_ source: String) throws -> MermaidLayout {
        Mermaid.layout(try Mermaid.parse(source), typography: MermaidTypography(size: 14))
    }

    private static func texts(_ layout: MermaidLayout) -> [(text: String, paint: MermaidLayout.Paint)] {
        layout.items.compactMap { item in
            if case .text(let text) = item { (text.lines.joined(separator: " "), text.paint) } else { nil }
        }
    }

    private static func borders(_ layout: MermaidLayout) -> [MermaidLayout.Paint] {
        layout.items.compactMap { item in if case .shape(let shape) = item { shape.stroke } else { nil } }
    }

    private static func lines(_ layout: MermaidLayout) -> [MermaidLayout.Paint] {
        layout.items.compactMap { item in if case .line(let line) = item { line.paint } else { nil } }
    }

    @Test(arguments: [
        ("flowchart LR\n classDef added fill:#fff\n R[Refunds]:::added", MermaidLayout.Paint.added, "+ Refunds"),
        ("flowchart LR\n R[Refunds]\n class R changed\n classDef changed fill:#fff", .changed, "~ Refunds"),
        ("stateDiagram-v2\n classDef removed fill:#fff\n Refunds:::removed", .removed, "− Refunds"),
        ("stateDiagram-v2\n classDef added fill:#fff\n Refunds\n class Refunds added", .added, "+ Refunds"),
        ("classDiagram\n class Refunds:::changed\n classDef changed fill:#fff", .changed, "~ Refunds"),
        ("classDiagram\n class Refunds\n cssClass \"Refunds\" removed\n classDef removed fill:#fff", .removed, "− Refunds"),
    ])
    func aBoxWithAMarkClassIsMarked(source: String, paint: MermaidLayout.Paint, text: String) throws {
        let layout = try Self.layout(source)
        #expect(Self.borders(layout) == [paint])
        #expect(Self.texts(layout).map(\.text) == [text])
        #expect(Self.texts(layout).map(\.paint) == [paint])
    }

    @Test(arguments: [
        ("added", "Refunds", "+ Refunds"), ("added", "+ Refunds", "+ Refunds"), ("changed", "~ Refunds", "~ Refunds"),
        ("removed", "- Refunds", "− Refunds"), ("removed", "− Refunds", "− Refunds"),
    ])
    func theSymbolIsShownOnce(mark: String, label: String, text: String) throws {
        let layout = try Self.layout("flowchart LR\n classDef \(mark) fill:#fff\n R[\"\(label)\"]:::\(mark)")
        #expect(Self.texts(layout).map(\.text) == [text])
    }

    @Test(arguments: [
        ("flowchart LR\n A -->|+| B", MermaidLayout.Paint.added, "+"),
        ("flowchart LR\n A -- ~ retry --> B", .changed, "~ retry"),
        ("stateDiagram-v2\n A --> B: − stop", .removed, "− stop"),
        ("classDiagram\n A --> B : - uses", .removed, "− uses"),
    ])
    func anArrowIsMarkedByItsLabel(source: String, paint: MermaidLayout.Paint, text: String) throws {
        let layout = try Self.layout("\(source)\n classDef added fill:#fff")
        #expect(Self.lines(layout).filter { $0 == paint }.count == 1)
        #expect(Self.texts(layout).filter { $0.paint == paint }.map(\.text) == [text])
    }

    @Test func theColoursWrittenInTheDiagramAreNotRead() throws {
        let marked = "flowchart LR\n A[Old] --> B[New]:::added\n classDef added fill:#ff00ff\n linkStyle 0 stroke:#00ffff"
        let plain = marked.replacingOccurrences(of: "#ff00ff", with: "#000000").replacingOccurrences(of: "#00ffff", with: "#000000")
        #expect(try Self.layout(marked) == Self.layout(plain))
        #expect(Self.borders(try Self.layout(marked)) == [.nodeStroke, .added])
    }

    @Test(arguments: [
        ("flowchart LR\n A -->|+ 1 retry| B", "flowchart LR\n A -->|+ 1 retry| B"),
        ("flowchart LR\n A:::warning --> B\n classDef warning fill:#f00\n class B added", "flowchart LR\n A --> B"),
        ("classDiagram\n class A {\n +id\n -total\n }", "classDiagram\n class A {\n +id\n -total\n }"),
    ])
    func aDiagramWithoutMarksIsAsBefore(source: String, unstyled: String) throws {
        #expect(try Mermaid.parse(source) == Mermaid.parse(unstyled))
        let layout = try Self.layout(source)
        let marks: [MermaidLayout.Paint] = [.added, .changed, .removed]
        let paints = Self.borders(layout) + Self.lines(layout) + Self.texts(layout).map(\.paint)
        #expect(!paints.contains(where: marks.contains))
    }
}
