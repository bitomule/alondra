// implements: settings-screen
// implements: delivery-card
// implements: diagram-marks
// implements: spec-summaries
// implements: task-lists
// implements: task-specs-screen
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraFeed
import AlondraMacWorkspace
import AlondraMermaid
import AppKit
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import XCTest

/// The screens every client draws from the same invented world, as the Mac reads them.
/// `ClientScreensTests` and the terminal's own tests ask the same of theirs.
@MainActor
final class MacClientScreensTests: XCTestCase {
    private static let card = CGSize(width: 900, height: 1500)

    override func setUp() async throws {
        _ = NSApplication.shared
        RelativeClock.now = { Fixtures.clientScreensDate }
    }

    private func served(_ screen: ClientScreenTexts.Screen) throws -> ViewDocument { try Fixtures.clientScreen("mac", screen.name, screen.code) }

    private func settings(_ key: ViewKey, _ document: ViewDocument) -> StoreOf<ServerSettingsFeature> {
        var state = ServerSettingsFeature.State(key: key, client: .mac)
        state.document = document
        return Store(initialState: state) { ServerSettingsFeature() }
    }

    /// The detail with the document open; what it opens next is served from `others`.
    private func detail(_ document: ViewDocument, others: [ViewDocument] = []) -> StoreOf<MacPresentationFeature> {
        var state = MacPresentationFeature.State()
        state.selection = .viewKey(document.key)
        state.selectedViewKey = document.key
        let served = Dictionary(uniqueKeysWithValues: ([document] + others).map { ($0.key, $0) })
        let store = Store(initialState: state) { MacPresentationFeature() } withDependencies: {
            $0.viewsClient.load = { key, _ in .document(served[key.rawValue] ?? document) }
            $0.viewsClient.observe = { _ in AsyncThrowingStream { _ in } }
            $0.viewsClient.openScreen = { _, _ in }
            $0.viewsClient.closeScreen = { _ in }
            $0.defaultInMemoryStorage = InMemoryStorage()
            $0.continuousClock = TestClock()
        }
        store.send(.viewLoaded(document.key, .document(document)))
        return store
    }

    private func sidebar(_ document: ViewDocument) -> StoreOf<MacPresentationFeature> {
        var state = MacPresentationFeature.State()
        state.sidebarDocument = document
        return Store(initialState: state) { MacPresentationFeature() }
    }

    private func capture<Content: View>(_ size: CGSize, testName: String = #function, line: UInt = #line, @ViewBuilder _ content: () -> Content) {
        let hosting = NSHostingView(rootView: content().background(Color(nsColor: .windowBackgroundColor)))
        let window = snapshotWindow(size: size)
        defer { window.close() }
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        XCTAssertTrue(settle(hosting), "the window never stopped changing", line: line)
        window.makeFirstResponder(nil)
        alignSnapshotViewportToTop(hosting)
        assertAppSnapshot(of: hosting as NSView, as: .image(perceptualPrecision: 0.98, size: size), named: "light", testName: testName, line: line)
    }

