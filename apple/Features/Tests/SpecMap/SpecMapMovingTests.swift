import AlondraContract
import AlondraFeatures
import ComposableArchitecture
import XCTest

/// Moving through the map: the stack of screens of the iPhone and the tree of the Mac.
@MainActor
final class SpecMapMovingTests: XCTestCase {
    // spec: spec-map-apps/map/iphone-stack [unit]
    func testOnTheIPhoneEachLevelIsAScreenOverTheOneBefore() async throws {
        let phone = try await SpecMapReader.open(.iPhone, SpecMapMac(), at: .map)
        phone.backToTheSummary()
        XCTAssertEqual(phone.screens, ["Summary"])
        for node in ["component:billing", "spec:billing/refunds", SpecMapMac.full] { phone.send(.nodeOpened(node)) }
        XCTAssertEqual(phone.screens, ["Summary", "billing", "Refunds", "Refund in full"])
        for left in [["Summary", "billing", "Refunds"], ["Summary", "billing"], ["Summary"]] {
            phone.back()
            XCTAssertEqual(phone.screens, left)
        }
    }

    func testANodeThatLeadsToAnotherPutsItOverItself() async throws {
        let phone = try await SpecMapReader.open(.iPhone, SpecMapMac(), at: .map)
        phone.backToTheSummary()
        phone.send(.nodeOpened(SpecMapMac.atOnce))
        phone.send(.nodeOpened(SpecMapMac.decision))
        XCTAssertEqual(phone.screens, ["Summary", "billing", "Partial refunds", "Two refunds at the same time", "A refund never exceeds what is left"])
        phone.back()
        XCTAssertEqual(phone.screens.last, "Two refunds at the same time")
    }

    // spec: spec-map-apps/map/iphone-reaches-every-node [unit]
    func testTheSummaryOfTheIPhoneLeadsToEveryGroup() async throws {
        let phone = try await SpecMapReader.open(.iPhone, SpecMapMac(), at: .map)
        phone.backToTheSummary()
        let map = try XCTUnwrap(phone.specs?.map)
        let content = map.content(of: try XCTUnwrap(map.summaryNode))
        XCTAssertEqual(content.groups.map(\.title), ["Components", "Decisions", "Files", "Rest of the project"])
        XCTAssertEqual(content.groups.map { $0.nodes.map(\.title) }, [
            ["billing"], ["A refund never exceeds what is left"],
            ["specs/billing/partial-refunds.feature", "specs/billing/refunds.feature", "specs/billing/receipts.feature", "specs/probata.toml"],
            ["shipping"],
        ])
        let besidesDiagrams = content.blocks.filter { if case .diagram = $0 { false } else { true } }
        XCTAssertEqual(besidesDiagrams.count, 1, "the author's summary, and nothing listed twice")
        for node in content.groups.flatMap(\.nodes) {
            phone.send(.nodeOpened(node.id))
            XCTAssertEqual(phone.screens, ["Summary", node.title])
            phone.back()
        }
    }

    // spec: spec-map-apps/map/mac-sidebar [unit]
    func testOnTheMacTheTreeIsInTheSidebarAndItsNodeInTheDetail() async throws {
        let mac = try await SpecMapReader.open(.mac, SpecMapMac(), at: .map)
        XCTAssertEqual(mac.tree, ["Summary", "Components", "  billing", "    Refunds", "    Receipts", "    Partial refunds", "Decisions", "  A refund never exceeds what is left", "Files", "Rest of the project"], "open and closed as the daemon sent it")

        mac.open(SpecMapMac.full)
        let tree = ["Summary", "Components", "  billing", "    Refunds", "      Refund in full", "      Refund in part", "    Receipts", "    Partial refunds", "Decisions", "  A refund never exceeds what is left", "Files", "Rest of the project"]
        XCTAssertEqual(mac.selected, "Refund in full")
        XCTAssertEqual(mac.specs?.map.path(to: SpecMapMac.full).joined(separator: " › "), "billing › Refunds › Refund in full")
        XCTAssertEqual(mac.tree, tree)

        for (move, selected) in [(SpecMapPosition.Move.down, "Refund in part"), (.up, "Refund in full"), (.up, "Refunds")] {
            mac.send(.moved(move))
            XCTAssertEqual(mac.selected, selected)
        }
        mac.send(.moved(.left))
        XCTAssertFalse(mac.tree.contains("      Refund in full"), "left closes it")
        mac.send(.moved(.right))
        XCTAssertTrue(mac.tree.contains("      Refund in full"), "right opens it")
        mac.send(.moved(.left))
        mac.send(.moved(.left))
        XCTAssertEqual(mac.selected, "billing", "left goes to what holds a closed node")
    }

