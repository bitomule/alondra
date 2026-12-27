// implements: spec-map-apps
import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

/// One of the apps with a card about a task's specs, or their map, open, and what the person does in it.
@MainActor
final class SpecMapReader {
    enum App: CaseIterable { case iPhone, mac }
    enum Place { case card, map }

    let app: App
    let mac: SpecMapMac
    private let phone: StoreOf<AppFeature>
    private let desk: StoreOf<MacPresentationFeature>

    /// Opens the view, already loaded, as an app that has just been launched.
    static func open(_ app: App, _ mac: SpecMapMac, at place: Place = .card, connection: ConnectionStub? = nil, clock: TestClock<Duration> = TestClock()) async throws -> SpecMapReader {
        let reader = SpecMapReader(app, mac, connection: connection, clock: clock)
        try await reader.open(place)
        return reader
    }

    private init(_ app: App, _ mac: SpecMapMac, connection: ConnectionStub?, clock: TestClock<Duration>) {
        self.app = app
        self.mac = mac
        if app == .mac { mac.nameKeys() }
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

    private func open(_ place: Place) async throws {
        let card = place == .card ? try mac.card() : nil
        let key = card.map { ViewKey(rawValue: $0.key) } ?? mac.mapKey
        switch app {
        case .iPhone:
            phone.send(.open(.inbox, key))
            appear()
        case .mac:
            desk.send(.select(.viewKey(key.rawValue)))
        }
        if card == nil { return await arrive() }
        await wait(for: "the card") { document != nil && (specs == nil || specs?.isRead == true || mac.isMapHidden) }
    }

    /// The screen on top of the iPhone starts reading its view.
    private func appear() {
        guard let top = path.ids.last else { return }
        let isCard = if case .cardDetail? = path[id: top] { true } else { false }
        phone.send(.inboxPath(.element(id: top, action: isCard ? .cardDetail(.task) : .legacy(.appeared))))
    }

    /// Waits for the map to stand on the node the daemon selected.
    private func arrive() async {
        await wait(for: "the map") {
            guard let map = specs?.map, specs?.isRead == true else { return false }
            return app == .iPhone ? screens.last == map.node(map.selected)?.title : desk.state.selectedViewKey == mac.mapKey.rawValue
        }
    }

    // MARK: What is on screen

    private var path: StackState<DetailRoute.State> { phone.state.inboxPath }

    /// What the card says, or the view of the map where there is no card.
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

    var specs: SpecMapFeature.State? { app == .iPhone ? path.last { $0.specs != nil }?.specs : desk.state.specs }
    var requests: [ChangeRequest] { specs?.shownRequests ?? [] }
    /// The titles of the screens of the iPhone, from the first one.
    var screens: [String] {
        path.compactMap { screen in
            switch screen {
            case .cardDetail: "card"
            case .legacy(let screen): screen.specs?.map.summaryNode?.title
            case .specNode(let node): node.specs.map.node(node.node)?.title
            default: nil
            }
        }
    }
    /// The Mac shows the map, not the card.
    var isOnMap: Bool { desk.state.selectedViewKey == mac.mapKey.rawValue }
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

    /// On the screen in sight: the one on top of the iPhone's stack, or the view of the Mac.
    @discardableResult
    func send(_ action: SpecMapFeature.Action) -> StoreTask {
        guard app == .iPhone, let top = path.ids.last else { return desk.send(.specs(action)) }
        let route: DetailRoute.Action = switch path[id: top] {
        case .specNode: .specNode(.specs(action))
        case .cardDetail: .cardDetail(.specs(action))
        default: .legacy(.specs(action))
        }
        return phone.send(.inboxPath(.element(id: top, action: route)))
    }

    /// The first screen of the iPhone, under every node.
    private var host: StackElementID? { path.ids.first }

    /// The button "See the specs" of the card.
    func seeTheSpecs() async throws {
        let key = try XCTUnwrap(document?.specsKey, "no button leads to the specs")
        switch app {
        case .iPhone:
            phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: .cardDetail(.opened(key)))))
            if case .legacy? = path.last { appear() }
        case .mac: desk.send(.select(.viewKey(key.rawValue)))
        }
        await arrive()
    }

    func backToTheCard() async throws {
        switch app {
        case .iPhone: while path.count > 1 { back() }
        case .mac:
            desk.send(.select(.viewKey(try XCTUnwrap(mac.card()).key)))
            await wait(for: "the card") { document?.specMap == nil && document != nil && specs?.isRead == true }
        }
    }

    /// Every screen over the first one leaves.
    func backToTheSummary() { while path.count > 1 { back() } }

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

    /// The card and its map arrive as the Mac holds them now.
    func receive() async throws {
        let map = try mac.map()
        if case .legacy? = path.first {
            await phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: .legacy(.loaded(.document(map)))))).finished()
        } else if app == .mac, isOnMap {
            await desk.send(.viewLoaded(map.key, .document(map))).finished()
        } else {
            let card = try XCTUnwrap(mac.card())
            if app == .mac { await desk.send(.viewLoaded(card.key, .document(card))).finished() }
            else { await phone.send(.inboxPath(.element(id: try XCTUnwrap(host), action: .cardDetail(.screen(.loaded(card)))))).finished() }
            if specs != nil { await send(.loaded(map)).finished() }
        }
    }

    /// Waits for something that happens once the Mac answers.
    func wait(for what: String, line: UInt = #line, _ condition: () -> Bool) async {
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
