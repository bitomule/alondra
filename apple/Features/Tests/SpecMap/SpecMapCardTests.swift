import AlondraContract
import AlondraFeatures
import ComposableArchitecture
import XCTest

/// The cards about a task's specs, opened in the iPhone and in the Mac.
@MainActor
final class SpecMapCardTests: XCTestCase {
    /// The Mac the other tests talk to renders what the daemon renders.
    func testTheMacOfTheTestsRendersWhatTheDaemonRenders() throws {
        for (suffix, spanish) in [("", false), ("-es", true)] {
            let gone = SpecMapMac.Request(id: "c4", element: "scenario:billing/partial-refunds/halfway", title: "A refund cancelled halfway", text: "Cover this one again")
            let mac = try SpecMapMac(spanish: spanish, requests: SpecMapMac.three + [gone])
            let mine = try XCTUnwrap(mac.map().specMap), theirs = try XCTUnwrap(Fixtures.document("task-specs-spec-map-plan" + suffix).specMap)
            XCTAssertEqual(mine.summary, theirs.summary)
            XCTAssertEqual(mine.actions, theirs.actions)
            for (mine, theirs) in zip(mine.nodes, theirs.nodes) { XCTAssertEqual(mine, theirs) }
            XCTAssertEqual(mine.nodes.count, theirs.nodes.count)
            XCTAssertEqual(try mac.card()?.sections, try Fixtures.document("card-plan-spec-map" + suffix).sections)
        }
    }

    // spec: spec-map-apps/cards/plan-shows-its-summary [unit]
    func testAPlanCardHoldsItsTextAndTheSummaryOfItsSpecsButNoMap() async throws {
        for app in SpecMapReader.App.allCases {
            let reader = try await SpecMapReader.open(app, SpecMapMac())
            XCTAssertNil(reader.document?.specMap)
            XCTAssertEqual(reader.document?.sections.map(\.id), ["card", "summary", "content", "specs", "requests", "context"])
            XCTAssertEqual(reader.buttons.map(\.label), ["Approve", "See the specs", "Request changes"])
            XCTAssertEqual(app == .iPhone ? reader.screens : [reader.isOnMap ? "map" : "card"], ["card"])
        }
    }

    // spec: spec-map-apps/cards/button-opens-the-first-change [unit]
    func testSeeTheSpecsOpensTheMapOnTheNodeTheDaemonSelected() async throws {
        for hidden in [false, true] {
            let phoneMac = try SpecMapMac(), deskMac = try SpecMapMac()
            for mac in [phoneMac, deskMac] { mac.hideMap(hidden) }
            let phone = try await SpecMapReader.open(.iPhone, phoneMac), desk = try await SpecMapReader.open(.mac, deskMac)
            for mac in [phoneMac, deskMac] { mac.hideMap(false) }

            try await phone.seeTheSpecs()
            XCTAssertEqual(phone.screens, ["card", "Summary"], "map \(hidden ? "not read" : "read") by the card")
            XCTAssertTrue(try opensOnTheSummary(phone))
            phone.back()
            XCTAssertEqual(phone.screens, ["card"])

            try await desk.seeTheSpecs()
            XCTAssertTrue(desk.isOnMap)
            XCTAssertEqual(desk.selected, "Summary")
            XCTAssertTrue(try opensOnTheSummary(desk))
        }
    }

    /// The author's summary is the first block of the node the map opens on.
    private func opensOnTheSummary(_ reader: SpecMapReader) throws -> Bool {
        let map = try XCTUnwrap(reader.specs?.map)
        guard case .text(let text, _)? = map.content(of: try XCTUnwrap(map.summaryNode)).blocks.first else { return false }
        return text.hasPrefix("*The agent's explanation, not taken from the specs*\n\n**A customer can get part of an order back**")
    }

    func testSeeTheSpecsGoesBackToTheSelectedNodeWhereverTheReaderWas() async throws {
        for app in SpecMapReader.App.allCases {
            let reader = try await SpecMapReader.open(app, SpecMapMac())
            try await reader.seeTheSpecs()
            reader.open(SpecMapMac.decision)
            try await reader.backToTheCard()
            try await reader.seeTheSpecs()
            XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, "Summary")
        }
    }

    // spec: spec-map-apps/cards/other-cards-open-their-map [unit]
    func testEachCardOpensItsOwnMapOnItsOwnNode() async throws {
        let cards: [(SpecMapMac.View, node: String, stage: String, asks: Bool)] = [
            (.delivery, "Part of an order", "Delivered · commit 0123456", true),
            (.change, "Refund in full", "Change waiting for approval", false),
            (.decision, "A refund never exceeds what is left", "Lasting decision", false),
        ]
        for app in SpecMapReader.App.allCases {
            for (view, node, stage, asks) in cards {
                let mac = try SpecMapMac(view)
                if view == .delivery { mac.select(SpecMapMac.part) }
                let reader = try await SpecMapReader.open(app, mac)
                XCTAssertNil(reader.document?.specMap)
                try await reader.seeTheSpecs()
                XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, node)
                XCTAssertEqual(reader.specs?.map.stage, stage)
                XCTAssertEqual(reader.specs?.map.nodes.contains { $0.actions.contains { $0.label == "Request a change" } }, asks)
            }
            let delivery = try await SpecMapReader.open(app, SpecMapMac(.delivery))
            XCTAssertEqual(delivery.specs?.map.node(SpecMapMac.atOnce)?.state?.text, "out of date")
        }
    }

    // spec: spec-map-apps/cards/task-detail-opens-the-map [unit]
    func testTheDetailOfATaskOpensTheSameMap() async throws {
        for app in SpecMapReader.App.allCases {
            let reader = try await SpecMapReader.open(app, SpecMapMac(.task))
            XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, "Refund in full")
            XCTAssertEqual(reader.specs?.map.nodes.flatMap(\.actions), [])
            reader.open(SpecMapMac.atOnce)
            XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, "Two refunds at the same time")
        }
    }

    // spec: spec-map-apps/cards/other-projects-look-as-before [unit]
    func testACardWithoutAMapLooksAsBefore() async throws {
        for name in ["card-delivery-plan", "card-delivery", "card-plan-specs"] {
            // The example holds every client's sections; one that does not announce the map of the previous engine gets none of the ones meant for it.
            let document = try Fixtures.document(name) { object in
                object["sections"] = (object["sections"] as? [[String: Any]])?.filter { $0["only"] as? String != "spec_map" }
            }
            XCTAssertNil(document.specMap)

            var phone = CardDetailFeature.State(key: ViewKey(rawValue: document.key))
            phone.screen.document = document
            let screen = Store(initialState: phone) { CardDetailFeature() }
            screen.send(.screen(.loaded(document)))
            XCTAssertNil(screen.specs, "\(name) offers nothing about the specs")
            XCTAssertEqual(screen.subject?.sections, document.sections.filter { !["card", "actions", "diff"].contains($0.id) })

            var state = MacPresentationFeature.State()
            state.selection = .viewKey(document.key)
            state.selectedViewKey = document.key
            let desk = Store(initialState: state) { MacPresentationFeature() }
            desk.send(.viewLoaded(document.key, .document(document)))
            XCTAssertNil(desk.specs, name)
            XCTAssertEqual(desk.detailDocument, document)
        }
    }
}
