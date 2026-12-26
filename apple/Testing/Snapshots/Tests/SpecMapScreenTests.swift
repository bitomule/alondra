import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import UIKit
import XCTest

/// What the iPhone says of a task's specs, read as VoiceOver reads it, in both languages.
@MainActor
final class SpecMapScreenTests: XCTestCase {
    private var reader: ScreenReader!
    private let languages: [(language: SnapshotLanguage, spanish: Bool)] = [(.english, false), (.spanish, true)]

    override func setUp() async throws { reader = try ScreenReader() }
    override func tearDown() async throws { reader.stop() }

    private func card(_ mac: SpecMapMac, _ language: SnapshotLanguage = .english) async throws -> [String] {
        let store = try SpecMapScreens.card(mac)
        return try await reader.read(language: language) { NavigationStack { CardDetailView(store: store) }.environment(\.storedFiles, SpecMapScreens.files) }
    }

    private func summary(_ mac: SpecMapMac, _ language: SnapshotLanguage = .english) async throws -> [String] {
        let screen = try SpecMapScreens.summary(mac)
        return try await reader.read(language: language) { NavigationStack { screen } }
    }

    private func node(_ id: String, _ mac: SpecMapMac, _ language: SnapshotLanguage = .english) async throws -> [String] {
        let screen = try SpecMapScreens.node(id, mac)
        return try await reader.read(language: language) { NavigationStack { screen } }
    }

    /// A node on its own, for blocks the examples do not hold.
    private func blocks(_ blocks: [MapBlock], diff: MapDiff? = nil, _ language: SnapshotLanguage = .english) async throws -> [String] {
        let store = try SpecMapScreens.specs(SpecMapMac())
        return try await reader.read(language: language) {
            SpecNodeContent(store: store, node: MapNode(id: "spec:a", kind: .spec, title: "A", blocks: blocks, diff: diff)) { _ in }.environment(\.storedFiles, SpecMapScreens.files)
        }
    }

    // spec: spec-map-apps/cards/plan-shows-its-summary [unit]
    func test_aPlanReadsTheSummaryOfItsSpecsThenItsTextAndNoMap() async throws {
        for (language, spanish) in languages {
            let said = try await card(SpecMapMac(spanish: spanish), language)
            assertSays(said, spanish
                ? ["Un cliente puede recuperar parte de un pedido", "Se rechaza", "Por qué", "Soporte devuelve esas partes a mano", "Point 1: refund part of an order", SpecMapMac.passage, "Specs y escenarios: 3 nuevos, 1 cambiado, 1 eliminado · Decisiones: 1 nueva", "Ver las specs"]
                : ["A customer can get part of an order back", "It is refused", "Why", "Support refunds those parts by hand", "Point 1: refund part of an order", SpecMapMac.passage, "Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new", "See the specs"])
            XCTAssertEqual(said.filter { $0.contains(SpecMapMac.passage) }.count, 1, "the plan is drawn once")
            assertNeverSays(said, ["billing", "Refund in full", "Receipts"])
        }
    }

    // spec: spec-map-apps/cards/other-cards-open-their-map [unit]
    func test_theOtherCardsReadTheirOwnTextAndNoMap() async throws {
        for (language, spanish) in languages {
            let button = spanish ? "Ver las specs" : "See the specs"
            for view in [SpecMapMac.View.delivery, .change, .decision] {
                let said = try await card(SpecMapMac(view, spanish: spanish), language)
                assertSays(said, [button])
                assertNeverSays(said, ["Refund in full", "Receipts", "Partial refunds, "])
            }
            assertSays(try await card(SpecMapMac(.delivery, spanish: spanish), language), ["0123456"])
        }
    }

    // spec: spec-map-apps/cards/other-projects-look-as-before [unit]
    func test_aCardWithoutAMapReadsAsBefore() async throws {
        let store = SpecMapScreens.plain(try Fixtures.document("card-delivery-plan"))
        let said = try await reader.read { NavigationStack { CardDetailView(store: store) } }
        assertSays(said, ["Index the whole library", "Show indexing progress on the home screen", "Report", "Task", "Redraft: analyse the whole library at once"])
        assertNeverSays(said, ["Specs", "Request a change"])
    }

