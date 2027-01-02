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
import AlondraiOSDesk
import AlondraiOSUI
import AlondraMermaid
import ComposableArchitecture
import SwiftUI
import UIKit
import XCTest

/// The screens every client draws from the same invented world, as the iPhone reads them.
/// `MacClientScreensTests` and the terminal's own tests ask the same of theirs.
@MainActor
final class ClientScreensTests: XCTestCase {
    private var reader: ScreenReader!

    override func setUp() async throws {
        RelativeClock.now = { Fixtures.clientScreensDate }
        reader = try ScreenReader()
    }

    override func tearDown() async throws { reader?.stop() }

    private struct Shown {
        var said: [String]
        var buttons: [String]
    }

    /// What the screen reads and the buttons it has, once every text on it is known to be whole.
    private func show<Content: View>(
        _ code: String, file: StaticString = #filePath, line: UInt = #line, @ViewBuilder _ content: () -> Content
    ) async throws -> Shown {
        let texts = DrawnTexts()
        let window = try reader.open(language: language(code)) {
            NavigationStack { content() }.environment(\.referenceDate, Fixtures.clientScreensDate).watched(by: texts)
        }
        defer { window.isHidden = true }
        let said = try await reader.read(window)
        texts.assertWhole("in \(said)", file: file, line: line)
        let buttons = ScreenReader.elements(in: window).filter { $0.accessibilityTraits.contains(.button) }.map(ScreenReader.spoken)
        return Shown(said: said, buttons: buttons)
    }

    private func language(_ code: String) -> SnapshotLanguage { code == "es" ? .spanish : .english }

    private func served(_ screen: ClientScreenTexts.Screen) throws -> ViewDocument { try Fixtures.clientScreen("ios", screen.name, screen.code) }

    private func settings(_ key: ViewKey, _ document: ViewDocument) -> StoreOf<ServerSettingsFeature> {
        var state = ServerSettingsFeature.State(key: key)
        state.document = document
        return Store(initialState: state) { ServerSettingsFeature() }
    }

    private func tasks(_ document: ViewDocument, pages: [String: ViewDocument] = [:]) -> StoreOf<TasksFeature> {
        var state = TasksFeature.State()
        state.screen = .showing(document, key: .tasks)
        return Store(initialState: state) { TasksFeature() } withDependencies: {
            $0.viewsClient.observe = ViewsClient.serving(document)
            $0.viewsClient.load = { key, _ in .document(pages[key.rawValue] ?? document) }
            $0.uuid = .incrementing
        }
    }

    private func task(_ document: ViewDocument, opened: LockIsolated<[String]> = LockIsolated([])) -> StoreOf<TaskDetailFeature> {
        let key = ViewKey(rawValue: document.key)
        var state = TaskDetailFeature.State(key: key)
        state.screen = .showing(document, key: key)
        return Store(initialState: state) {
            TaskDetailFeature()
            Reduce<TaskDetailFeature.State, TaskDetailFeature.Action> { _, action in
                if case .delegate(.open(let key)) = action { opened.withValue { $0.append(key.rawValue) } }
                return .none
            }
        } withDependencies: {
            $0.viewsClient.observe = ViewsClient.serving(document)
        }
    }

    /// The screen the app opens for the key of the document, once it has read it.
    private func pushed(_ document: ViewDocument) throws -> some View {
        guard case .legacy(var screen)? = DetailRoute.State(key: ViewKey(rawValue: document.key), owner: "test") else {
            XCTFail("another screen opens for \(document.key)")
            throw CancellationError()
        }
        screen.document = document
        let store = Store(initialState: DetailRoute.State.legacy(screen)) { EmptyReducer<DetailRoute.State, DetailRoute.Action>() }
        return RouteView(route: store) { _ in }
    }

    // spec: settings-screen/programs/looks-right-everywhere
    func test_programs() async throws {
        for screen in ClientScreenTexts.programs {
            let document = try served(screen)
            let shown = try await show(screen.code) { ProgramsScreen(store: settings(.programs, document)) }
            assertReads(shown.said, screen.reads)
            XCTAssertEqual(shown.buttons, screen.buttons, "\(screen.name) (\(screen.code))")
            guard screen.code == "en" else { continue }
            assertScreen([.light], inWindow: true, testName: "test_\(screen.name.replacingOccurrences(of: " ", with: "_"))") {
                ScreenFrame(height: 900) { ProgramsScreen(store: settings(.programs, document)) }
            }
        }
        for screen in ClientScreenTexts.programsLine {
            let document = try served(screen)
            let said = try await reader.read(language: language(screen.code)) { NavigationStack { TasksView(store: tasks(document)) } }
            XCTAssertEqual(said.count { row in screen.reads.allSatisfy(row.contains) }, 1, "the row of the settings with its line: \(said)")
        }
    }