    // spec: spec-map-apps/map/rest-of-the-project [unit]
    func testTheComponentsTheTaskDoesNotTouchComeLastAndClosed() async throws {
        let phone = try await SpecMapReader.open(.iPhone, SpecMapMac(), at: .map)
        phone.backToTheSummary()
        let map = try XCTUnwrap(phone.specs?.map)
        XCTAssertEqual(map.content(of: try XCTUnwrap(map.summaryNode)).groups.last?.nodes.map(\.note), ["2 specs"])
        phone.open("component:shipping")
        XCTAssertEqual(phone.screens, ["Summary", "shipping"])
        let shipping = map.content(of: try XCTUnwrap(map.node("component:shipping")))
        XCTAssertEqual(shipping.groups.flatMap(\.nodes).map(\.title), ["Parcels", "Returns"])
        XCTAssertEqual(shipping.groups.flatMap(\.nodes).map(\.note), ["2 scenarios", "1 scenario"])

        let mac = try await SpecMapReader.open(.mac, SpecMapMac(), at: .map)
        XCTAssertEqual(mac.tree.last, "Rest of the project")
        mac.send(.nodeToggled("rest"))
        XCTAssertEqual(Array(mac.tree.suffix(2)), ["Rest of the project", "  shipping"])
        mac.send(.nodeToggled("component:shipping"))
        XCTAssertEqual(Array(mac.tree.suffix(3)), ["  shipping", "    Parcels", "    Returns"])
    }

    // spec: spec-map-apps/map/unknown-block [unit]
    func testABlockTheAppDoesNotKnowKeepsItsPlaceBetweenTheOthers() throws {
        let json = #"{"stage":"s","summary":"l","selected":"a","nodes":[{"id":"a","kind":"spec","title":"A","blocks":[{"type":"text","text":"Before"},{"type":"hologram","depth":3},{"type":"text","text":"After"}]}]}"#
        let map = try JSONDecoder().decode(SpecMap.self, from: Data(json.utf8))
        XCTAssertEqual(map.content(of: map.nodes[0]).blocks, [.text("Before", mark: nil), .unsupported, .text("After", mark: nil)])
    }

    // spec: spec-map-apps/map/moving-asks-nothing [unit]
    func testMovingThroughTheMapAsksTheDaemonForNothing() async throws {
        for app in SpecMapReader.App.allCases {
            let mac = try SpecMapMac()
            let reader = try await SpecMapReader.open(app, mac, at: .map)
            let loads = mac.loads
            for _ in 0..<2 {
                for node in try XCTUnwrap(reader.specs?.map.nodes) {
                    reader.send(.nodeOpened(node.id))
                    await reader.send(.nodeToggled(node.id)).finished()
                    if app == .iPhone { reader.backToTheSummary() }
                }
            }
            reader.send(.nodeOpened("summary"))
            XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, "Summary")
            XCTAssertEqual(mac.loads, loads, "\(app) loaded the view again")
            XCTAssertEqual(mac.sent, [], "\(app) sent something")
        }
    }

    // spec: spec-map-apps/map/selection-survives-a-new-map [unit]
    func testANewMapKeepsTheReaderWhereTheyWere() async throws {
        let changes: [(change: (SpecMapMac) -> Void, screens: [String])] = [
            ({ $0.rename(SpecMapMac.atOnce, "Two refunds together") }, ["Summary", "billing", "Partial refunds", "Two refunds together"]),
            ({ $0.drop(SpecMapMac.atOnce) }, ["Summary", "billing", "Partial refunds"]),
            ({ $0.drop(SpecMapMac.atOnce, SpecMapMac.partial) }, ["Summary", "billing"]),
        ]
        for (change, screens) in changes {
            for app in SpecMapReader.App.allCases {
                let mac = try SpecMapMac()
                let reader = try await SpecMapReader.open(app, mac, at: .map)
                if app == .iPhone { reader.backToTheSummary() } else { reader.send(.nodeToggled("spec:billing/receipts")) }
                reader.send(.nodeOpened(SpecMapMac.atOnce))
                change(mac)
                try await reader.receive()
                if app == .iPhone {
                    XCTAssertEqual(reader.screens, screens)
                } else {
                    XCTAssertEqual(reader.selected, screens.last)
                    XCTAssertTrue(reader.tree.contains("      Receipt by email"), "what the reader opened stays open")
                }
            }
        }
    }

    // spec: spec-map-apps/map/actions-of-a-node [unit]
    func testANodeOffersOnlyWhatTheDaemonAllows() async throws {
        for app in SpecMapReader.App.allCases {
            let mac = try SpecMapMac()
            let reader = try await SpecMapReader.open(app, mac, at: .map)
            for node in try XCTUnwrap(reader.specs?.map.nodes) {
                XCTAssertEqual(node.actions.map(\.label), node.kind == .summary ? ["Change the level", "Request a change"] : ["Request a change"], node.title)
                XCTAssertEqual(node.actions.map(\.key), node.kind == .summary ? ["N", "c"] : ["c"], node.title)
            }
            mac.close()
            try await reader.receive()
            XCTAssertEqual(reader.specs?.map.nodes.flatMap(\.actions), [])
        }
    }

    // spec: spec-map-apps/map/actions-of-a-node [unit]
    func testTheLevelIsChosenInItsMenuAndSentOnce() async throws {
        for app in SpecMapReader.App.allCases {
            let mac = try SpecMapMac()
            let reader = try await SpecMapReader.open(app, mac, at: .map)
            let level = try XCTUnwrap(reader.specs?.map.summaryNode?.actions.first)
            reader.send(.actionTapped(level, node: "summary"))
            XCTAssertEqual(reader.specs?.choosing, level)
            XCTAssertEqual(mac.sent, [])
            await reader.send(.optionPicked(level, optionID: "none")).finished()
            XCTAssertEqual(mac.sent.map(\.actionId), [level.id])
            XCTAssertEqual(mac.sent.map(\.optionId), ["none"])
            XCTAssertNil(reader.specs?.choosing)
        }
    }
}
