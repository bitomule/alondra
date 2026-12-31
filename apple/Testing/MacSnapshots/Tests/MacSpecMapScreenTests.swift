import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraMacWorkspace
import AppKit
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import XCTest

/// The specs of a task in the Mac window: what it says in both languages, what its keys do, and one
/// capture per screen, in English, light and the default text size.
@MainActor
final class MacSpecMapScreenTests: XCTestCase {
    private var window: NSWindow?

    override func setUp() async throws {
        _ = NSApplication.shared
        for url in SpecMapMac.mockups {
            if let attachment = URL(string: url).flatMap(StoredImage.attachment) { _ = try await Self.files.fetch(attachment) }
        }
        await draw(try SpecMapMac.diagrams())
    }

    private func draw(_ diagrams: Set<String>) async {
        for diagram in diagrams { _ = await MermaidRenderCache.shared.rendering(.init(source: diagram, size: 14)) }
    }

    override func tearDown() async throws { window?.close(); window = nil }

    private static let files = StoredFiles { _ in SpecSheetFixtures.mockupPNG }

    /// The card, with its map read behind it unless the Mac hides it.
    private func card(_ mac: SpecMapMac) throws -> StoreOf<MacPresentationFeature> {
        mac.nameKeys()
        let store = try open(XCTUnwrap(mac.card()), mac)
        if !mac.isMapHidden, store.specs != nil { store.send(.specs(.loaded(try mac.map()))) }
        return store
    }

    private func map(_ mac: SpecMapMac, node: String? = nil) throws -> StoreOf<MacPresentationFeature> {
        mac.nameKeys()
        let store = try open(mac.map(), mac)
        if let node { store.send(.specs(.nodeOpened(node))) }
        return store
    }

    private func open(_ document: ViewDocument, _ mac: SpecMapMac) throws -> StoreOf<MacPresentationFeature> {
        var state = MacPresentationFeature.State()
        state.selection = .viewKey(document.key)
        state.selectedViewKey = document.key
        let store = Store(initialState: state) { MacPresentationFeature() } withDependencies: {
            mac.serve(&$0)
            $0.defaultInMemoryStorage = InMemoryStorage()
            $0.continuousClock = TestClock()
            $0.uuid = UUIDGenerator { UUID() }
        }
        store.send(.viewLoaded(document.key, .document(document)))
        return store
    }

    private func specs(_ mac: SpecMapMac) throws -> StoreOf<SpecMapFeature> { try XCTUnwrap(map(mac).scope(state: \.specs, action: \.specs)) }

