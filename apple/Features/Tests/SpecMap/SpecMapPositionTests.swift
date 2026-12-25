import AlondraContract
import AlondraFeatures
import XCTest

final class SpecMapPositionTests: XCTestCase {
    private let full = "scenario:billing/refunds/full"

    private func map(without gone: Set<String> = [], titled title: String = "Full refund") -> SpecMap {
        SpecMap(stage: "Plan waiting for approval", summary: "Specs and scenarios: 1 changed", nodes: [
            MapNode(id: "summary", kind: .summary, title: "Summary"),
            MapNode(id: "components", kind: .group, title: "Components", open: true),
            MapNode(id: "component:billing", parent: "components", kind: .component, title: "billing", open: true),
            MapNode(id: "spec:billing/refunds", parent: "component:billing", kind: .spec, title: "Refunds"),
            MapNode(id: full, parent: "spec:billing/refunds", kind: .scenario, title: title),
            MapNode(id: "files", kind: .group, title: "Files"),
            MapNode(id: "file:specs/probata.toml", parent: "files", kind: .file, title: "specs/probata.toml"),
        ].filter { !gone.contains($0.id) }, selected: "summary")
    }

    private func shown(_ position: SpecMapPosition, _ map: SpecMap) -> [String] {
        position.rows(in: map).map { String(repeating: " ", count: $0.depth) + $0.node.title }
    }

    // spec: spec-map-apps/map/mac-sidebar [unit]
    func testTheTreeStartsOpenAndClosedAsTheDaemonSentIt() {
        let position = SpecMapPosition(map: map())
        XCTAssertEqual(position.selected, "summary")
        XCTAssertEqual(shown(position, map()), ["Summary", "Components", " billing", "  Refunds", "Files"])
        XCTAssertEqual(position.rows(in: map()).map(\.isExpandable), [false, true, true, true, true])
    }

    func testGoingToANodeOpensWhatIsAboveIt() {
        var position = SpecMapPosition(map: map())
        position.close("components", in: map())
        XCTAssertEqual(shown(position, map()), ["Summary", "Components", "Files"])
        position.select(full, in: map())
        XCTAssertEqual(shown(position, map()), ["Summary", "Components", " billing", "  Refunds", "   Full refund", "Files"])
        XCTAssertEqual(map().path(to: position.selected), ["billing", "Refunds", "Full refund"])
    }

    func testClosingWhatHoldsTheSelectedNodeSelectsTheClosedOne() {
        var position = SpecMapPosition(map: map(), selecting: full)
        position.close("component:billing", in: map())
        XCTAssertEqual(position.selected, "component:billing")
        XCTAssertEqual(shown(position, map()), ["Summary", "Components", " billing", "Files"])
        position.open("component:billing")
        XCTAssertEqual(shown(position, map()), ["Summary", "Components", " billing", "  Refunds", "   Full refund", "Files"])
    }

    // spec: spec-map-apps/map/iphone-stack [unit]
    func testThePhoneStacksOneScreenPerLevelOverTheSummaryAndNoneForAGroup() {
        XCTAssertEqual(map().screens(to: "summary").map(\.title), ["Summary"])
        XCTAssertEqual(map().screens(to: full).map(\.title), ["Summary", "billing", "Refunds", "Full refund"])
        XCTAssertEqual(map().screens(to: "file:specs/probata.toml").map(\.title), ["Summary", "specs/probata.toml"])
    }

    // spec: spec-map-apps/map/selection-survives-a-new-map [unit]
    func testANewVersionOfTheMapKeepsTheReaderWhereTheyWere() {
        for (arrived, screens) in [
            (map(titled: "Refund in full"), ["Summary", "billing", "Refunds", "Refund in full"]),
            (map(without: [full]), ["Summary", "billing", "Refunds"]),
            (map(without: [full, "spec:billing/refunds"]), ["Summary", "billing"]),
            (map(without: [full, "spec:billing/refunds", "component:billing", "components"]), ["Summary"]),
        ] {
            var position = SpecMapPosition(map: map(), selecting: full)
            position.settle(on: arrived)
            XCTAssertEqual(arrived.screens(to: position.selected).map(\.title), screens)
        }
    }

    func testANodeTheMapDoesNotHoldIsNotSelected() {
        XCTAssertEqual(SpecMapPosition(map: map(), selecting: "spec:gone").selected, "summary")
    }
}