    // spec: settings-screen/models-and-prices/looks-right-everywhere
    func test_modelPricesAndATaskWithItsEstimatedCost() async throws {
        for screen in ClientScreenTexts.modelPrices {
            let document = try served(screen)
            let shown = try await show(screen.code) { ModelPricesScreen(store: settings(.modelPrices, document)) }
            assertReads(shown.said, screen.reads)
            XCTAssertEqual(shown.buttons, screen.buttons, screen.code)
        }
        for screen in ClientScreenTexts.estimatedCost {
            let document = try served(screen)
            let said = try await reader.read(language: language(screen.code)) { NavigationStack { TaskDetailView(store: task(document)) } }
            assertReads(said, screen.reads)
        }
    }

    // spec: spec-summaries/card/reads-well
    func test_changeCard() async throws {
        for screen in ClientScreenTexts.changeCard(.cards) {
            let document = try served(screen)
            await drawDiagrams(of: document)
            let shown = try await show(screen.code) { CardDetailView(store: ScreenStores.cardDetail(document)) }
            assertReads(shown.said, screen.reads)
            assertNeverSays(shown.said, ClientScreenTexts.rawMarkdown)
            guard screen.code == "en" else { continue }
            assertScreen([.light], inWindow: true) {
                ScreenFrame(height: 1500, referenceDate: Fixtures.clientScreensDate) { CardDetailView(store: ScreenStores.cardDetail(document)) }
            }
        }
    }

    // spec: spec-summaries/captures/reads-well
    func test_summaries() async throws {
        let documents = try Fixtures.summaries("ios")
        let expected = ClientScreenTexts.summaries(.cards)
        XCTAssertEqual(documents.map(\.name), expected.map(\.name))
        for ((name, document), (_, reads)) in zip(documents, expected) {
            await drawDiagrams(of: document)
            let said: [String]
            if document.key.hasPrefix("task_specs:") {
                let map = try XCTUnwrap(SpecMapFeature.State(document: document, client: .ios))
                said = try await show("es") { SpecMapScreen(store: Store(initialState: map) { SpecMapFeature() }) { _ in } }.said
            } else {
                let store = ScreenStores.cardDetail(document)
                store.send(.screen(.loaded(document)))
                said = try await show("es") { CardDetailView(store: store) }.said
            }
            assertReads(said, reads)
            assertNeverSays(said, ClientScreenTexts.rawMarkdown)
            assertOpens(said, with: reads[0], before: reads.dropFirst(), name)
        }
    }

    /// Nothing of the summary is read before the text that opens it.
    private func assertOpens(_ said: [String], with first: String, before rest: ArraySlice<String>, _ name: String, line: UInt = #line) {
        guard let opening = said.firstIndex(where: { $0.contains(first) }) else { return XCTFail("\(name) does not open with «\(first)»", line: line) }
        for text in rest { XCTAssertFalse(said[..<opening].contains { $0.contains(text) }, "\(name) says «\(text)» before «\(first)»", line: line) }
    }

    // spec: delivery-card/own-decisions/reads-well
    func test_ownDecisionsRightAfterTheSummary() async throws {
        for list in ClientScreenTexts.ownDecisions {
            let document = try Fixtures.clientScreen("ios", "own decisions", list.code)
            let said = try await show(list.code) { CardDetailView(store: ScreenStores.cardDetail(document)) }.said
            assertReads(said, list.reads)
            let title = try XCTUnwrap(said.firstIndex { $0.caseInsensitiveCompare(list.reads[0]) == .orderedSame }, "no title of its own: \(said)")
            XCTAssertTrue(title > 0 && said[title - 1].contains(list.summary), "the summary is not right over the list: \(said)")
            XCTAssertTrue(said[title + 1].contains(list.reads[1]), "the list does not open with who says it: \(said)")
            XCTAssertEqual(said.joined(separator: "\n").components(separatedBy: list.departs).count - 1, 1, "only one departs: \(said)")
            guard list.code == "en" else { continue }
            assertScreen([.light], inWindow: true) {
                ScreenFrame(height: 1100, referenceDate: Fixtures.clientScreensDate) { CardDetailView(store: ScreenStores.cardDetail(document)) }
            }
        }
    }

