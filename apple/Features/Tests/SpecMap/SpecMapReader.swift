// implements: spec-map-apps
import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

/// One of the apps with a view of a task's specs open, and what the person does in it.
@MainActor
final class SpecMapReader {
    enum App: CaseIterable { case iPhone, mac }

    let app: App
    let mac: SpecMapMac
    private let phone: StoreOf<AppFeature>
    private let desk: StoreOf<MacPresentationFeature>

    /// Opens the view, already loaded, as an app that has just been launched.
    static func open(_ app: App, _ mac: SpecMapMac, connection: ConnectionStub? = nil, clock: TestClock<Duration> = TestClock()) async throws -> SpecMapReader {
        let reader = SpecMapReader(app, mac, connection: connection, clock: clock)
        try await reader.open()
        return reader
    }

    private init(_ app: App, _ mac: SpecMapMac, connection: ConnectionStub?, clock: TestClock<Duration>) {
        self.app = app
        self.mac = mac
        func world(_ dependencies: inout DependencyValues) {
            mac.serve(&dependencies)
            dependencies.continuousClock = clock
            dependencies.defaultInMemoryStorage = InMemoryStorage()
            dependencies.uuid = UUIDGenerator { UUID() }
            if let connection { dependencies.viewsClient.connection = { connection.stream() } }
        }
        phone = Store(initialState: AppFeature.State()) { AppFeature() } withDependencies: { world(&$0) }
        desk = Store(initialState: MacPresentationFeature.State()) { MacPresentationFeature() } withDependencies: { world(&$0) }
    }

    private func open() async throws {
        let key = ViewKey(rawValue: try mac.document().key)
        switch app {
        case .iPhone:
            phone.send(.open(.inbox, key))
            let host = try XCTUnwrap(phone.state.inboxPath.ids.last)
            let isCard = phone.state.inboxPath[id: host]?.key.rawValue.hasPrefix("card:") == true
            await phone.send(.inboxPath(.element(id: host, action: isCard ? .cardDetail(.task) : .legacy(.appeared)))).finished()
        case .mac:
            await desk.send(.select(.viewKey(key.rawValue))).finished()
        }
        XCTAssertNotNil(document, "the view did not load")
    }

    // MARK: What is on screen

    private var path: StackState<DetailRoute.State> { phone.state.inboxPath }
    private var host: StackElementID? { path.ids.first }

    var document: ViewDocument? {
        switch app {
        case .iPhone:
            switch path.first {
            case .cardDetail(let card): card.screen.document
            case .legacy(let screen): screen.document
            default: nil
            }
        case .mac: desk.state.detailDocument
        }
    }

    var specs: SpecMapFeature.State? { app == .iPhone ? path.first?.specs : desk.state.specs }
    var requests: [ChangeRequest] { specs?.shownRequests ?? [] }
    /// The titles of the screens of the iPhone, from the one that holds the map.
    var screens: [String] {
        guard let map = specs?.map else { return [] }
        return [map.summaryNode?.title].compactMap(\.self) + path.compactMap { if case .specNode(let node) = $0 { map.node(node.node)?.title } else { nil } }
    }
    /// The title of the node the Mac shows beside its tree.
    var selected: String? { specs.flatMap { $0.map.node($0.position.selected)?.title } }
    var tree: [String] { specs.map { specs in specs.position.rows(in: specs.map).map { String(repeating: "  ", count: $0.depth) + $0.node.title } } ?? [] }

    /// The menu a button of the card opened: what it asks and its choices.
    var menu: (title: String, choices: [String])? {
        let choosing = app == .iPhone ? card?.choosing : desk.state.choosing
        return choosing.map { action in (app == .iPhone ? card?.choiceTitle ?? "" : action.description ?? action.label, action.options.map(\.label)) }
    }
    private var card: CardDetailFeature.State? { if case .cardDetail(let card)? = path.first { card } else { nil } }
    /// Comments the iPhone keeps to send with the reply.
    var comments: Int { card?.comments.count ?? 0 }
    var buttons: [WireAction] {
        document?.sections.flatMap(\.items).flatMap { item -> [WireAction] in
            if case .card(let card) = item { card.actions + (card.reply.map { [$0] } ?? []) } else { [] }
        } ?? []
    }

