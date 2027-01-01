// implements: spec-map-apps
import AlondraContract
import CoreGraphics
import Foundation
import XCTest

/// The screen reads each of `expected`, in that order and whatever comes between them. A row read as
/// one element holds several of them, and a heading may be drawn in capitals.
func assertReads(_ said: [String], _ expected: [String], file: StaticString = #filePath, line: UInt = #line) {
    let read = spaced(said.joined(separator: "\n"))
    var rest = read.startIndex
    for text in expected {
        guard let found = read.range(of: spaced(text), options: .caseInsensitive, range: rest..<read.endIndex) else {
            return XCTFail("does not say «\(text)» there: \(said)", file: file, line: line)
        }
        rest = found.upperBound
    }
}

/// The screen reads every one of `texts`, wherever they are.
func assertShows(_ said: [String], _ texts: [String], _ screen: String = "", file: StaticString = #filePath, line: UInt = #line) {
    let read = spaced(said.joined(separator: "\n"))
    let missing = texts.filter { read.range(of: spaced($0), options: .caseInsensitive) == nil }
    XCTAssertFalse(texts.isEmpty, "nothing to look for \(screen)", file: file, line: line)
    XCTAssertEqual(missing, [], "\(screen) does not show them: \(said)", file: file, line: line)
}

private func spaced(_ text: String) -> String {
    text.replacingOccurrences(of: "\u{00A0}", with: " ").replacingOccurrences(of: "\u{202F}", with: " ")
}

/// The words of a Markdown text that are drawn as text: without its marks nor its diagrams, nor the
/// heading of a table's first column, which a narrow screen leaves out.
func plainLines(_ markdown: String) -> [String] {
    var fence: String?, inTable = false
    return markdown.components(separatedBy: "\n").flatMap { raw -> [String] in
        let line = raw.trimmingCharacters(in: .whitespaces)
        if line.hasPrefix("```") {
            fence = fence == nil ? String(line.drop { $0 == "`" }) : nil
            return []
        }
        if let fence { return fence == "mermaid" || line.isEmpty ? [] : [line] }
        let opensTable = line.hasPrefix("|") && !inTable
        inTable = line.hasPrefix("|")
        guard inTable else { return [inline(line)].filter { !$0.isEmpty } }
        let cells = line.split(separator: "|").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        return cells.allSatisfy { $0.allSatisfy { "-: ".contains($0) } } ? [] : cells.dropFirst(opensTable ? 1 : 0).map(inline)
    }
}

private func inline(_ line: String) -> String {
    let text = line.replacing(#/^(#+ |>\s?|[-*] \[[ x]\] |[-*] |\d+\. )+/#, with: "")
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: text, options: options)).map { String($0.characters) } ?? text
}

extension ViewDocument {
    /// Every text the parts of the document that open unfolded state, whichever the app that draws them.
    var statedTexts: [String] {
        sections.filter { !$0.collapsed }.flatMap { section in
            [section.title].compactMap(\.self) + section.items.flatMap { item -> [String] in
                switch item {
                case .card(let card): plainLines(card.title)
                case .markdown(let markdown): plainLines(markdown.text)
                case .notice(let notice): [notice.text]
                case .facts(let facts): facts.items.flatMap { [$0.label, $0.value] }
                case .row(let row):
                    [row.title, row.subtitle].compactMap(\.self) + row.badges.map(\.text) + row.actions.map(\.label) + row.trailingText
                case .specSheet(let sheet): sheet.statedTexts
                default: []
                }
            }
        }
    }
}

/// Every scenario of the spec reads its title and then its state, and none of its steps.
func assertFolded(_ said: [String], _ document: ViewDocument, _ states: [String: Int], file: StaticString = #filePath, line: UInt = #line) {
    let scenarios = document.sections.flatMap(\.items).flatMap { item -> [SheetScenario] in if case .specSheet(let sheet) = item { sheet.scenarios } else { [] } }
    XCTAssertEqual(Dictionary(grouping: scenarios) { $0.result?.state.text ?? "" }.mapValues(\.count), states, file: file, line: line)
    assertReads(said, scenarios.flatMap { [$0.title, $0.result?.state.text ?? ""] }, file: file, line: line)
    for (state, scenarios) in states {
        XCTAssertGreaterThanOrEqual(said.count { $0 == state }, scenarios, "scenarios that show «\(state)»: \(said)", file: file, line: line)
    }
    let steps = Set(scenarios.flatMap(\.lanes).flatMap(\.steps).map(\.text))
    XCTAssertFalse(steps.isEmpty, "the scenarios have no steps to fold", file: file, line: line)
    XCTAssertEqual(steps.filter { step in said.contains { $0.contains(step) } }, [], "steps of a folded scenario", file: file, line: line)
}