    // spec: task-specs-screen/from-task-detail/every-client-shows-it
    func test_theDetailOfATaskOpensItsSpecs() async throws {
        for (code, button, lanes) in [("en", "See the specs", ["Given", "When", "Then"]), ("es", "Ver las specs", ["Partiendo de", "Cuando", "Entonces"])] {
            let opened = LockIsolated<[String]>([])
            let store = task(try Fixtures.clientScreen("ios", "task with specs", code), opened: opened)
            let window = try reader.open(language: language(code)) { NavigationStack { TaskDetailView(store: store) } }
            defer { window.isHidden = true }
            _ = try await reader.read(window)
            _ = try await reader.press(button, in: window)
            let specs = try Fixtures.clientScreen("ios", "specs of the task", code)
            XCTAssertEqual(opened.value, [specs.key])

            let screen = try pushed(specs)
            let said = try await show(code) { screen }.said
            assertReads(said, ClientScreenTexts.specs)
            assertShows(said, lanes, code)
            assertNeverSays(said, ClientScreenTexts.gherkin)
        }
    }

    // spec: task-lists/finished-sections/clients-show-both-groups
    func test_deliveredAndCancelled() async throws {
        for groups in ClientScreenTexts.endedGroups {
            let delivered = try Fixtures.clientScreen("ios", "delivered", groups.code)
            let store = tasks(try served(groups), pages: [delivered.key: delivered])
            let window = try reader.open(language: language(groups.code)) {
                NavigationStack { TasksView(store: store) }.environment(\.referenceDate, Fixtures.clientScreensDate)
            }
            defer { window.isHidden = true }
            let folded = try await reader.read(window)
            assertReads(folded, groups.reads)
            assertNeverSays(folded, ClientScreenTexts.ended)

            let heading = ScreenReader.elements(in: window).first { $0.accessibilityLabel?.caseInsensitiveCompare(groups.reads[0]) == .orderedSame }
            XCTAssertEqual(heading?.accessibilityActivate(), true, "«\(groups.reads[0])» cannot be opened: \(folded)")
            let said = try await reader.read(window)
            let rows = try zip(ClientScreenTexts.ended, ClientScreenTexts.endedAt).flatMap { title, ended -> [String] in
                [title, RelativeTime.phrase(for: try Date(ended, strategy: .iso8601), relativeTo: Fixtures.clientScreensDate, locale: language(groups.code).locale)]
            }
            assertReads(said, [groups.reads[0]] + rows + [groups.reads[1]])
        }
    }

    // spec: delivery-card/scenario-state/folded-header-in-every-client
    func test_aDeliveryOpensWithItsSummaryAndFoldsTheScenariosOfItsSpecs() async throws {
        for delivery in ClientScreenTexts.deliveries {
            let card = try Fixtures.clientScreen("ios", "delivery", delivery.code)
            await drawDiagrams(of: card)
            assertReads(try await show(delivery.code) { CardDetailView(store: ScreenStores.cardDetail(card)) }.said, delivery.reads)

            let spec = try Fixtures.clientScreen("ios", "delivered spec", delivery.code)
            let screen = try pushed(spec)
            assertFolded(try await show(delivery.code) { screen }.said, spec, delivery.states)
            let window = try reader.open(height: ScreenReader.tallestDrawn, language: language(delivery.code)) { NavigationStack { screen } }
            defer { window.isHidden = true }
            _ = try await reader.read(window)
            let picture = try reader.picture(of: window)
            for state in delivery.states.keys {
                XCTAssertGreaterThan(try picture.vivid(within: reader.element(state, in: window).accessibilityFrame, over: 40), 10, "«\(state)» has no colour")
            }
        }
    }

    // spec: delivery-card/stack-cards/stack-cards-in-every-client
    func test_theCardsOfAStackComeInItsOrder() throws {
        let store = Store(initialState: TriageFeature.State()) { TriageFeature() } withDependencies: {
            $0.viewsClient.observe = { _ in AsyncThrowingStream { _ in } }
        }
        store.send(.screen(.loaded(try Fixtures.clientScreen("ios", "stack", "es"))))
        let cards = try ClientScreenTexts.stack.map { try Fixtures.document($0.name).key.replacingOccurrences(of: "card:", with: "") }
        XCTAssertEqual(store.orderedIDs.filter(cards.contains), cards)
    }

    // spec: diagram-marks/apps/captures
    func test_marksOfADiagram() async throws {
        let layout = try await marksLayout()
        assertMarks(layout)
        let window = try reader.open(width: 700, height: 500) { MermaidBlockView(source: ClientScreenTexts.marks).padding(16) }
        defer { window.isHidden = true }
        let said = try await reader.read(window)
        assertNeverSays(said, ClientScreenTexts.rawMarkdown)
        let diagram = try XCTUnwrap(ScreenReader.elements(in: window).first { $0.accessibilityLabel?.hasPrefix(ClientScreenTexts.drawnDiagram) == true }, "it is not drawn: \(said)")
        try assertMarkColours(layout, in: reader.picture(of: window), at: diagram.accessibilityFrame)
        assertScreen([.light]) { MermaidBlockView(source: ClientScreenTexts.marks).padding(16).frame(width: 393).background(Palette.night) }
    }
}