    // spec: spec-map-apps/map/iphone-reaches-every-node [unit]
    func test_theSummaryListsEveryGroupInTheOrderOfTheMap() async throws {
        assertSays(try await summary(SpecMapMac()), [
            "A customer can get part of an order back", "Why", "Support refunds those parts by hand",
            "Components", "billing", "Decisions", "A refund never exceeds what is left, new",
            "Files", "specs/billing/partial-refunds.feature, new", "specs/billing/refunds.feature, changed", "specs/billing/receipts.feature, changed", "specs/probata.toml, changed",
            "Rest of the project", "shipping, unchanged, 2 specs",
        ])
    }

    // spec: spec-map-apps/map/rest-of-the-project [unit]
    func test_aComponentTheTaskDoesNotTouchReadsItsNote() async throws {
        for (language, spanish) in languages {
            let mac = try SpecMapMac(spanish: spanish)
            assertSays(try await summary(mac, language), spanish ? ["Resto del proyecto", "shipping, sin cambios, 2 specs"] : ["Rest of the project", "shipping, unchanged, 2 specs"])
            assertSays(try await node("component:shipping", mac, language), spanish ? ["Parcels, sin cambios, 2 escenarios"] : ["Parcels, unchanged, 2 scenarios"])
        }
    }

    // spec: spec-map-apps/map/spec-diff [unit]
    func test_aChangedSpecEndsWithItsDiffAndSaysWhatEachLineDoes() async throws {
        for (language, spanish) in languages {
            let said = try await node(SpecMapMac.refunds, SpecMapMac(spanish: spanish), language)
            assertSays(said, ["Refund in full, ", "Refund in part, ", "Diff", "Scenario: Refund in full", "\(spanish ? "eliminada" : "removed"):     Then the customer receives 30 EUR", "\(spanish ? "añadida" : "added"):     Then the customer receives 30 EUR and a receipt"])
            XCTAssertTrue(said.contains { $0.hasSuffix("by email and in the list of their orders") }, "the wide line is whole")
        }
        assertNeverSays(try await node("spec:billing/receipts", SpecMapMac()), ["Diff"])
        let gap = MapDiff(label: "Diff", lines: [.init(kind: .context, symbol: " ", text: "Given a paid order"), .init(kind: .gap, symbol: "⋯", text: ""), .init(kind: .added, symbol: "+", text: "Then a receipt")])
        assertSays(try await blocks([.text("First words", mark: nil)], diff: gap), ["First words", "Diff", "Given a paid order", "added: Then a receipt"])
    }

    // spec: spec-map-apps/map/marks-and-words [unit]
    func test_aRowReadsItsTitleThenItsWordThenItsState() async throws {
        let words = [
            ("+", "new", "nueva"), ("~", "3 new, 1 changed, 1 removed", "3 nuevos, 1 cambiado, 1 eliminado"),
            ("~", "renamed; inside: 1 moved", "renombrada; dentro: 1 movido"), ("−", "removed", "eliminada"), ("·", "unchanged", "sin cambios"),
        ]
        for (symbol, english, spanish) in words {
            for word in [english, spanish] {
                let mark = MapMark(change: .changed, symbol: symbol, word: word)
                let plain = try await reader.read { MapRowView(title: "Refunds", mark: mark) }
                XCTAssertEqual(plain, ["Refunds, \(word)"])
                let delivered = try await reader.read { MapRowView(title: "Refunds", mark: mark, state: SheetLine(icon: .check, tone: .success, text: "passed")) }
                XCTAssertEqual(delivered, ["Refunds, \(word), passed"])
            }
        }
    }