private extension Row {
    var trailingText: [String] { if case .text(let text)? = trailing { [text] } else { [] } }
}

private extension SpecSheet {
    var statedTexts: [String] {
        [title, explanation].filter { !$0.isEmpty } + scenarios.flatMap { scenario in
            [scenario.title] + scenario.lanes.flatMap { lane in [lane.label] + lane.steps.map(\.text) }
        }
    }
}

extension MapNode {
    /// The title of the node, the word of how it changed and of its state, and every text of its blocks and its diff.
    var statedTexts: [String] {
        let header = kind == .summary ? [] : [title, mark?.word, state?.text].compactMap(\.self)
        let body = blocks.flatMap { block -> [String] in
            switch block {
            case .notice(let text, _, _): [text]
            case .facts(let facts): facts.flatMap { [$0.label, $0.value, $0.mark?.word].compactMap(\.self) }
            case .text(let text, let mark): [mark?.word].compactMap(\.self) + plainLines(text)
            case .diagram(let diagram): [diagram.title, diagram.origin, diagram.mark?.word].compactMap(\.self)
            case .mockup(let part): [part.title]
            // The lines of the summary that only lead to its nodes are drawn as the groups under it.
            case .lines(let label, let lines):
                kind == .summary ? [] : [label].compactMap(\.self) + lines.flatMap { [$0.text, $0.mark?.word, $0.state?.text, $0.detail].compactMap(\.self) }
            case .steps(let lanes):
                lanes.flatMap { lane in
                    [lane.label] + texts(lane.steps) + (lane.before.map { [$0.label, $0.now] + texts($0.steps) } ?? [])
                }
            case .table(let label, let rows): [label] + rows.flatMap(\.self)
            case .result(let result): [result.state.text]
            case .requested(let change): [change.label, change.text]
            case .unsupported: []
            }
        }
        let changes = diff.map { [$0.label] + $0.lines.map { $0.text.trimmingCharacters(in: .whitespaces) } } ?? []
        return (header + body + changes).filter { !$0.isEmpty }
    }

    private func texts(_ steps: [MapStep]) -> [String] { steps.flatMap { [$0.text] + $0.table.flatMap(\.self) } }
}

extension SpecMapGallery.Scene {
    /// The mockups of the node on the screen, each labelled by its `alt`.
    func mockups(spanish: Bool) throws -> [SheetPart] {
        guard let node else { return [] }
        let blocks = try SpecMapGallery.mac(self, spanish: spanish).map().specMap?.node(node)?.blocks ?? []
        return blocks.compactMap { if case .mockup(let part) = $0 { part } else { nil } }
    }