    /// Puts the view in a window of its own. Whoever reads it or types on it waits until it stops changing.
    private func show<Content: View>(_ size: CGSize, spanish: Bool = false, dark: Bool = false, files: StoredFiles = MacSpecMapScreenTests.files, @ViewBuilder _ content: () -> Content) -> NSView {
        window?.close()
        let hosting = NSHostingView(rootView: content()
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.locale, Locale(identifier: spanish ? "es_ES" : "en_US"))
            .environment(\.storedFiles, files))
        let window = snapshotWindow(size: size, styleMask: [.titled])
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        window.orderFrontRegardless()
        window.makeKey()
        self.window = window
        return hosting
    }

    private func detail(_ store: StoreOf<MacPresentationFeature>, _ size: CGSize = CGSize(width: 1200, height: 1000), spanish: Bool = false) -> NSView {
        show(size, spanish: spanish) { MacServiceDetail(presentation: store) }
    }

    /// What it says of every element, as an assistive client reads it. SwiftUI builds that tree only
    /// while the app thinks one is reading.
    private func said(_ view: NSView, line: UInt = #line) -> [String] {
        assistiveClient(reading: true)
        defer { assistiveClient(reading: false) }
        XCTAssertTrue(settle(view), "the window never stopped changing", line: line)
        func walk(_ element: AnyObject, _ depth: Int) -> [String] {
            guard depth < 80 else { return [] }
            let value: Any? = element.accessibilityValue?() ?? nil
            let own: [String] = [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil, value as? String].compactMap { $0 }.filter { !$0.isEmpty }
            let words = own.reduce(into: [String]()) { said, text in if !said.contains(text) { said.append(text) } }.joined(separator: ", ")
            let children = (element.accessibilityChildren?() ?? nil) ?? []
            return (words.isEmpty ? [] : [words]) + children.flatMap { walk($0 as AnyObject, depth + 1) }
        }
        let said = walk(view, 0)
        XCTAssertFalse(said.isEmpty, "nothing is said", line: line)
        return said
    }

    /// Presses the control labelled by `label`, as an assistive client does.
    private func unfold(_ label: String, in view: NSView, line: UInt = #line) {
        assistiveClient(reading: true)
        defer { assistiveClient(reading: false) }
        XCTAssertTrue(settle(view), "the window never stopped changing", line: line)
        func find(_ element: AnyObject, _ depth: Int) -> AnyObject? {
            let named: [String] = [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil].compactMap { $0 }
            if named.contains(where: { $0.hasPrefix(label) }), element.accessibilityPerformPress?() == true { return element }
            guard depth < 80 else { return nil }
            for child in (element.accessibilityChildren?() ?? nil) ?? [] {
                if let found = find(child as AnyObject, depth + 1) { return found }
            }
            return nil
        }
        XCTAssertNotNil(find(view, 0), "nothing to press is labelled «\(label)»", line: line)
        XCTAssertTrue(settle(view), "the window never stopped changing", line: line)
    }

    // spec: card-reading/plan-detail/nothing-is-said-twice
    // spec: card-reading/plan-detail/the-details-are-folded-under-their-own-headings
    func testAnOpenedPlanFoldsItsDetailsAndSaysEachThingOnce() throws {
        let store = try open(try Fixtures.document("card-plan-story-mac"), SpecMapMac())
        let view = detail(store)
        let folded = said(view)
        assertSays(folded, ["Measure it", "How", "Limits"])
        assertNeverSays(folded, ["With one walk of the text.", "Nothing else changes"])
        unfold("How", in: view)
        XCTAssertEqual(store.openSections, ["plan_detail_1"])
        assertSays(said(view), ["How", "With one walk of the text.", "Limits"])
        unfold("Limits", in: view)
        let whole = said(view).joined(separator: "\n")
        for said in ["Long code is shown shortened.", "Today it opens blank.", "Long means over 100 lines", "The card shows 30 lines",
                     "Shorten long code", "Measure it", "With one walk of the text.", "Nothing else changes", "What I chose without asking you", "What will be done"] {
            XCTAssertEqual(whole.lowercased().components(separatedBy: said.lowercased()).count - 1, 1, "«\(said)»: \(whole)")
        }
    }

    // spec: delivery-card/folded-parts/a-folded-part-opens-in-every-client
    func testAFoldedSpecsPartOpensWithItsRowsAndTheButtonToTheSpecs() throws {
        let store = try open(try Fixtures.document("card-delivery-folded-mac"), SpecMapMac())
        let view = detail(store)
        assertNeverSays(said(view), ["billing.refunds", "See the specs"])
        unfold("Specs · 26 validated", in: view)
        XCTAssertEqual(store.openSections, ["specs"])
        assertSays(said(view), ["Specs · 26 validated", "billing.partial", "billing.refunds", "See the specs"])
    }

    /// Presses the first button with those words, as an assistive client does.
    private func press(_ words: String, in view: NSView, line: UInt = #line) throws {
        assistiveClient(reading: true)
        defer { assistiveClient(reading: false) }
        XCTAssertTrue(settle(view), line: line)
        func find(_ element: AnyObject, _ depth: Int) -> AnyObject? {
            guard depth < 80 else { return nil }
            if element.accessibilityRole?() == .button, [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil].contains(words) { return element }
            let children = (element.accessibilityChildren?() ?? nil) ?? []
            return children.lazy.compactMap { find($0 as AnyObject, depth + 1) }.first
        }
        let button = try XCTUnwrap(find(view, 0), "there is no button «\(words)»", line: line)
        XCTAssertEqual(button.accessibilityPerformPress?(), true, line: line)
    }

    private func assistiveClient(reading: Bool) {
        _ = NSApp.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: reading as NSNumber, with: "AXEnhancedUserInterface")
    }

    private func assertSays(_ said: [String], _ expected: [String], line: UInt = #line) {
        var rest = said[...]
        for text in expected {
            guard let index = rest.firstIndex(where: { $0.contains(text) }) else { return XCTFail("does not say «\(text)» there: \(said)", line: line) }
            rest = rest[(index + 1)...]
        }
    }

    private func assertNeverSays(_ said: [String], _ unexpected: [String], line: UInt = #line) {
        for text in unexpected { XCTAssertFalse(said.contains { $0.contains(text) }, "says «\(text)»: \(said)", line: line) }
    }

    /// Presses the key as the keyboard sends it.
    private func press(_ key: Key, shift: Bool = false) throws {
        let window = try XCTUnwrap(window)
        let press = try XCTUnwrap(CGEvent(keyboardEventSource: nil, virtualKey: key.rawValue, keyDown: true))
        press.flags = shift ? .maskShift : []
        let event = try XCTUnwrap(NSEvent(cgEvent: press))
        if !window.performKeyEquivalent(with: event) { window.sendEvent(event) }
        if let view = window.contentView { _ = settle(view) }
    }

    private enum Key: CGKeyCode { case s = 1, c = 8, n = 45, left = 123, right, down, up }

    // spec: spec-map-apps/cards/plan-shows-its-summary
    func test_aPlanReadsTheSummaryOfItsSpecsThenItsTextAndNoMap() throws {
        for spanish in [false, true] {
            let text = said(detail(try card(SpecMapMac(spanish: spanish)), CGSize(width: 1200, height: 1400), spanish: spanish))
            assertSays(text, spanish
                ? ["Ver las specs", "Un cliente puede recuperar parte de un pedido", "Se rechaza", "Por qué", "Soporte devuelve esas partes a mano", "Point 1: refund part of an order", SpecMapMac.passage, "Specs y escenarios: 3 nuevos, 1 cambiado, 1 eliminado · Decisiones: 1 nueva"]
                : ["See the specs", "A customer can get part of an order back", "It is refused", "Why", "Support refunds those parts by hand", "Point 1: refund part of an order", SpecMapMac.passage, "Specs and scenarios: 3 new, 1 changed, 1 removed · Decisions: 1 new"])
            XCTAssertEqual(text.filter { $0 == (spanish ? "Ver las specs" : "See the specs") }.count, 1, "\(text)")
            assertNeverSays(text, ["billing", "Refund in full", "Receipts"])
        }
    }

    // spec: spec-map-apps/cards/other-cards-open-their-map
    func test_theOtherCardsReadTheirOwnTextAndNoMap() throws {
        for view in [SpecMapMac.View.delivery, .change, .decision] {
            let text = said(detail(try card(SpecMapMac(view)), CGSize(width: 1200, height: 1400)))
            assertSays(text, ["See the specs"])
            assertNeverSays(text, ["Refund in full", "Receipts", "Partial refunds, "])
        }
    }

    // spec: spec-map-apps/map/rest-of-the-project
    func test_theTreeEndsWithTheComponentsTheTaskDoesNotTouchAndTheirNotes() throws {
        let store = try map(SpecMapMac(), node: SpecMapMac.full)
        let closed = said(detail(store))
        assertSays(closed, ["Files", "Rest of the project"])
        assertNeverSays(closed, ["shipping"])
        store.send(.specs(.nodeToggled("rest")))
        store.send(.specs(.nodeToggled("component:shipping")))
        assertSays(said(detail(store)), ["Rest of the project", "shipping, unchanged, 2 specs", "Parcels, unchanged, 2 scenarios"])
    }

    // spec: spec-map-apps/map/spec-diff
    func test_aChangedSpecEndsWithItsDiffWhoseWideLineMovesInsideItsBlock() throws {
        for spanish in [false, true] {
            let text = said(detail(try map(SpecMapMac(spanish: spanish), node: SpecMapMac.refunds), spanish: spanish))
            assertSays(text, ["Diff", "Scenario: Refund in full", "\(spanish ? "eliminada" : "removed"):     Then the customer receives 30 EUR", "\(spanish ? "añadida" : "added"):     Then the customer receives 30 EUR and a receipt"])
        }
        assertNeverSays(said(detail(try map(SpecMapMac(), node: "spec:billing/receipts"))), ["Diff"])

        let store = try specs(SpecMapMac()), node = try XCTUnwrap(store.map.node(SpecMapMac.refunds))
        let view = show(CGSize(width: 480, height: 700)) { SpecNodeContent(store: store, node: node) { _ in } }
        XCTAssertTrue(settle(view))
        func scrolls(_ view: NSView) -> [NSScrollView] { ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrolls) }
        let block = try XCTUnwrap(scrolls(view).first { ($0.documentView?.frame.width ?? 0) > $0.contentSize.width }, "nothing moves sideways")
        XCTAssertLessThanOrEqual(block.frame.width, 480, "the rest of the node stays")
    }

    // spec: spec-map-apps/map/mac-sidebar
    func test_theTreeAndTheNodeAreSideBySideAndTheArrowsMoveThroughIt() throws {
        let store = try map(SpecMapMac(), node: SpecMapMac.full)
        assertSays(said(detail(store)), ["Summary", "Components", "billing", "Refunds", "Refund in full", "Decisions", "Files"])
        assertSays(said(detail(store)), ["billing › Refunds › Refund in full"])
        try press(.down)
        XCTAssertEqual(store.specs?.position.selected, "scenario:billing/refunds/in-part")
        try press(.up)
        try press(.up)
        XCTAssertEqual(store.specs?.position.selected, "spec:billing/refunds")
        try press(.left)
        assertNeverSays(said(try XCTUnwrap(window?.contentView)), ["Refund in part, removed, "])
        XCTAssertEqual(store.specs.map { $0.position.rows(in: $0.map).contains { $0.id == SpecMapMac.full } }, false)
        try press(.right)
        XCTAssertEqual(store.specs.map { $0.position.rows(in: $0.map).contains { $0.id == SpecMapMac.full } }, true)
    }

    // spec: spec-map-apps/map/before-and-now
    func test_aChangedScenarioReadsWhatItSaidBeforeAndWhatItSaysNow() throws {
        for spanish in [false, true] {
            assertSays(said(detail(try map(SpecMapMac(spanish: spanish), node: SpecMapMac.full), spanish: spanish)), spanish
                ? ["Partiendo de", "Cuando", "Entonces", "Antes, the customer receives 30 EUR", "Ahora, the customer receives 30 EUR and a receipt"]
                : ["Given", "When", "Then", "Before, the customer receives 30 EUR", "Now, the customer receives 30 EUR and a receipt"])
        }
    }

    private static let mermaid = ["flowchart", "-->", "Code", "Código", "Show code", "Copy code"]

    // spec: spec-map-apps/diagrams/a-diagram-drawn-from-the-specs-says-where-it-comes-from
    func test_aGeneratedDiagramReadsWhereItComesFromUnderItsTitle() throws {
        for spanish in [false, true] {
            let text = said(detail(try map(SpecMapMac(spanish: spanish), node: "component:billing"), spanish: spanish))
            assertSays(text, spanish ? ["Lista", "Specs de «billing»", "Generado de las specs"] : ["List", "Specs of “billing”", "Generated from the specs"])
            let title = try XCTUnwrap(text.lastIndex(of: spanish ? "Specs de «billing»" : "Specs of “billing”"), "\(text)")
            XCTAssertEqual(text[title + 1], spanish ? "Generado de las specs" : "Generated from the specs")
        }
    }

    // spec: spec-map-apps/diagrams/one-button-changes-between-the-drawing-and-the-list
    func test_theButtonOfAGeneratedDiagramChangesBetweenItsDrawingAndItsList() throws {
        let view = detail(try map(SpecMapMac(), node: "component:billing"))
        let drawn = said(view)
        assertNeverSays(drawn, Self.mermaid)
        XCTAssertFalse(drawn.contains("+ Part of an order · new"), "\(drawn)")

        try press("List", in: view)
        let listed = said(view)
        let lines = ["billing", "~ Refunds", "~ Refund in full · changed", "− Refund in part · removed", "· Receipts", "1 unchanged scenario", "+ Partial refunds", "+ Part of an order · new", "+ Two refunds at the same time · new"]
        let button = try XCTUnwrap(listed.firstIndex(of: "Diagram"), "\(listed)")
        XCTAssertEqual(Array(listed[(button + 1)...].prefix(9)), lines)
        assertNeverSays(listed, Self.mermaid + ["└"])

        try press("Diagram", in: view)
        XCTAssertEqual(said(view), drawn)
    }

    // spec: spec-map-apps/diagrams/a-diagram-wider-than-the-screen-opens-drawn
    func test_aGeneratedDiagramWiderThanItsSpaceOpensDrawnAndMovesInsideItsBlock() async throws {
        let code = "flowchart LR\n" + (0..<24).map { "  n\($0)[\"Refund number \($0)\"] --> n\($0 + 1)[\"Refund number \($0 + 1)\"]" }.joined(separator: "\n")
        await draw([code])
        guard case .diagram(let layout, _) = await MermaidRenderCache.shared.rendering(.init(source: code, size: 14)) else { return XCTFail("it is not drawn") }
        let view = try blocks([.diagram(MapDiagram(title: "Specs of “billing”", code: code, origin: "Generated from the specs", list: ["billing"]))])
        assertSays(said(view), ["List", "Flowchart", "Specs of “billing”"])

        func scrolls(_ view: NSView) -> [NSScrollView] { ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrolls) }
        let drawing = try XCTUnwrap(scrolls(view).first { ($0.documentView?.frame.width ?? 0) > $0.contentView.bounds.width + 1 }, "nothing moves sideways")
        let width = try XCTUnwrap(drawing.documentView).frame.width
        XCTAssertGreaterThanOrEqual(width, 3 * drawing.contentView.bounds.width)
        XCTAssertGreaterThanOrEqual(width / layout.size.width * 14, 10.99, "the size of its text")
        XCTAssertTrue(view.bounds.contains(drawing.convert(drawing.bounds, to: view)), "it stays inside its block")

        let rest = ["List", "Specs of “billing”"]
        let before = try rest.map { try frame($0, in: view) }
        let window = try XCTUnwrap(window)
        XCTAssertTrue(window.frame.contains(before[0]), "the button is whole: \(before[0])")
        drawing.contentView.scroll(to: CGPoint(x: width - drawing.contentView.bounds.width, y: 0))
        drawing.reflectScrolledClipView(drawing.contentView)
        XCTAssertTrue(settle(view))
        XCTAssertGreaterThan(drawing.contentView.bounds.minX, 0)
        XCTAssertEqual(try rest.map { try frame($0, in: view) }, before, "the rest of the node stays")
    }

    /// Where the first element that says exactly those words is on the screen.
    private func frame(_ words: String, in view: NSView, line: UInt = #line) throws -> CGRect {
        assistiveClient(reading: true)
        defer { assistiveClient(reading: false) }
        XCTAssertTrue(settle(view), line: line)
        func find(_ element: AnyObject, _ depth: Int) -> CGRect? {
            guard depth < 80 else { return nil }
            let value: Any? = element.accessibilityValue?() ?? nil
            if [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil, value as? String].contains(words) { return element.accessibilityFrame?() }
            let children = (element.accessibilityChildren?() ?? nil) ?? []
            return children.lazy.compactMap { find($0 as AnyObject, depth + 1) }.first
        }
        return try XCTUnwrap(find(view, 0), "nothing says «\(words)»", line: line)
    }

    // spec: spec-map-apps/diagrams/a-diagram-that-cannot-be-drawn-opens-as-its-list
    func test_aGeneratedDiagramThatCannotBeDrawnOpensAsItsList() async throws {
        for (language, code, words) in SpecMapMac.undrawable {
            let diagram = MapDiagram(title: "Specs", code: code, origin: "Generated", list: ["billing", "└ ~ Refunds"])
            assertNeverSays(said(try blocks([.diagram(diagram)], spanish: language == "es")), Self.mermaid)
            await draw([code])
            let text = said(try blocks([.diagram(diagram)], spanish: language == "es"))
            assertSays(text, [words, "billing", "~ Refunds", "Specs", "Generated"])
            assertNeverSays(text, Self.mermaid)
            XCTAssertFalse(text.contains { ["Diagram", "Diagrama", "List", "Lista"].contains($0) }, "a button to a drawing there is not: \(text)")
        }
    }

    // spec: spec-map-apps/diagrams/a-diagram-without-a-list-keeps-its-code
    func test_aDiagramWithoutAListKeepsItsCode() async throws {
        let code = "flowchart LR\n  a[Refund asked] --> b[Refund paid]"
        await draw([code])
        let cited = said(detail(try map(SpecMapMac(illustrated: true), node: SpecMapMac.part), CGSize(width: 1200, height: 1900)))
        let older = said(try blocks([.diagram(MapDiagram(title: "Specs of “billing”", code: code))]))
        for text in [cited, older] {
            assertSays(text, ["Code", "Flowchart"])
            assertNeverSays(text, ["Generated from the specs"])
            XCTAssertFalse(text.contains("List"), "\(text)")
        }
    }

    /// A node on its own, for blocks the examples do not hold.
    private func blocks(_ blocks: [MapBlock], spanish: Bool = false) throws -> NSView {
        let store = try specs(SpecMapMac())
        return show(CGSize(width: 700, height: 700), spanish: spanish) { SpecNodeContent(store: store, node: MapNode(id: "spec:a", kind: .spec, title: "A", blocks: blocks)) { _ in } }
    }

    // spec: spec-map-apps/map/node-content
    func test_aFactOfANodeReadsItsLabelAndItsValue() throws {
        let text = said(try blocks([.facts([MapFact(label: "Reference", value: "billing/refunds")])]))
        XCTAssertTrue(text.contains { $0.contains("Reference") && $0.contains("billing/refunds") }, "\(text)")
    }

    // spec: spec-map-apps/map/unknown-block
    func test_aBlockTheAppDoesNotKnowAsksToUpdateIt() throws {
        let map = SpecMap(stage: "s", summary: "l", nodes: [MapNode(id: "a", kind: .spec, title: "A", blocks: [.text("First words", mark: nil), .unsupported, .text("Last words", mark: nil)])], selected: "a")
        let store = try specs(SpecMapMac())
        for (spanish, words) in [(false, "Update Alondra to see this"), (true, "Actualiza Alondra para ver esto")] {
            assertSays(said(show(CGSize(width: 600, height: 400), spanish: spanish) { SpecNodeContent(store: store, node: map.nodes[0]) { _ in } }), ["First words", words, "Last words"])
        }
    }

    // spec: spec-map-apps/map/moving-asks-nothing
    func test_eachMockupIsFetchedOnceHoweverManyTimesItsNodeIsOpened() throws {
        let fetched = Fetched()
        let files = StoredFiles { fetched.add($0.fetch); return SpecSheetFixtures.mockupPNG }
        let mac = try SpecMapMac(illustrated: true)
        let store = try map(mac)
        let view = show(CGSize(width: 800, height: 600), files: files) { MacServiceDetail(presentation: store) }
        for _ in 0..<2 {
            for node in try XCTUnwrap(store.specs?.map.nodes) {
                store.send(.specs(.nodeOpened(node.id)))
                XCTAssertTrue(settle(view, stableTurns: 1), node.title)
            }
        }
        XCTAssertEqual(fetched.all.count, 2, "\(fetched.all)")
        XCTAssertEqual(Set(fetched.all).count, 2)
        XCTAssertEqual(mac.loads, 0)
        XCTAssertEqual(mac.sent, [])
    }

    // spec: spec-map-apps/map/actions-of-a-node
    // spec: spec-map-apps/change-requests/request-from-a-node
    func test_aNodeShowsItsActionsAsButtonsWithTheirKeys() throws {
        let store = try map(SpecMapMac(), node: "summary")
        assertSays(said(detail(store)), ["Change the level", "Request a change"])
        try press(.n, shift: true)
        XCTAssertEqual(store.specs?.choosing?.label, "Change the level")
        store.send(.specs(.menuClosed))

        store.send(.specs(.nodeOpened(SpecMapMac.atOnce)))
        assertNeverSays(said(detail(store)), ["Change the level", "Edit", "Add", "Take out of the plan"])
        try press(.c)
        XCTAssertEqual(store.specs?.draft?.subject, .node(SpecMapMac.atOnce))

        let approved = try SpecMapMac()
        approved.close()
        assertNeverSays(said(detail(try map(approved, node: "summary"))), ["Change the level", "Request a change"])
    }

    // spec: spec-map-apps/change-requests/bar-counts
    func test_theBarCountsTheRequestsOnTheCardAndOnItsMapAndSGoesToSendThem() throws {
        for spanish in [false, true] {
            let mac = try SpecMapMac(spanish: spanish, requests: SpecMapMac.three)
            for store in [try card(mac), try map(mac)] {
                assertSays(said(detail(store, spanish: spanish)), [spanish ? "3 cambios pedidos · Revisar y enviar" : "3 changes requested · Review and send"])
            }
        }
        assertNeverSays(said(detail(try card(SpecMapMac()))), ["Review and send"])

        for store in [try card(SpecMapMac(requests: SpecMapMac.three)), try map(SpecMapMac(requests: SpecMapMac.three))] {
            XCTAssertTrue(settle(detail(store)))
            try press(.s)
            XCTAssertEqual(store.specs?.question?.title, "Send the 3 requested changes to the agent?")
        }
    }

    // spec: spec-map-apps/change-requests/map-not-read
    func test_aCardWhoseMapIsNotReadReadsTheLineOfTheDaemonAndItsAction() throws {
        let mac = try SpecMapMac(spanish: true, requests: Array(SpecMapMac.three.prefix(2)))
        mac.hideMap(true)
        let store = try card(mac)
        let unread = said(detail(store, CGSize(width: 1200, height: 1400), spanish: true))
        assertSays(unread, ["2 cambios pedidos sin enviar · s los envía", "Enviar los cambios pedidos"])
        assertNeverSays(unread, ["Revisar y enviar"])
        try press(.s)
        XCTAssertEqual(store.specs?.question?.title, "¿Enviar los 2 cambios pedidos al agente?")

        mac.hideMap(false)
        let read = said(detail(try card(mac), CGSize(width: 1200, height: 1400), spanish: true))
        assertSays(read, ["2 cambios pedidos · Revisar y enviar"])
        assertNeverSays(read, ["s los envía", "Enviar los cambios pedidos"])
    }

    // MARK: Captures

    private func assertCapture<Content: View>(_ size: CGSize, testName: String = #function, line: UInt = #line, @ViewBuilder _ content: () -> Content) {
        let view = show(size, content)
        window?.makeFirstResponder(nil)
        XCTAssertTrue(settle(view), "The capture never stopped changing", line: line)
        assertAppSnapshot(of: view, as: .image(perceptualPrecision: 0.98, size: size), named: "light", testName: testName, line: line)
    }

    private func assertDetail(_ store: StoreOf<MacPresentationFeature>, height: CGFloat = 900, testName: String = #function, line: UInt = #line) {
        assertCapture(CGSize(width: 1100, height: height), testName: testName, line: line) { MacServiceDetail(presentation: store) }
    }

    func test_planWithTheSummaryOfItsSpecs() throws { assertDetail(try card(SpecMapMac()), height: 1100) }
    func test_planWhoseMapIsNotRead() throws {
        let mac = try SpecMapMac(requests: SpecMapMac.three)
        mac.hideMap(true)
        assertDetail(try card(mac), height: 1100)
    }
    func test_summary() throws { assertDetail(try map(SpecMapMac(), node: "summary")) }
    func test_component() throws { assertDetail(try map(SpecMapMac(), node: "component:billing")) }
    func test_componentWithItsDiagramAsAList() throws {
        let store = try map(SpecMapMac(), node: "component:billing")
        assertCapture(CGSize(width: 1100, height: 900)) { MacServiceDetail(presentation: store).environment(\.opensDiagramsAsLists, true) }
    }
    func test_spec() throws { assertDetail(try map(SpecMapMac(), node: SpecMapMac.partial)) }
    func test_changedSpecWithItsDiff() throws { assertDetail(try map(SpecMapMac(), node: SpecMapMac.refunds)) }
    func test_newScenario() throws { assertDetail(try map(SpecMapMac(illustrated: true), node: SpecMapMac.part), height: 1900) }
    func test_changedScenario() throws { assertDetail(try map(SpecMapMac(), node: SpecMapMac.full)) }
    func test_barOverTheNodeWithARequest() throws { assertDetail(try map(SpecMapMac(requests: SpecMapMac.three), node: SpecMapMac.partial)) }
    func test_delivery() throws { assertDetail(try card(SpecMapMac(.delivery, taking: .done))) }
    func test_scenarioOfADelivery() throws { assertDetail(try map(SpecMapMac(.delivery, taking: .done), node: SpecMapMac.atOnce)) }

    func test_listOfRequests() throws {
        let store = try specs(SpecMapMac(requests: SpecMapMac.three))
        assertCapture(CGSize(width: 520, height: 620)) { ChangeRequestsList(store: store) }
    }

    func test_aSheetOfTheMapKeepsTheNameOfTheWindow() throws {
        let store = try specs(SpecMapMac(requests: SpecMapMac.three))
        store.send(.actionTapped(try XCTUnwrap(store.map.action("ask")), node: SpecMapMac.atOnce))
        let draft = try XCTUnwrap(store.draft)
        for sheet in [AnyView(ChangeRequestsList(store: store)), AnyView(ChangeDraftSheet(store: store, draft: draft))] {
            let window = snapshotWindow(size: CGSize(width: 520, height: 620), styleMask: [.titled])
            defer { window.close() }
            let hosting = NSHostingView(rootView: sheet)
            hosting.sceneBridgingOptions = [.title]
            window.title = "Alondra"
            window.contentView = hosting
            window.orderFrontRegardless()
            XCTAssertTrue(settle(hosting), "the window never stopped changing")
            XCTAssertEqual(window.title, "Alondra")
        }
    }

    func test_planWithoutSpecs() throws { assertDetail(plain(try Fixtures.document("card-delivery-plan-es-mac"))) }

    private func plain(_ document: ViewDocument) -> StoreOf<MacPresentationFeature> {
        var state = MacPresentationFeature.State()
        state.detailDocument = document
        state.selection = .viewKey(document.key)
        state.selectedViewKey = document.key
        return Store(initialState: state) { MacPresentationFeature() }
    }

    private func gallery(_ scene: SpecMapGallery.Scene, spanish: Bool) throws -> StoreOf<MacPresentationFeature> {
        guard scene.view != nil else { return plain(try SpecMapGallery.planWithoutSpecs(spanish: spanish)) }
        let mac = try SpecMapGallery.mac(scene, spanish: spanish)
        return scene.opensMap || scene.showsList || scene.node != nil ? try map(mac, node: scene.node ?? "summary") : try card(mac)
    }

    /// Writes the pictures of the pull request and checks nothing: `tools/card_gallery.py` joins them into sheets.
    func test_gallery() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["CARD_GALLERY"] == "1" else { throw XCTSkip("writes the gallery: CARD_GALLERY=1") }
        let outputs = try XCTUnwrap(environment["TEST_UNDECLARED_OUTPUTS_DIR"])
        await draw(try SpecMapMac.diagrams(invented: true))
        for (code, spanish) in [("en", false), ("es", true)] {
            for (index, scene) in SpecMapGallery.scenes.enumerated() {
                let store = try gallery(scene, spanish: spanish)
                let size = scene.showsList ? CGSize(width: 520, height: 620) : CGSize(width: 1100, height: scene.macHeight)
                for (theme, dark) in [("light", false), ("dark", true)] {
                    let view = show(size, spanish: spanish, dark: dark) {
                        if scene.showsList, let specs = store.scope(state: \.specs, action: \.specs) { ChangeRequestsList(store: specs) } else { MacServiceDetail(presentation: store).environment(\.opensDiagramsAsLists, scene.opensDiagramsAsLists) }
                    }
                    window?.makeFirstResponder(nil)
                    XCTAssertTrue(settle(view), scene.name)
                    _ = verifySnapshot(
                        of: view, as: .image(size: size), named: String(format: "%@-%@-%02d-%@", code, theme, index, scene.name),
                        record: .all, snapshotDirectory: "\(outputs)/spec-map-apps/mac", testName: "card"
                    )
                }
            }
        }
    }
}

private final class Fetched: @unchecked Sendable {
    private let lock = NSLock()
    private var names: [String] = []
    var all: [String] { lock.withLock { names } }
    func add(_ name: String) { lock.withLock { names.append(name) } }
}