    // spec: spec-map-apps/map/before-and-now [unit]
    func test_aChangedScenarioReadsWhatItSaidBeforeAndWhatItSaysNow() async throws {
        for (language, spanish) in languages {
            let said = try await node(SpecMapMac.full, SpecMapMac(spanish: spanish), language)
            assertSays(said, spanish
                ? ["Partiendo de", "a paid order of 30 EUR", "Cuando", "the order is refunded", "Entonces", "Antes, the customer receives 30 EUR", "Ahora, the customer receives 30 EUR and a receipt"]
                : ["Given", "a paid order of 30 EUR", "When", "the order is refunded", "Then", "Before, the customer receives 30 EUR", "Now, the customer receives 30 EUR and a receipt"])
            XCTAssertEqual(said.filter { $0.contains("a paid order of 30 EUR") }.count, 1, "what did not change is said once")
            XCTAssertEqual(said.filter { $0.contains(spanish ? "cambiado" : "changed") }.count, 1, "only the node carries a mark, no step")
        }
    }

    // spec: spec-map-apps/map/node-content [unit]
    func test_aNodeReadsEveryBlockTheDaemonSent() async throws {
        let part = try await node(SpecMapMac.part, SpecMapMac(illustrated: true))
        assertSays(part, ["A refund never exceeds what is left", "Given", "Examples", "paid", "refunded", "30", "10", "20", "20", "5", "1", "Diagram “refund-flow.mmd”", "Mockup “refund-sheet.png”"])
        assertNeverSays(part, ["flowchart", "-->"])
        assertSays(part, ["Code"])
        assertSays(try await node("scenario:billing/partial-refunds/part", SpecMapMac(spanish: true, illustrated: true), .spanish), ["Código"])

        let table = [["item", "price"], ["Lamp", "30"], ["Chair", "12"], ["Table", "45"]]
        let step = try await blocks([.steps([MapLane(kind: .given, label: "Given", steps: [MapStep(text: "a paid order of", table: table)])])])
        assertSays(step, ["Given", "a paid order of", "item", "price", "Lamp", "30", "Chair", "12", "Table", "45"])

        assertSays(try await node(SpecMapMac.decision, SpecMapMac()), ["An order never pays back more than it took.", "Partial refunds, new"])
        let file = try await node("file:specs/billing/receipts.feature", SpecMapMac())
        XCTAssertTrue(file.contains { $0.contains("-  Old words.\n+  New words.") }, "a changed file reads as its diff: \(file)")
        let texts = try await blocks([.text("**Now**\n\n````\nNew words.\n````", mark: nil), .text("**Before**\n\n````\nOld words.\n````", mark: nil)])
        assertSays(texts, ["Now", "New words.", "Before", "Old words."])
    }

    // spec: spec-map-apps/map/node-content [unit]
    func test_aWideTableMovesInsideItsBlock() throws {
        let columns = (1...12).map { "a column number \($0)" }
        try assertMovesInsideItsBlock(MapNode(id: "spec:a", kind: .spec, title: "A", blocks: [.table(label: "Examples", rows: [columns, columns])]))
    }

    // spec: spec-map-apps/map/spec-diff [unit]
    func test_aWideLineOfADiffMovesInsideItsBlock() throws {
        try assertMovesInsideItsBlock(try XCTUnwrap(SpecMapMac().map().specMap?.node(SpecMapMac.refunds)))
    }

    private func assertMovesInsideItsBlock(_ node: MapNode, line: UInt = #line) throws {
        let store = try SpecMapScreens.specs(SpecMapMac())
        let host = UIHostingController(rootView: SpecNodeContent(store: store, node: node) { _ in })
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 393, height: 852)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        func scrolls(_ view: UIView) -> [UIScrollView] { ((view as? UIScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrolls) }
        let block = try XCTUnwrap(scrolls(host.view).first { $0.contentSize.width > $0.bounds.width }, "nothing moves sideways", line: line)
        XCTAssertLessThanOrEqual(block.bounds.width, 393, "the rest of the node stays", line: line)
    }

