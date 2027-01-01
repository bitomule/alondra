// implements: phone-connection
// implements: phone-connection/launch
// implements: phone-connection/measurements
import AlondraContract
import AlondraFeed
import AlondraLiveActivity
import ComposableArchitecture
import Foundation

/// The iPhone's root: three tabs, each with its own stack of pushed screens, the settings sheet, the
/// toast, where a tapped notification lands, and the delivery of what a screen sent as it left. It keeps
/// the Waiting for You queue observed on every tab, since its badge counts that queue, and subscribes
/// to the feed for the screens that still refresh through the root (`legacy`); the rebuilt screens
/// observe their own key.
@Reducer
public struct AppFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        public init() {}
        public enum Tab: Hashable, CaseIterable, Sendable { case inbox, tasks, newRequest }
        public var tab = Tab.inbox
        /// Whether the Mac is answering: every connection indicator in the app derives from it.
        public var connection = ConnectionState.connecting
        /// When the Mac last confirmed what is on screen, while that may be out of date; nil once
        /// the queue on screen is the Mac's again.
        public var savedSince: Date?
        /// Whether the Mac said the queue on screen is current since it last stopped answering. An
        /// answer to anything else does not: an app woken in the background asks for no queue.
        public var showsCurrentQueue: Bool { connection.isConnected && savedSince == nil }
        var confirmation: FeedConfirmation?
        var disconnectedAt: Date?
        /// The queue the root keeps current for every tab: the one Waiting for You shows.
        var observedQueue: ViewKey?
        public var settingsPresented = false
        public var notice: WorkspaceNotice?
        public var triage = TriageFeature.State()
        public var tasks = TasksFeature.State()
        public var newRequest = NewRequestFeature.State()
        public var inboxPath = StackState<DetailRoute.State>()
        public var tasksPath = StackState<DetailRoute.State>()
        public var newRequestPath = StackState<DetailRoute.State>()
        @Presents public var mcpSignIn: McpSignInFeature.State?
        public var arrangement = DeskArrangement.stack
        /// The task open beside the list only because no card waits.
        var deskFiller: StackElementID?
        /// Cards whose screen left while the queue still lists them.
        var deskLeft: Set<String> = []

        /// The view a tab shows at its root, nil while another screen covers it.
        func root(of tab: Tab) -> ViewKey? {
            switch tab {
            case .inbox: inboxPath.isEmpty ? triage.screen.key : nil
            case .tasks: tasksPath.isEmpty ? tasks.screen.key : nil
            case .newRequest: newRequestPath.isEmpty ? newRequest.screen.key : nil
            }
        }
    }

    public enum Action {
        case appeared, disappeared
        case tabSelected(State.Tab)
        case arranged(DeskArrangement)
        /// A row of the list beside what is open was tapped.
        case deskOpened(ViewKey)
        case deskBack
        case settingsPresented(Bool)
        /// A card was tapped in Waiting for You: its screen replaces whatever was pushed there.
        case openFromTriage(ViewKey)
        case open(State.Tab, ViewKey)
        /// A notification was tapped: show that card at the front of Waiting for You.
        case notificationOpened(cardID: String)
        /// An `alondra://` link was opened, as from the Live Activity: its tab shows, from its root.
        case linkOpened(AlondraLink)
        case dismissNotice(UUID)
        case triage(TriageFeature.Action)
        case tasks(TasksFeature.Action)
        case newRequest(NewRequestFeature.Action)
        case inboxPath(StackActionOf<DetailRoute>)
        case tasksPath(StackActionOf<DetailRoute>)
        case newRequestPath(StackActionOf<DetailRoute>)
        case viewsFeed(FeedEvent)
        case queueMissing(ViewKey)
        case connectionChanged(ConnectionState)
        case handOffAnswered(ActionRequest, ActionResponse)
        case handOffFailed(ActionRequest, SendFailure)
        /// Connect on the card of the tasks that wait for an MCP server.
        case mcpSignInRequested(card: String, server: String)
        case mcpReconnectRequested(card: String)
        case mcpReconnected(McpSignInFeature.Failure?)
        case mcpSignIn(PresentationAction<McpSignInFeature.Action>)
    }

    @Dependency(\.viewsClient) var viewsClient
    @Dependency(\.continuousClock) var clock
    @Dependency(\.mcpSignIn) var mcpSignIn
    @Dependency(\.date.now) var now
    @Dependency(\.screenOpenings) var openings
    private enum CancelID { case feed, queue, notice, connection }

    public var body: some ReducerOf<Self> {
        Scope(state: \.triage, action: \.triage) { TriageFeature() }
        Scope(state: \.tasks, action: \.tasks) { TasksFeature() }
        Scope(state: \.newRequest, action: \.newRequest) { NewRequestFeature() }
        Reduce { state, action in
            guard let toast = Self.toast(for: action), !Self.showsInInbox(action, state) else { return reduce(&state, action) }
            let notice = WorkspaceNotice(event: toast)
            state.notice = notice
            return .merge(reduce(&state, action), .run { send in
                try await clock.sleep(for: .seconds(notice.failure ? 4 : 2.2))
                await send(.dismissNotice(notice.id))
            }.cancellable(id: CancelID.notice, cancelInFlight: true))
        }
        .forEach(\.inboxPath, action: \.inboxPath)
        .forEach(\.tasksPath, action: \.tasksPath)
        .forEach(\.newRequestPath, action: \.newRequestPath)
        Reduce { state, action in
            let effect = Self.passSpecs(action, state)
            SpecMapStack.settle(&state.inboxPath)
            SpecMapStack.settle(&state.tasksPath)
            SpecMapStack.settle(&state.newRequestPath)
            Desk.follow(action, &state)
            Desk.settle(&state)
            return effect
        }
        .ifLet(\.$mcpSignIn, action: \.mcpSignIn) { McpSignInFeature() }
    }

    private func reduce(_ state: inout State, _ action: Action) -> Effect<Action> {
        switch action {
        case .appeared:
            if let shown = state.root(of: state.tab) { openings.tapped(shown) }
            return .merge(
                .run { [viewsClient] send in
                    for await event in await viewsClient.feed() { await send(.viewsFeed(event)) }
                }.cancellable(id: CancelID.feed, cancelInFlight: true),
                .run { [viewsClient] send in
                    for await connection in await viewsClient.connection() { await send(.connectionChanged(connection)) }
                }.cancellable(id: CancelID.connection, cancelInFlight: true),
                observeQueue(&state)
            )
        case .disappeared:
            state.observedQueue = nil
            return .merge(.send(.triage(.disappeared)), .cancel(id: CancelID.feed), .cancel(id: CancelID.queue),
                          .cancel(id: CancelID.connection))
        case .connectionChanged(let connection):
            if state.connection.isConnected, !connection.isConnected {
                let now = now
                state.disconnectedAt = now
                state.savedSince = state.savedSince ?? state.confirmation?.at ?? now
            }
            state.connection = connection
            Self.settleSavedData(&state)
            return .none
        case .tabSelected(let tab):
            if tab != state.tab {
                if let shown = state.root(of: tab) { openings.tapped(shown) } else { openings.left() }
            }
            state.tab = tab
            return .none
        case .arranged(let arrangement):
            return Desk.arrange(arrangement, &state)
        case .deskOpened(let key):
            let shown = state.openKey
            Desk.open(key, &state)
            if let opened = state.openKey, opened != shown { openings.tapped(opened) }
            return .none
        case .deskBack:
            Desk.back(&state)
            return .none
        case .settingsPresented(let value):
            state.settingsPresented = value
            return .none
        case .dismissNotice(let id):
            guard state.notice?.id == id else { return .none }
            state.notice = nil
            return .cancel(id: CancelID.notice)
        case .notificationOpened(let cardID):
            state.tab = .inbox
            state.settingsPresented = false
            state.inboxPath.removeAll()
            let publicID = String(cardID.split(separator: ":").last ?? Substring(cardID))
            openings.tapped(.focusedHome(publicID))
            return .send(.triage(.focus(publicID)))
        case .linkOpened(let link):
            state.settingsPresented = false
            let tab: State.Tab = switch link {
            case .inbox: .inbox
            case .tasks: .tasks
            }
            let alreadyShown = state.tab == tab && state.root(of: tab) != nil
            state.tab = tab
            switch link {
            case .inbox: state.inboxPath.removeAll()
            case .tasks: state.tasksPath.removeAll()
            }
            if !alreadyShown, let shown = state.root(of: tab) { openings.tapped(shown) }
            return .none
        case .triage(.delegate(.open(let key))):
            return .send(.openFromTriage(key))
        case .openFromTriage(let key):
            state.inboxPath.removeAll()
            push(key, onto: &state.inboxPath, owner: "ios.detail")
            return .none
        case .open(let tab, let key):
            switch tab {
            case .inbox: push(key, onto: &state.inboxPath, owner: "ios.detail")
            case .tasks: push(key, onto: &state.tasksPath, owner: "ios.tasks")
            case .newRequest: push(key, onto: &state.newRequestPath, owner: "ios.new_request")
            }
            return .none
        case .viewsFeed(.stale(let keys)):
            return Self.refreshPaths(state, .stale(keys))
        case .viewsFeed(.reset):
            return Self.refreshPaths(state, .reset)
        case .viewsFeed(.current(let confirmation)):
            state.confirmation = confirmation
            Self.settleSavedData(&state)
            return .none
        case .viewsFeed(.snapshot(let snapshot)):
            return snapshot.reset ? .send(.viewsFeed(.reset)) : .none
        case .newRequest(.delegate(.open(let key))):
            push(key, onto: &state.newRequestPath, owner: "ios.new_request")
            return .none
        case .tasks(.delegate(.open(let key))):
            push(key, onto: &state.tasksPath, owner: "ios.tasks")
            return .none
        case .inboxPath(.element(id: let id, action: let route)):
            if let node = route.openedNode { SpecMapStack.open(node, from: id, in: &state.inboxPath) }
            let key = state.inboxPath[id: id]?.key
            Desk.leave(id, after: route, &state)
            if case .handOff(let request)? = route.delegate { return deliver(request, from: key) }
            if case .open(let key)? = route.delegate { push(key, onto: &state.inboxPath, owner: "ios.detail") }
            return .none
        case .tasksPath(.element(id: let id, action: let route)):
            if let node = route.openedNode { SpecMapStack.open(node, from: id, in: &state.tasksPath) }
            if case .handOff(let request)? = route.delegate { return deliver(request, from: state.tasksPath[id: id]?.key) }
            if case .open(let key)? = route.delegate { push(key, onto: &state.tasksPath, owner: "ios.tasks") }
            return .none
        case .newRequestPath(.element(id: let id, action: let route)):
            if let node = route.openedNode { SpecMapStack.open(node, from: id, in: &state.newRequestPath) }
            if case .handOff(let request)? = route.delegate { return deliver(request, from: state.newRequestPath[id: id]?.key) }
            if case .open(let key)? = route.delegate { push(key, onto: &state.newRequestPath, owner: "ios.new_request") }
            return .none
        case .handOffAnswered(let request, let reply):
            return .send(.triage(.handOffSettled(request, reply)))
        case .handOffFailed(let request, let failure):
            return .send(.triage(.handOffUndelivered(request, failure)))
        case let .mcpSignInRequested(card, server):
            state.mcpSignIn = McpSignInFeature.State(card: card, server: server)
            return .none
        case .mcpReconnectRequested(let card):
            return .run { [mcpSignIn] send in
                do {
                    try await mcpSignIn.reconnect(card)
                    await send(.mcpReconnected(nil))
                } catch { await send(.mcpReconnected(McpSignInFeature.failure(of: error, opening: true))) }
            }
        case .queueMissing(let key):
            guard key != .home, state.triage.screen.key == key else { return .none }
            return .send(.triage(.screen(.missing)))
        case .triage:
            Self.settleSavedData(&state)
            guard let observed = state.observedQueue, observed != state.triage.screen.key else { return .none }
            return observeQueue(&state)
        case .tasks, .newRequest, .inboxPath, .tasksPath, .newRequestPath, .mcpReconnected, .mcpSignIn:
            return .none
        }
    }

    private func observeQueue(_ state: inout State) -> Effect<Action> {
        let key = state.triage.screen.key
        state.observedQueue = key
        return .run { [viewsClient] send in
            await viewsClient.keepObserving(key, onMissing: { await send(.queueMissing(key)) }) {
                await send(.triage(.screen(.loaded($0))))
            }
        }.cancellable(id: CancelID.queue, cancelInFlight: true)
    }

    /// The Mac said everything was current after the connection came back, and the queue drawn is
    /// the one it spoke of: until both hold, a card it already settled may still be on screen.
    private static func settleSavedData(_ state: inout State) {
        if state.savedSince == nil, let savedAt = state.triage.screen.document?.savedAt {
            state.savedSince = savedAt
            state.disconnectedAt = savedAt
        }
        guard state.connection.isConnected, !state.triage.newerQueueWaiting, let confirmation = state.confirmation,
              let disconnectedAt = state.disconnectedAt, confirmation.at > disconnectedAt else { return }
        let drawn = state.triage.screen.document?.version
        guard drawn == nil || drawn == confirmation.versions[state.triage.screen.key.rawValue] else { return }
        state.disconnectedAt = nil
        state.savedSince = nil
    }

    /// A screen that left once its action was saved on this device: the queue shows the result at
    /// once, and the action is delivered and settled here, where it outlives the screen.
    private func deliver(_ request: ActionRequest, from key: ViewKey?) -> Effect<Action> {
        return .merge(
            key?.cardID.map { .send(.triage(.handedOff(request, cardID: $0))) } ?? .none,
            .run { [viewsClient] send in
                let prepared: ActionRequest
                do { prepared = try await viewsClient.prepare(request) }
                catch { return await send(.handOffFailed(request, SendFailure(preparation: error))) }
                do { await send(.handOffAnswered(prepared, try await viewsClient.perform(prepared))) }
                catch { await send(.handOffFailed(prepared, SendFailure(error))) }
            }
        )
    }

    /// What the reader does on a node of a map goes to the screen that loads the map. Opening
    /// another node is decided here, since it stands over the one that led to it.
    private static func passSpecs(_ action: Action, _ state: State) -> Effect<Action> {
        func host(_ id: StackElementID, _ path: StackState<DetailRoute.State>, _ specs: SpecMapFeature.Action) -> (StackElementID, DetailRoute.Action)? {
            var passed = specs
            if case .nodeOpened = specs { passed = .listClosed }
            guard let host = SpecMapStack.host(of: id, in: path), let action = path[id: host]?.action(for: passed) else { return nil }
            return (host, action)
        }
        switch action {
        case .inboxPath(.element(id: let id, action: .specNode(.specs(let specs)))):
            return host(id, state.inboxPath, specs).map { .send(.inboxPath(.element(id: $0.0, action: $0.1))) } ?? .none
        case .tasksPath(.element(id: let id, action: .specNode(.specs(let specs)))):
            return host(id, state.tasksPath, specs).map { .send(.tasksPath(.element(id: $0.0, action: $0.1))) } ?? .none
        case .newRequestPath(.element(id: let id, action: .specNode(.specs(let specs)))):
            return host(id, state.newRequestPath, specs).map { .send(.newRequestPath(.element(id: $0.0, action: $0.1))) } ?? .none
        default:
            return .none
        }
    }

    /// A key outside the route table opens nothing, and a screen already on top is not pushed twice.
    private func push(_ key: ViewKey, onto path: inout StackState<DetailRoute.State>, owner: String) {
        guard path.last?.key != key,
              let route = DetailRoute.State(key: key, owner: "\(owner).\(path.count)") else { return }
        path.append(route)
        openings.tapped(route.key)
    }

    /// The screens still on the generic renderer refresh through the root; every rebuilt screen
    /// observes its own key.
    private static func refreshPaths(_ state: State, _ action: ViewsScreenFeature.Action) -> Effect<Action> {
        func legacyIDs(_ path: StackState<DetailRoute.State>) -> [StackElementID] {
            path.ids.filter { if case .legacy = path[id: $0] { true } else { false } }
        }
        return .merge(
            legacyIDs(state.inboxPath).map { .send(.inboxPath(.element(id: $0, action: .legacy(action)))) }
            + legacyIDs(state.tasksPath).map { .send(.tasksPath(.element(id: $0, action: .legacy(action)))) }
            + legacyIDs(state.newRequestPath).map { .send(.newRequestPath(.element(id: $0, action: .legacy(action)))) }
        )
    }

    /// A text kept from a card that is gone already says so in the inbox, where it is.
    private static func showsInInbox(_ action: Action, _ state: State) -> Bool {
        switch action {
        case .triage(.cards(.element(id: let id, action: .actions(.delegate(.failed))))):
            state.triage.unsent.keeps(textOf: id)
        case .handOffAnswered(let request, let reply):
            OutcomeStyle.keepsText(request, reply)
        case .triage(.delegate(.textKept)):
            state.tab == .inbox
        default:
            false
        }
    }

    private static func toast(for action: Action) -> WorkspaceNotice.Event? {
        let delegate: ActionFeature.Action.Delegate
        switch action {
        case .triage(.cards(.element(id: _, action: .actions(.delegate(let value))))):
            delegate = value
        case .tasks(.delegate(let value)), .newRequest(.delegate(let value)):
            return value.event
        case .triage(.delegate(.noLongerPending(let why))):
            return .actionCompleted(why ?? String(localized: "That’s no longer pending"))
        case .triage(.delegate(.answerNotConfirmed(let message))), .triage(.delegate(.answerNotSent(let message))),
             .triage(.delegate(.textKept(let message))):
            return .failure(message)
        case .handOffAnswered(_, let reply):
            switch OutcomeStyle(reply) {
            case .success(let message): return .actionCompleted(message)
            case .failure(let message): return .failure(message)
            case .ask(let changed): return .failure(changed.title)
            }
        case .handOffFailed(_, let failure):
            return failure.keepsDraft ? nil : .failure(failure.message)
        case .mcpReconnected(let failure):
            return McpSignInFeature.reconnectNotice(failure)
        case .mcpSignIn(.presented(.delegate(.signedIn(let server)))):
            return McpSignInFeature.signedInNotice(server)
        case .inboxPath(.element(id: _, action: let route)),
             .tasksPath(.element(id: _, action: let route)),
             .newRequestPath(.element(id: _, action: let route)):
            return route.delegate?.event
        default:
            return nil
        }
        return delegate.event
    }
}

public extension ScreenDelegate {
    var event: WorkspaceNotice.Event? {
        switch self {
        case .open: nil
        case .completed(let message): .actionCompleted(message)
        case .failed(let message): .failure(message)
        case .handOff: nil
        }
    }
}

public extension ActionFeature.Action.Delegate {
    var event: WorkspaceNotice.Event {
        switch self {
        case .completed(let message): .actionCompleted(message)
        case .failed(let message): .failure(message)
        }
    }
}

public struct WorkspaceNotice: Equatable, Sendable, Identifiable {
    public enum Event: Equatable, Sendable {
        case actionCompleted(String), failure(String)
    }
    public let id = UUID()
    public let event: Event
    public var failure: Bool {
        if case .failure = event { return true }
        return false
    }
    public init(event: Event) { self.event = event }
}
