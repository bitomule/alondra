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

    func testAPlanCardHoldsItsTabsAndTheSectionsOfEach() throws {
        for (name, titles) in [("card-plan-spec-map", ["Specs", "Plan"]), ("card-plan-spec-map-es", ["Specs", "Plan"])] {
            let plan = try document(name)
            XCTAssertEqual(plan.tabs.map(\.title), titles)
            let specs = plan.sections(inTab: "specs"), text = plan.sections(inTab: "plan")
            XCTAssertTrue(specs.contains { $0.id == "spec_map" })
            XCTAssertFalse(text.contains { $0.id == "spec_map" })
            XCTAssertEqual(specs.first, text.first, "the card and its buttons are the same on both tabs")
        }
    }

    func testAViewWithoutTabsKeepsEverySection() throws {
        let card = try document("card-question")
        XCTAssertEqual(card.tabs, [])
        XCTAssertEqual(card.sections(inTab: "specs"), card.sections)
        XCTAssertNil(card.specMap)
    }

    func testTheMapHoldsEveryNodeAndBlockTheDaemonSent() throws {
        let map = try XCTUnwrap(document("card-plan-spec-map-es").specMap)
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
        let map = try XCTUnwrap(document("card-plan-spec-map-es").specMap)
        let blocks = try XCTUnwrap(map.node("scenario:billing/partial-refunds/at-once")).blocks
        let requested = blocks.compactMap { block -> MapRequestedChange? in if case let .requested(change) = block { change } else { nil } }
        XCTAssertEqual(requested.map(\.text), ["What if a partial refund already exists?"])
        XCTAssertEqual(requested.first?.actions.map(\.label), ["Editar la petición", "Quitar la petición"])
        XCTAssertEqual(requested.first?.orphaned, false)
    }

    func testADeliveredScenarioSaysItsState() throws {
        let map = try XCTUnwrap(document("card-delivery-spec-map").specMap)
        XCTAssertEqual(map.node("scenario:billing/partial-refunds/at-once")?.state?.text, "out of date")
        XCTAssertNil(map.node("scenario:billing/refunds/in-part")?.state)
    }

    // spec: spec-map-apps/map/unknown-block [unit]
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
