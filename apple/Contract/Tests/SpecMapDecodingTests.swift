import AlondraContract
import Foundation
import XCTest

/// The map as the daemon renders it for a client that draws it, read by the app.
final class SpecMapDecodingTests: XCTestCase {
    private func document(_ name: String) throws -> ViewDocument {
        let environment = ProcessInfo.processInfo.environment
        let url = URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
            .appendingPathComponent("fixtures/views/cards/\(name).json")
        return try ContractCodec.decode(ViewDocument.self, from: Data(contentsOf: url))
    }

    func testACardAboutSpecsHoldsNoMap() throws {
        for name in ["card-plan-spec-map", "card-delivery-spec-map", "card-change-spec-map", "card-decision-spec-map", "card-question"] {
            XCTAssertNil(try document(name).specMap, name)
        }
    }

    func testTheMapHoldsEveryNodeAndBlockTheDaemonSent() throws {
        let map = try XCTUnwrap(document("task-specs-spec-map-plan-es").specMap)
        XCTAssertEqual(map.stage, "Plan por aprobar")
        XCTAssertEqual(map.selected, "summary")
        XCTAssertEqual(map.children(of: "component:billing").map(\.title), ["Refunds", "Receipts", "Partial refunds"])
        XCTAssertEqual(map.ancestors(of: "scenario:billing/refunds/full").map(\.kind), [.group, .component, .spec])
        XCTAssertFalse(map.nodes.contains { $0.kind == .other }, "a kind of node the app does not know")
        XCTAssertFalse(map.nodes.flatMap(\.blocks).contains(.unsupported), "a kind of block the app does not know")

        let changed = try XCTUnwrap(map.node("scenario:billing/refunds/full"))
        XCTAssertEqual(changed.mark, MapMark(change: .changed, symbol: "~", word: "cambiado"))
        let lanes = changed.blocks.flatMap { block -> [MapLane] in if case let .steps(lanes) = block { lanes } else { [] } }
        let then = try XCTUnwrap(lanes.first { $0.kind == .then })
        XCTAssertEqual(then.label, "Entonces")
        XCTAssertEqual(then.before, MapBefore(label: "Antes", now: "Ahora", steps: [MapStep(text: "the customer receives 30 EUR")]))
        XCTAssertEqual(then.steps.map(\.text), ["the customer receives 30 EUR and a receipt"])
    }

    func testARequestedChangeKeepsItsTextAndWhatCanBeDoneWithIt() throws {
        let map = try XCTUnwrap(document("task-specs-spec-map-plan-es").specMap)
        let blocks = try XCTUnwrap(map.node("spec:billing/partial-refunds")).blocks
        let requested = blocks.compactMap { block -> MapRequestedChange? in if case let .requested(change) = block { change } else { nil } }
        XCTAssertEqual(requested.map(\.text), ["Say who can ask for one"])
        XCTAssertEqual(requested.first?.actions.map(\.label), ["Editar la petición", "Quitar la petición"])
        XCTAssertEqual(requested.first?.orphaned, false)
    }

    // spec: spec-map-apps/map/spec-diff
    func testAChangedSpecKeepsTheDiffOfItsFileLineByLine() throws {
        let map = try XCTUnwrap(document("task-specs-spec-map-plan").specMap)
        let diff = try XCTUnwrap(map.node("spec:billing/refunds")?.diff)
        XCTAssertEqual(diff.label, "Diff")
        XCTAssertEqual(diff.lines.map(\.symbol).joined(), "   −−−−−−−+")
        XCTAssertEqual(diff.lines.last?.kind, .added)
        XCTAssertEqual(diff.lines.last?.text, "    Then the customer receives 30 EUR and a receipt, by email and in the list of their orders")
        XCTAssertNil(map.node("spec:billing/receipts")?.diff, "a spec that does not change")

        let json = #"{"label":"Diff","lines":[{"kind":"gap","symbol":"⋯","text":""},{"kind":"moved","symbol":"→","text":"Still here"}]}"#
        XCTAssertEqual(try JSONDecoder().decode(MapDiff.self, from: Data(json.utf8)).lines.map(\.kind), [.gap, .context])
    }

    // spec: spec-map-apps/diagrams/a-diagram-drawn-from-the-specs-says-where-it-comes-from
    // spec: spec-map-apps/diagrams/a-diagram-without-a-list-keeps-its-code
    func testOnlyAGeneratedDiagramSaysWhereItComesFromAndHoldsItsList() throws {
        func diagrams(_ node: String, _ map: SpecMap) -> [MapDiagram] {
            map.node(node)?.blocks.compactMap { block in if case let .diagram(diagram) = block { diagram } else { nil } } ?? []
        }
        for (name, origin) in [("task-specs-spec-map-plan", "Generated from the specs"), ("task-specs-spec-map-plan-es", "Generado de las specs")] {
            let map = try XCTUnwrap(document(name).specMap)
            let tree = try XCTUnwrap(diagrams("component:billing", map).first)
            XCTAssertEqual(tree.origin, origin)
            XCTAssertEqual(tree.list.count, 9)
            XCTAssertEqual(tree.list.prefix(2), ["billing", "└ ~ Refunds"])
            XCTAssertEqual(try JSONDecoder().decode(MapBlock.self, from: JSONEncoder().encode(MapBlock.diagram(tree))), .diagram(tree))

            let cited = try XCTUnwrap(diagrams("scenario:billing/partial-refunds/part", map).first)
            XCTAssertNil(cited.origin)
            XCTAssertEqual(cited.list, [])
        }
    }

    func testADeliveredScenarioSaysItsState() throws {
        let map = try XCTUnwrap(document("task-specs-spec-map-delivery").specMap)
        XCTAssertEqual(map.node("scenario:billing/partial-refunds/at-once")?.state?.text, "out of date")
        XCTAssertNil(map.node("scenario:billing/refunds/in-part")?.state)
    }

    // spec: spec-map-apps/map/unknown-block
    func testWhatANewerDaemonAddsLeavesTheRestOfTheMap() throws {
        let json = #"""
        {"type":"spec_map","stage":"s","summary":"l","selected":"a","nodes":[{"id":"a","kind":"chapter","title":"A","blocks":[
          {"type":"hologram","depth":3},{"type":"text","text":"Still here"}]}]}
        """#
        guard case let .specMap(map) = try JSONDecoder().decode(ViewItem.self, from: Data(json.utf8)) else { return XCTFail() }
        XCTAssertEqual(map.nodes[0].kind, .other)
        XCTAssertEqual(map.nodes[0].blocks, [.unsupported, .text("Still here", mark: nil)])
    }
}