    // MARK: What the person does

    /// On the screen in sight: the node on top of the iPhone's stack, or the view of the map.
    @discardableResult
    func send(_ action: SpecMapFeature.Action) -> StoreTask {
        guard app == .iPhone, let top = path.ids.last, let host else { return desk.send(.specs(action)) }
        if case .specNode? = path[id: top] { return phone.send(.inboxPath(.element(id: top, action: .specNode(.specs(action))))) }
        return phone.send(.inboxPath(.element(id: host, action: isCard ? .cardDetail(.specs(action)) : .legacy(.specs(action)))))
    }
    private var isCard: Bool { card != nil }

    func open(_ node: String) { send(.nodeOpened(node)) }
    /// The system's back gesture.
    func back() { if let top = path.ids.last { phone.send(.inboxPath(.popFrom(id: top))) } }

    @discardableResult
    func ask(on node: String, _ text: String) throws -> StoreTask {
        send(.actionTapped(try XCTUnwrap(specs?.map.node(node)?.actions.first { $0.id?.hasSuffix("~ask") == true }), node: node))
        return write(text)
    }

    @discardableResult
    func ask(onPassage passage: String, _ text: String) throws -> StoreTask {
        switch app {
        case .iPhone: phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: .cardDetail(.blockTapped(anchor: "p3", quote: passage)))))
        case .mac: desk.send(.specs(.passageTapped(passage)))
        }
        return write(text)
    }

    @discardableResult
    func write(_ text: String) -> StoreTask {
        send(.draftChanged(text))
        return send(.draftSaved)
    }

    @discardableResult
    func press(_ label: String) throws -> StoreTask {
        let button = try XCTUnwrap(buttons.first { $0.label == label }, "no button \(label) in \(buttons.map(\.label))")
        return app == .iPhone ? phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: .cardDetail(.actionTapped(button))))) : desk.send(.beginViewAction(button))
    }

    @discardableResult
    func choose(_ label: String) throws -> StoreTask {
        let action = try XCTUnwrap(app == .iPhone ? card?.choosing : desk.state.choosing)
        let option = try XCTUnwrap(action.options.first { $0.label == label })
        return app == .iPhone ? phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: .cardDetail(.menuOptionPicked(action, optionID: option.id)))))
            : desk.send(.menuOptionPicked(action, optionID: option.id))
    }

    func closeMenu() {
        if app == .iPhone, let host { phone.send(.inboxPath(.element(id: host, action: .cardDetail(.menuClosed)))) } else { desk.send(.menuClosed) }
    }

    /// The view arrives as the Mac holds it now.
    func receive() async throws {
        let document = try mac.document()
        switch app {
        case .iPhone:
            let action: DetailRoute.Action = isCard ? .cardDetail(.screen(.loaded(document))) : .legacy(.loaded(.document(document)))
            await phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: action))).finished()
        case .mac: await desk.send(.viewLoaded(document.key, .document(document))).finished()
        }
    }

    /// Waits for something that happens once the Mac answers.
    func wait(for what: String, _ condition: () -> Bool, line: UInt = #line) async {
        for _ in 0..<2_000 where !condition() { try? await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(condition(), "never came: \(what)", line: line)
    }
}

extension StoreTask {
    /// Waits for everything the action set off. A screen pushed on a stack lives until it leaves, so
    /// an action that pushes one never ends: that fails here instead of holding the suite.
    @MainActor
    func finished(line: UInt = #line) async {
        let end = Ending()
        let waiting = Task { await finish(); end.came = true }
        for _ in 0..<2_000 where !end.came { try? await Task.sleep(for: .milliseconds(5)) }
        waiting.cancel()
        XCTAssertTrue(end.came, "the action never ended", line: line)
    }
}

@MainActor
private final class Ending { var came = false }

extension SpecMapMac {
    /// What was asked of it about the requests, without the revision each was offered at.
    var verbs: [String] { sent.map { $0.actionId.split(separator: "~", maxSplits: 1).last.map(String.init) ?? $0.actionId } }
}