    /// The screen reads every text the daemon wrote for it, the word of each change and state beside what
    /// it is about, and its diagrams, drawn. The iPhone and the Mac are both asked for the same.
    func assertReads(_ said: [String], spanish: Bool, file: StaticString = #filePath, line: UInt = #line) throws {
        let screen = "\(name) (\(spanish ? "es" : "en"))", button = spanish ? "Ver las specs" : "See the specs"
        guard let view else {
            assertShows(said, try SpecMapGallery.planWithoutSpecs(spanish: spanish).statedTexts, screen, file: file, line: line)
            return XCTAssertFalse(said.contains { $0.contains(button) }, "\(screen) offers specs it has not: \(said)", file: file, line: line)
        }
        let mac = try SpecMapGallery.mac(self, spanish: spanish)
        let map = try XCTUnwrap(mac.map().specMap, file: file, line: line)
        if showsList {
            let asked = map.nodes.filter { $0.kind != .summary && !$0.requests.isEmpty }
            XCTAssertEqual(asked.flatMap(\.requests).count, requests, screen, file: file, line: line)
            return assertShows(said, asked.flatMap { [$0.title] + $0.requests } + [spanish ? "Enviar los cambios pedidos" : "Send the requested changes"], screen, file: file, line: line)
        }
        guard opensMap || node != nil else {
            let card = try XCTUnwrap(mac.card(), file: file, line: line)
            let state = view == .delivery ? [spanish ? "sin validar" : "not validated"] : []
            return assertShows(said, card.statedTexts + [button] + state, screen, file: file, line: line)
        }

        let shown = try XCTUnwrap(node.map { map.node($0) } ?? map.summaryNode, file: file, line: line)
        var texts = shown.statedTexts + shown.rows
        if shown.kind == .summary {
            let groups = map.nodes.filter { $0.kind == .group && !map.children(of: $0.id).isEmpty }
            texts += [map.stage, map.summary] + groups.flatMap { [$0.title] + map.children(of: $0.id).map(\.row) }
        }
        if requests > 0 { texts.append(spanish ? "\(requests) cambios pedidos · Revisar y enviar" : "\(requests) changes requested · Review and send") }
        if view == .delivery { texts.append(spanish ? "caducado" : "out of date") }
        assertShows(said, texts, screen, file: file, line: line)
        if node == SpecMapMac.part { XCTAssertEqual(try mockups(spanish: spanish).count, 1, screen, file: file, line: line) }
        try shown.assertReadsBeforeAndNow(said, isChanged: node == SpecMapMac.full, screen, file: file, line: line)
        shown.assertDiagrams(said, asLists: opensDiagramsAsLists, screen, file: file, line: line)
    }
}

private extension MapNode {
    /// How its row reads: its title, the word of its change and the word of its state.
    var row: String { [title, mark?.word, state?.text].compactMap(\.self).joined(separator: ", ") }

    var rows: [String] {
        blocks.flatMap { block -> [String] in
            guard kind != .summary, case .lines(_, let lines) = block else { return [] }
            return lines.map { [$0.text, $0.mark?.word, $0.state?.text].compactMap(\.self).joined(separator: ", ") }
        }
    }

    var requests: [String] { blocks.compactMap { if case .requested(let change) = $0 { change.text } else { nil } } }

    func assertReadsBeforeAndNow(_ said: [String], isChanged: Bool, _ screen: String, file: StaticString, line: UInt) throws {
        let changed = blocks.flatMap { block -> [MapLane] in if case .steps(let lanes) = block { lanes.filter { $0.before != nil } } else { [] } }
        if isChanged { XCTAssertFalse(changed.isEmpty, "\(screen) has nothing that changed", file: file, line: line) }
        for lane in changed {
            let before = try XCTUnwrap(lane.before, file: file, line: line)
            let then = [before.label] + before.steps.map(\.text), now = [before.now] + lane.steps.map(\.text)
            assertReads(said, [lane.label] + then + now, file: file, line: line)
        }
    }

    /// Each diagram is drawn, or read as its list, and one the daemon made from the specs says so right under its title.
    func assertDiagrams(_ said: [String], asLists: Bool, _ screen: String, file: StaticString, line: UInt) {
        let diagrams = blocks.compactMap { block -> MapDiagram? in if case .diagram(let diagram) = block { diagram } else { nil } }
        let listed = asLists ? diagrams.filter { !$0.list.isEmpty } : []
        XCTAssertEqual(said.count { $0.contains(ClientScreenTexts.drawnDiagram) }, diagrams.count - listed.count, "diagrams drawn in \(screen): \(said)", file: file, line: line)
        for text in listed.flatMap(\.list) {
            let words = text.trimmingCharacters(in: CharacterSet(charactersIn: "└├│─ "))
            XCTAssertTrue(said.contains(words), "\(screen) does not list «\(words)»: \(said)", file: file, line: line)
        }
        for diagram in diagrams {
            guard let origin = diagram.origin else { continue }
            XCTAssertTrue(zip(said, said.dropFirst()).contains { $0 == diagram.title && $1 == origin }, "«\(diagram.title)» does not say «\(origin)» in \(screen): \(said)", file: file, line: line)
        }
    }
}