    // spec: spec-map-apps/map/delivery-node [unit]
    func test_aScenarioOfADeliveryReadsItsStateItsReasonItsTestsAndItsFiles() async throws {
        let states: [(AlondraContract.Icon, String, String)] = [
            (.check, "passed", "pasado"), (.warning, "failed", "fallado"), (.history, "out of date", "caducado"), (.question, "not verified", "sin verificar"), (.notice, "manual", "manual"),
        ]
        for (icon, english, spanish) in states {
            for (word, tests, files) in [(english, "Tests", "Implemented in"), (spanish, "Tests", "Implementado en")] {
                let state = SheetLine(icon: icon, tone: .neutral, text: word)
                let node = MapNode(id: "scenario:a", kind: .scenario, title: "Two refunds at the same time", state: state, blocks: [
                    .notice(text: "the code changed since it was checked", tone: .info, link: nil),
                    .facts([MapFact(label: tests, value: "tests/refund_test.rs"), MapFact(label: files, value: "src/billing/refund.rs")]),
                ])
                let store = try SpecMapScreens.specs(SpecMapMac(.delivery))
                let said = try await reader.read { SpecNodeContent(store: store, node: node) { _ in } }
                assertSays(said, ["Two refunds at the same time", word, "the code changed since it was checked", "\(tests), tests/refund_test.rs", "\(files), src/billing/refund.rs"])
                let row = try await reader.read { MapRowView(node: node) }
                XCTAssertEqual(row, ["Two refunds at the same time, \(word)"])
            }
        }
    }

    // spec: spec-map-apps/map/unknown-block [unit]
    func test_aBlockTheAppDoesNotKnowAsksToUpdateIt() async throws {
        for (language, words) in [(SnapshotLanguage.english, "Update Alondra to see this"), (.spanish, "Actualiza Alondra para ver esto")] {
            assertSays(try await blocks([.text("First words", mark: nil), .unsupported, .text("Last words", mark: nil)], language), ["First words", words, "Last words"])
        }
    }

    // spec: spec-map-apps/map/moving-asks-nothing [unit]
    func test_eachMockupIsFetchedOnceHoweverManyTimesItsNodeIsOpened() async throws {
        let fetched = Fetched()
        let files = StoredFiles { fetched.add($0.fetch); return SpecSheetFixtures.mockupPNG }
        let mac = try SpecMapMac(illustrated: true)
        for _ in 0..<2 {
            for id in ["scenario:billing/partial-refunds/part", SpecMapMac.atOnce] {
                let screen = try SpecMapScreens.node(id, mac, files: files)
                _ = try await reader.read { NavigationStack { screen } }
            }
        }
        XCTAssertEqual(fetched.all.count, 2, "\(fetched.all)")
        XCTAssertEqual(Set(fetched.all).count, 2)
        XCTAssertEqual(mac.loads, 0)
        XCTAssertEqual(mac.sent, [])
    }

    // spec: spec-map-apps/map/actions-of-a-node [unit]
    func test_aNodeHasAMenuOnlyWhileItOffersSomething() async throws {
        let open = try SpecMapMac(), approved = try SpecMapMac()
        approved.close()
        assertSays(try await node(SpecMapMac.full, open), ["More actions"])
        assertNeverSays(try await node(SpecMapMac.full, approved), ["More actions"])
    }

    // spec: spec-map-apps/change-requests/request-from-a-node [unit]
    func test_aRequestReadsInTheBarOnItsRowAndOnItsNode() async throws {
        let request = SpecMapMac.Request(id: "c1", element: SpecMapMac.atOnce, title: "Two refunds at the same time", text: "Also cover a refund cancelled halfway")
        for (language, spanish) in languages {
            let own = try await node(SpecMapMac.atOnce, SpecMapMac(spanish: spanish, requests: [request]), language)
            assertSays(own, spanish
                ? ["Tu petición", "Also cover a refund cancelled halfway", "Editar la petición", "Quitar la petición"]
                : ["Your request", "Also cover a refund cancelled halfway", "Edit the request", "Remove the request"])
            assertSays(own, [spanish ? "1 cambio pedido · Revisar y enviar" : "1 change requested · Review and send"])
            let above = try await node(SpecMapMac.partial, SpecMapMac(spanish: spanish, requests: [request]), language)
            assertSays(above, [spanish ? "Two refunds at the same time, nuevo, Cambio pedido" : "Two refunds at the same time, new, Change requested"])
        }
    }

