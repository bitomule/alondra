// implements: task-lists
import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// The Tasks tab: requests with their task trees, the completed fold and clearing it, and the way
/// into the scheduled tasks. Withdrawing and clearing show at once and undo themselves if the daemon
/// does not apply them.
@Reducer
public struct TasksFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        public var screen = ScreenFeature.State(key: .tasks)
        public var actions = ActionFeature.State.ios()
        public var expanded: Set<String> = []
        public var openChains: Set<String> = []
        public var pages: [String: SectionPage] = [:]
        /// The sections whose next rows the person asked for.
        public var loadingMore: Set<String> = []
        public var pageLoads: [String: UUID] = [:]
        public var optimistic = Optimistic()
        /// The label of each action still waiting for the daemon, for the notice when it is late.
        public var sentLabels: [String: String] = [:]
        public init() {}

        public var board: TasksBoard? {
            screen.document.map { TasksBoard(document: $0, pages: pages).hiding(optimistic) }
        }
    }

    public enum Action {
        case task
        case refresh
        case foldToggled(String)
        case chainToggled(String)
        case showMore(String)
        case moreLoaded(String, request: UUID, SectionPage?)
        case moreFailed(String, request: UUID)
        case open(AlondraContract.Link)
        case clearCompleted
        case perform(WireAction)
        /// The daemon has not confirmed the action sent for this id in time.
        case actionOverdue(String)
        case screen(ScreenFeature.Action)
        case actions(ActionFeature.Action)
        case delegate(ScreenDelegate)
    }

    @Dependency(\.viewsClient) var viewsClient
    @Dependency(\.uuid) var uuid
    @Dependency(\.continuousClock) var clock
    private enum CancelID: Hashable { case more(String), confirmation(String) }

    public var body: some ReducerOf<Self> {
        Scope(state: \.screen, action: \.screen) { ScreenFeature() }
        Scope(state: \.actions, action: \.actions) { ActionFeature() }
        Reduce { state, action in
            switch action {
            case .task:
                return .send(.screen(.task))
            case .refresh:
                return .run { [viewsClient] send in
                    do {
                        guard let document = try await viewsClient.document(.tasks) else { return }
                        await send(.screen(.loaded(document)))
                    } catch is CancellationError {
                        return
                    } catch {
                        await send(.delegate(.failed(String(localized: "Couldn’t load this from your Mac. Try again."))))
                    }
                }
            case .screen(.loaded(let document)):
                state.actions.dataEpoch = document.dataEpoch
                state.optimistic.reconcile(document.version, dataEpoch: document.dataEpoch)
                for id in Set(state.pageLoads.keys).subtracting(state.expanded) { stopReading(id, &state) }
                let empty = state.pages.keys.filter { id in document.sections.first { $0.id == id }?.more == nil }
                for id in empty { state.pages[id] = nil }
                return .merge(state.expanded.sorted().map { id in
                    state.pages[id] == nil && !state.loadingMore.contains(id) ? .send(.showMore(id)) : read(id, &state)
                })
            case .foldToggled(let id):
                guard state.expanded.insert(id).inserted else {
                    state.expanded.remove(id)
                    return .none
                }
                return state.pages[id] == nil ? .send(.showMore(id)) : read(id, &state)
            case .chainToggled(let id):
                if !state.openChains.insert(id).inserted { state.openChains.remove(id) }
                return .none
            case .showMore(let id):
                guard state.loadingMore.insert(id).inserted else { return .none }
                return read(id, &state)
            case .moreLoaded(let id, let request, let page):
                guard state.pageLoads[id] == request else { return .none }
                stopReading(id, &state)
                if let page { state.pages[id] = page }
                return .none
            case .moreFailed(let id, let request):
                guard state.pageLoads[id] == request else { return .none }
                let asked = state.loadingMore.contains(id)
                stopReading(id, &state)
                guard asked else { return .none }
                return .send(.delegate(.failed(String(localized: "Couldn’t load this from your Mac. Try again."))))
            case .open(let link):
                return ScreenDelegate.opening(link).map { .send(.delegate($0)) } ?? .none
            case .clearCompleted:
                guard let clear = state.board?.clearCompleted else { return .none }
                return .send(.perform(clear))
            case .perform(let action):
                return .concatenate(.send(.actions(.present(action))), .send(.actions(.submit)))
            case .actions(.sent(let request)):
                state.optimistic.begin(request.actionId, request, dataEpoch: state.screen.document?.dataEpoch)
                guard state.optimistic.isSending(request.actionId) else { return .none }
                state.sentLabels[request.actionId] = state.actions.action?.label
                return Optimistic.confirmation(of: request.actionId, viewsClient: viewsClient,
                                               cancelID: CancelID.confirmation(request.actionId), overdue: Action.actionOverdue)
            case .actions(.settled(let request, let applied)):
                let target = state.optimistic.target(of: request)
                state.optimistic.settle(request, applied: applied, shown: state.screen.document?.version)
                guard let target, !state.optimistic.isSending(target) else { return .none }
                state.sentLabels[target] = nil
                return .cancel(id: CancelID.confirmation(target))
            case .actionOverdue(let id):
                guard state.optimistic.expire(id) else { return .none }
                let late = LateNotice.action(state.sentLabels[id])
                return .run { [viewsClient] send in await send(.delegate(.failed(await viewsClient.lateNotice(late)))) }
            case .actions(.delegate(let outcome)):
                return .concatenate(.send(.actions(.dismiss)), .send(.delegate(ScreenDelegate(outcome))))
            case .screen, .actions, .delegate:
                return .none
            }
        }
    }

    /// The rows on screen stay until the ones that take their place arrive, all at once.
    private func read(_ id: String, _ state: inout State) -> Effect<Action> {
        guard let document = state.screen.document, let section = document.sections.first(where: { $0.id == id }),
              let read = SectionRead(section, list: document.version, holding: state.pages[id], wantingMore: state.loadingMore.contains(id))
        else {
            stopReading(id, &state)
            return .none
        }
        let request = uuid()
        state.pageLoads[id] = request
        return .run { [viewsClient] send in
            do {
                await send(.moreLoaded(id, request: request, try await read(viewsClient)))
            } catch is CancellationError {
                return
            } catch {
                await send(.moreFailed(id, request: request))
            }
        }
        .cancellable(id: CancelID.more(id))
    }

    private func stopReading(_ id: String, _ state: inout State) {
        state.pageLoads[id] = nil
        state.loadingMore.remove(id)
    }
}