    private func waitUntil(_ what: String, line: UInt = #line, _ condition: () -> Bool) async throws {
        for _ in 0..<200 where !condition() { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertTrue(condition(), what, line: line)
    }

    /// The settings with every text whole and exactly these buttons.
    private func assertSettings<Content: View>(_ screen: ClientScreenTexts.Screen, _ size: CGSize, line: UInt = #line, @ViewBuilder _ content: () -> Content) throws {
        assertReads(try read(size, spanish: screen.code == "es", whole: true, line: line, content), screen.reads, line: line)
        let window = readingWindow(size, spanish: screen.code == "es", content)
        defer { window.close() }
        XCTAssertEqual(buttons(in: try XCTUnwrap(window.contentView), line: line).map(\.words), screen.buttons, "\(screen.name) (\(screen.code))", line: line)
    }

    // spec: settings-screen/programs/looks-right-everywhere
    func test_programs() throws {
        let size = CGSize(width: 640, height: 900)
        for screen in ClientScreenTexts.programs {
            let document = try served(screen)
            try assertSettings(screen, size) { ProgramsScreen(store: settings(.programs, document)) }
            guard screen.code == "en" else { continue }
            capture(size, testName: "test_\(screen.name.replacingOccurrences(of: " ", with: "_"))") { ProgramsScreen(store: settings(.programs, document)) }
        }
        for screen in ClientScreenTexts.programsLine {
            let store = sidebar(try served(screen))
            let said = try read(CGSize(width: 320, height: 880), spanish: screen.code == "es") { MacServiceSidebar(presentation: store) }
            XCTAssertEqual(said.count { row in screen.reads.allSatisfy(row.contains) }, 1, "the row of the settings with its line: \(said)")
        }
    }

    // spec: settings-screen/models-and-prices/looks-right-everywhere
    func test_modelPricesAndATaskWithItsEstimatedCost() throws {
        for screen in ClientScreenTexts.modelPrices {
            let document = try served(screen)
            try assertSettings(screen, CGSize(width: 640, height: 1400)) { ModelPricesScreen(store: settings(.modelPrices, document)) }
        }
        for screen in ClientScreenTexts.estimatedCost {
            let store = detail(try served(screen))
            assertReads(try read(Self.card, spanish: screen.code == "es") { MacServiceDetail(presentation: store) }, screen.reads)
            if screen.code == "en" { capture(Self.card, testName: "test_estimated_cost") { MacServiceDetail(presentation: store) } }
        }
    }

    // spec: spec-summaries/card/reads-well
    func test_changeCard() async throws {
        for screen in ClientScreenTexts.changeCard(.columns) {
            let document = try served(screen)
            await drawDiagrams(of: document)
            let store = detail(document)
            let said = try read(Self.card, spanish: screen.code == "es", whole: true) { MacServiceDetail(presentation: store) }
            assertReads(said, screen.reads)
            assertNeverSays(said, ClientScreenTexts.rawMarkdown)
            if screen.code == "en" { capture(Self.card) { MacServiceDetail(presentation: store) } }
        }
    }

    // spec: spec-summaries/captures/reads-well
    func test_summaries() async throws {
        let documents = try Fixtures.summaries("mac")
        let expected = ClientScreenTexts.summaries(.columns)
        XCTAssertEqual(documents.map(\.name), expected.map(\.name))
        for ((name, document), (_, reads)) in zip(documents, expected) {
            await drawDiagrams(of: document)
            let store = detail(document)
            let said = try read(CGSize(width: 1100, height: 1400), spanish: true, whole: true) { MacServiceDetail(presentation: store) }
            assertReads(said, reads)
            assertNeverSays(said, ClientScreenTexts.rawMarkdown)
            let opening = try XCTUnwrap(said.firstIndex { $0.contains(reads[0]) }, name)
            for text in reads.dropFirst() {
                XCTAssertFalse(said[..<opening].contains { $0.contains(text) }, "\(name) says «\(text)» before «\(reads[0])»")
            }
        }
    }

    // spec: delivery-card/own-decisions/reads-well
    func test_ownDecisionsRightAfterTheSummary() throws {
        for list in ClientScreenTexts.ownDecisions {
            let store = detail(try Fixtures.clientScreen("mac", "own decisions", list.code))
            let size = CGSize(width: 900, height: 1100)
            let said = try read(size, spanish: list.code == "es", whole: true) { MacServiceDetail(presentation: store) }
            assertReads(said, list.reads)
            let title = try XCTUnwrap(said.firstIndex { $0.caseInsensitiveCompare(list.reads[0]) == .orderedSame }, "no title of its own: \(said)")
            XCTAssertTrue(title > 0 && said[title - 1].contains(list.summary), "the summary is not right over the list: \(said)")
            XCTAssertTrue(said[title + 1].contains(list.reads[1]), "the list does not open with who says it: \(said)")
            XCTAssertEqual(said.joined(separator: "\n").components(separatedBy: list.departs).count - 1, 1, "only one departs: \(said)")
            if list.code == "en" { capture(size) { MacServiceDetail(presentation: store) } }
        }
    }

    // spec: task-specs-screen/from-task-detail/every-client-shows-it
    func test_theDetailOfATaskOpensItsSpecs() async throws {
        for (code, button, lanes) in [("en", "See the specs", ["Given", "When", "Then"]), ("es", "Ver las specs", ["Partiendo de", "Cuando", "Entonces"])] {
            let specs = try Fixtures.clientScreen("mac", "specs of the task", code)
            let store = detail(try Fixtures.clientScreen("mac", "task with specs", code), others: [specs])
            let window = readingWindow(Self.card, spanish: code == "es") { MacServiceDetail(presentation: store) }
            defer { window.close() }
            try pressButton(button, in: try XCTUnwrap(window.contentView))
            try await waitUntil("the specs never open") { store.detailDocument?.key == specs.key }
            let said = try read(CGSize(width: 900, height: 2400), spanish: code == "es", whole: true) { MacServiceDetail(presentation: store) }
            assertReads(said, ClientScreenTexts.specs)
            assertShows(said, lanes, code)
            assertNeverSays(said, ClientScreenTexts.gherkin)
        }
    }

    // spec: task-lists/finished-sections/clients-show-both-groups
    func test_deliveredAndCancelled() async throws {
        for groups in ClientScreenTexts.endedGroups {
            let locale = Locale(identifier: groups.code == "es" ? "es_ES" : "en_US")
            let store = detail(try served(groups), others: [try Fixtures.clientScreen("mac", "delivered", groups.code)])
            let window = readingWindow(CGSize(width: 900, height: 900), spanish: groups.code == "es") { MacServiceDetail(presentation: store) }
            defer { window.close() }
            let view = try XCTUnwrap(window.contentView)
            let folded = said(view)
            assertReads(folded, groups.reads)
            assertNeverSays(folded, ClientScreenTexts.ended)

            unfold(groups.reads[0], in: view)
            try await waitUntil("the delivered ones never arrive") { store.sectionPages["finished"] != nil }
            let rows = zip(ClientScreenTexts.ended, ClientScreenTexts.endedAt).flatMap { title, ended -> [String] in [title, ViewsDate.display(ended, locale: locale)] }
            assertReads(said(view), [groups.reads[0]] + rows + [groups.reads[1]])
        }
    }

    // spec: delivery-card/scenario-state/folded-header-in-every-client
    func test_aDeliveryOpensWithItsSummaryAndFoldsTheScenariosOfItsSpecs() async throws {
        for delivery in ClientScreenTexts.deliveries {
            let isSpanish = delivery.code == "es"
            let card = try Fixtures.clientScreen("mac", "delivery", delivery.code)
            await drawDiagrams(of: card)
            let opened = detail(card)
            assertReads(try read(Self.card, spanish: isSpanish, whole: true) { MacServiceDetail(presentation: opened) }, delivery.reads)

            let spec = try Fixtures.clientScreen("mac", "delivered spec", delivery.code)
            let store = detail(spec), size = CGSize(width: 900, height: 3400)
            assertFolded(try read(size, spanish: isSpanish, whole: true) { MacServiceDetail(presentation: store) }, spec, delivery.states)
            let window = readingWindow(size, spanish: isSpanish) { MacServiceDetail(presentation: store) }
            defer { window.close() }
            let view = try XCTUnwrap(window.contentView), drawing = try picture(of: view)
            for state in delivery.states.keys {
                XCTAssertGreaterThan(try drawing.vivid(within: drawnFrame(state, in: view), over: 40), 10, "«\(state)» has no colour")
            }
        }
    }

    // spec: delivery-card/stack-cards/stack-cards-in-every-client
    func test_theCardsOfAStackComeInItsOrder() throws {
        let store = sidebar(try Fixtures.clientScreen("mac", "stack", "es"))
        let window = readingWindow(CGSize(width: 320, height: 880), spanish: true) { MacServiceSidebar(presentation: store) }
        defer { window.close() }
        assertSays(saidInLists(of: try XCTUnwrap(window.contentView)), ClientScreenTexts.stack.map { $0.reads[0] })
    }

    // spec: diagram-marks/apps/captures
    func test_marksOfADiagram() async throws {
        let layout = try await marksLayout()
        assertMarks(layout)
        let size = CGSize(width: 700, height: 400)
        let window = readingWindow(size) { MermaidBlockView(source: ClientScreenTexts.marks).padding(16) }
        defer { window.close() }
        let view = try XCTUnwrap(window.contentView)
        let words = said(view)
        assertNeverSays(words, ClientScreenTexts.rawMarkdown)
        let label = "\(ClientScreenTexts.drawnDiagram), \(layout.nodes.count) steps"
        try assertMarkColours(layout, in: picture(of: view), at: drawnFrame(label, in: view))
        capture(size) { MermaidBlockView(source: ClientScreenTexts.marks).padding(16).frame(maxHeight: .infinity, alignment: .top) }
    }
}