    // spec: spec-map-apps/change-requests/bar-counts [unit]
    func test_theBarCountsTheRequestsOnEveryScreen() async throws {
        for (language, spanish) in languages {
            let bar = spanish ? "3 cambios pedidos · Revisar y enviar" : "3 changes requested · Review and send"
            let mac = try SpecMapMac(spanish: spanish, requests: SpecMapMac.three)
            assertSays(try await card(mac, language), [bar])
            assertSays(try await summary(mac, language), [bar])
            assertSays(try await node(SpecMapMac.full, mac, language), [bar])
        }
        assertNeverSays(try await card(SpecMapMac()), ["Review and send"])
    }

    // spec: spec-map-apps/change-requests/map-not-read [unit]
    // spec: spec-map-apps/change-requests/no-key-on-the-iphone [unit]
    func test_aCardWhoseMapIsNotReadReadsTheLineOfTheDaemonAndItsAction() async throws {
        let mac = try SpecMapMac(spanish: true, requests: Array(SpecMapMac.three.prefix(2)))
        mac.hideMap(true)
        let unread = try await card(mac, .spanish)
        assertNeverSays(unread, ["s los envía"])
        assertSays(unread, ["2 cambios pedidos sin enviar", "Enviar los cambios pedidos"])
        assertNeverSays(unread, ["Revisar y enviar"])

        mac.hideMap(false)
        let read = try await card(mac, .spanish)
        assertSays(read, ["2 cambios pedidos · Revisar y enviar"])
        XCTAssertFalse(read.contains("2 cambios pedidos sin enviar"), "the bar takes the place of the line: \(read)")
        assertNeverSays(read, ["Enviar los cambios pedidos"])
    }

    // spec: spec-map-apps/change-requests/review-list [unit]
    // spec: spec-map-apps/change-requests/element-gone [unit]
    func test_theListReadsWhatEachRequestIsAbout() async throws {
        let gone = SpecMapMac.Request(id: "c4", element: SpecMapMac.atOnce, title: "Two refunds at the same time", text: "Cover this one again")
        for (language, spanish) in languages {
            let mac = try SpecMapMac(spanish: spanish, requests: SpecMapMac.three + [gone])
            mac.drop(SpecMapMac.atOnce)
            let store = try SpecMapScreens.specs(mac)
            let said = try await reader.read(language: language) { ChangeRequestsList(store: store) }
            assertSays(said, [spanish ? "En el plan" : "In the plan", SpecMapMac.passage, "Split this point in two"])
            assertSays(said, ["Two refunds at the same time", spanish ? "su elemento ya no está" : "its element is gone", "Cover this one again"])
            assertSays(said, ["billing › Partial refunds", "Say who can ask for one"])
            assertSays(said, [spanish ? "Decisiones › A refund never exceeds what is left" : "Decisions › A refund never exceeds what is left", "Name the fees too"])
            XCTAssertEqual(said.filter { $0 == (spanish ? "Quitar la petición" : "Remove the request") }.count, 4)
            assertSays(said, [spanish ? "Enviar los cambios pedidos" : "Send the requested changes"])
        }
    }

    // spec: spec-map-apps/change-requests/answered-card [unit]
    func test_anAnsweredCardOffersNoRequest() async throws {
        let mac = try SpecMapMac()
        mac.close()
        for said in [try await card(mac), try await summary(mac)] { assertNeverSays(said, ["Review and send", "Request a change", "request a change"]) }
    }
}

private final class Fetched: @unchecked Sendable {
    private let lock = NSLock()
    private var names: [String] = []
    var all: [String] { lock.withLock { names } }
    func add(_ name: String) { lock.withLock { names.append(name) } }
}
