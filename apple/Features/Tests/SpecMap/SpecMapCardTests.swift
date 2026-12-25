import AlondraContract
import AlondraFeatures
import ComposableArchitecture
import XCTest

/// The cards about a task's specs, opened in the iPhone and in the Mac.
@MainActor
final class SpecMapCardTests: XCTestCase {
    private func folded(_ reader: SpecMapReader) -> [String] {
        reader.specs?.map.folded.map { node in
            [node.title, node.mark?.symbol, node.mark?.word, node.state?.text].compactMap(\.self).joined(separator: " | ")
        } ?? []
    }

    private func sections(_ reader: SpecMapReader) -> [String] {
        reader.document?.sections.filter { reader.specs?.shows($0) ?? true }.map(\.id) ?? []
    }

    /// The Mac the other tests talk to renders what the daemon renders.
    func testTheMacOfTheTestsRendersTheMapOfTheDaemon() throws {
        for (name, spanish) in [("card-plan-spec-map-requests", false), ("card-plan-spec-map-requests-es", true)] {
            let gone = SpecMapMac.Request(id: "c4", element: "scenario:billing/partial-refunds/cancelled", title: "A refund cancelled halfway", text: "Cover this one again")
            let rendered = try SpecMapMac(spanish: spanish, requests: SpecMapMac.three + [gone]).document()
            let example = try Fixtures.document(name)
            XCTAssertEqual(rendered.specMap?.summary, example.specMap?.summary)
            XCTAssertEqual(rendered.specMap?.actions, example.specMap?.actions)
            for (mine, theirs) in zip(rendered.specMap?.nodes ?? [], example.specMap?.nodes ?? []) where mine.kind != .component { XCTAssertEqual(mine, theirs) }
            XCTAssertEqual(rendered.specMap?.nodes.count, example.specMap?.nodes.count)
        }
    }

    // spec: spec-map-apps/cards/plan-opens-folded [unit]
    func testAPlanOpensOnItsOwnTextWithTheSpecsFolded() async throws {
        for app in SpecMapReader.App.allCases {
            let reader = try await SpecMapReader.open(app, SpecMapMac())
            XCTAssertEqual(reader.specs?.tabs.map(\.title), ["Specs", "Plan"])
            XCTAssertEqual(reader.specs?.tab, "plan")
            XCTAssertEqual(reader.specs?.readsMap, false)
            XCTAssertEqual(sections(reader), ["card", "content", "context"])
            XCTAssertEqual(reader.specs?.map.summary, "Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new")
            XCTAssertEqual(folded(reader), ["billing | ~ | 3 new, 1 changed, 1 removed", "Refunds | ~ | 1 changed, 1 removed", "Partial refunds | + | new"])

            let buttons = reader.buttons.map(\.label)
            XCTAssertEqual(buttons, ["Approve", "See the specs", "Request changes"])
            reader.send(.tabSelected("specs"))
            XCTAssertEqual(reader.specs?.readsMap, true)
            XCTAssertEqual(sections(reader), ["card"], "the map takes the place of the text")
            XCTAssertEqual(reader.buttons.map(\.label), buttons)
        }
    }

    // spec: spec-map-apps/cards/folded-row-opens-its-node [unit]
    func testAFoldedRowOpensTheMapOnItsNode() async throws {
        let phone = try await SpecMapReader.open(.iPhone, SpecMapMac())
        phone.send(.nodeOpened(SpecMapMac.partial))
        XCTAssertEqual(phone.specs?.tab, "specs")
        XCTAssertEqual(phone.screens, ["Summary", "billing", "Partial refunds"])

        let mac = try await SpecMapReader.open(.mac, SpecMapMac())
        mac.send(.nodeOpened(SpecMapMac.partial))
        XCTAssertEqual(mac.specs?.tab, "specs")
        XCTAssertEqual(mac.selected, "Partial refunds")
        XCTAssertTrue(mac.tree.contains("    Partial refunds"), "the tree shows it")
    }

    // spec: spec-map-apps/cards/delivery-opens-folded [unit]
    func testADeliveryOpensOnItsResultWithTheStateOfItsSpecs() async throws {
        for app in SpecMapReader.App.allCases {
            let english = try await SpecMapReader.open(app, SpecMapMac(.delivery))
            XCTAssertEqual(english.specs?.tabs.map(\.title), ["Specs", "Result"])
            XCTAssertEqual(english.specs?.tab, "result")
            XCTAssertEqual(english.specs?.map.stage, "Delivered · commit 0123456")
            XCTAssertEqual(folded(english), ["billing | ~ | 3 new, 1 changed, 1 removed", "Refunds | ~ | 1 changed, 1 removed | passed", "Partial refunds | + | new | out of date"])

            let spanish = try await SpecMapReader.open(app, SpecMapMac(.delivery, spanish: true))
            XCTAssertEqual(spanish.specs?.tabs.map(\.title), ["Specs", "Resultado"])
            XCTAssertEqual(spanish.specs?.tab, "result")
        }
    }

    // spec: spec-map-apps/cards/change-card-opens-on-change [unit]
    func testAChangeToApprovedSpecsOpensOnWhyItIsAsked() async throws {
        for app in SpecMapReader.App.allCases {
            for (spanish, tabs, row) in [(false, ["Specs", "Change"], "Partial refunds | + | new"), (true, ["Specs", "Cambio"], "Partial refunds | + | nueva")] {
                let reader = try await SpecMapReader.open(app, SpecMapMac(.change, spanish: spanish))
                XCTAssertEqual(reader.specs?.tabs.map(\.title), tabs)
                XCTAssertEqual(reader.specs?.tab, "change")
                XCTAssertTrue(folded(reader).contains(row))
                XCTAssertEqual(reader.specs?.map.nodes.flatMap(\.actions), [])
                XCTAssertEqual(reader.specs?.canRequest, false)
            }
        }
    }

    // spec: spec-map-apps/cards/task-detail-opens-the-map [unit]
    func testTheDetailOfATaskOpensTheSameMap() async throws {
        for app in SpecMapReader.App.allCases {
            let reader = try await SpecMapReader.open(app, SpecMapMac(.task))
            XCTAssertEqual(reader.specs?.readsMap, true)
            XCTAssertEqual(reader.specs?.tabs, [])
            XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, "Summary")
            XCTAssertEqual(reader.specs?.map.nodes.flatMap(\.actions), [])
            reader.send(.nodeOpened(SpecMapMac.atOnce))
            XCTAssertEqual(app == .iPhone ? reader.screens.last : reader.selected, "Two refunds at the same time")
        }
    }

    // spec: spec-map-apps/cards/other-projects-look-as-before [unit]
    func testACardWithoutAMapLooksAsBefore() async throws {
        for name in ["card-delivery-plan", "card-delivery", "card-plan-specs", "card-delivery-specs"] {
            // The example holds every client's sections; to one that does not announce its map the daemon sends neither the map nor its tabs.
            let document = try Fixtures.document(name) { object in
                object["tabs"] = nil
                object["sections"] = (object["sections"] as? [[String: Any]])?.filter { $0["id"] as? String != "spec_map" }
            }
            XCTAssertNil(document.specMap)

            var phone = CardDetailFeature.State(key: ViewKey(rawValue: document.key))
            phone.screen.document = document
            let screen = Store(initialState: phone) { CardDetailFeature() }
            screen.send(.screen(.loaded(document)))
            XCTAssertNil(screen.specs, "\(name) shows no selector and no folded specs")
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
