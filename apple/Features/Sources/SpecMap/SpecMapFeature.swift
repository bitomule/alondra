// implements: spec-map-apps
import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// The map of a task's specs: where the reader stands in it and the changes they ask of the agent.
/// The screen of the map brings it with its own view. A card that waits only says what can be asked:
/// its map is read behind it, and until then the card offers what the daemon put on it. Moving
/// through the map asks the daemon for nothing.
@Reducer
public struct SpecMapFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        public let key: ViewKey
        public private(set) var map: SpecMap
        /// The view the map came in, once it was read.
        public private(set) var document: ViewDocument?
        /// How many changes wait, as the card says it while its map is not read.
        public private(set) var line: String?
        public internal(set) var position: SpecMapPosition
        /// Kept while the app runs, so a request that has not been answered yet is still there when its card is opened again.
        @Shared public internal(set) var requests: ChangeRequests
        public internal(set) var draft: Draft?
        public internal(set) var refused: [Draft] = []
        public internal(set) var listShown = false
        /// The question before sending the requests.
        public internal(set) var question: Confirm?
        /// A menu of a node's action, open.
        public internal(set) var choosing: WireAction?
        /// Why something without words of the person's did not go through.
        public internal(set) var failure: String?
        /// The requests the Mac has not confirmed for a while; they go on being delivered.
        public internal(set) var overdue: Set<String> = []
        /// A button of the card pressed while a request was unanswered: it is pressed again once the daemon answers.
        public internal(set) var held: Held?
        /// A node of the map stands over the screen that loads it: that screen stays on, and what is asked shows over the node.
        public internal(set) var isCovered = false
        /// The requests this screen is waiting an answer for.
        var delivering: Set<String> = []
        var isReading = false
        var version: String?
        var dataEpoch: String
        let client: ViewClient
        let lang: String

        public init?(document: ViewDocument, client: ViewClient) {
            guard let map = document.specMap else { return nil }
            self.init(key: ViewKey(rawValue: document.key), map: map, dataEpoch: document.dataEpoch, client: client)
            self.document = document
            version = document.version
        }

        init(card: CardRequests, dataEpoch: String, client: ViewClient) {
            self.init(key: card.map, map: card.unread, dataEpoch: dataEpoch, client: client)
            line = card.line
        }

        private init(key: ViewKey, map: SpecMap, dataEpoch: String, client: ViewClient) {
            self.key = key
            self.map = map
            position = SpecMapPosition(map: map)
            _requests = Shared(wrappedValue: ChangeRequests(), .inMemory("changeRequests:\(key.rawValue)"))
            self.dataEpoch = dataEpoch
            self.client = client
            lang = Locale.preferredLanguages.first?.split(separator: "-").first == "es" ? "es" : "en"
        }

        /// The map is here, not only what its card says of it.
        public var isRead: Bool { document != nil }
        public var canRequest: Bool { map.action("ask")?.enabled == true }
        /// The changes that wait to be sent, the unanswered ones too.
        public var shownRequests: [ChangeRequest] { requests.shown(in: map) }
        public func requests(on node: String) -> [ChangeRequest] { shownRequests.filter { $0.subject == .node(node) } }
        /// The nodes with a change that waits to be sent.
        public var requested: Set<String> { Set(shownRequests.compactMap { if case .node(let id) = $0.subject { id } else { nil } }) }
        /// The change asked for on the passage `text` starts with.
        public func request(onPassage text: String) -> ChangeRequest? {
            let subject = ChangeRequest.Subject.passage(quoting: text)
            return shownRequests.first { $0.subject == subject }
        }

        mutating func receive(_ document: ViewDocument, asked: Set<String> = []) {
            guard let map = document.specMap else { return }
            let isFirst = !isRead
            self.document = document
            self.map = map
            if isFirst { position = SpecMapPosition(map: map) } else { position.settle(on: map) }
            version = document.version
            dataEpoch = document.dataEpoch
            $requests.withLock { $0.reconcile(with: map, version: document.version, asked: asked) }
        }

        /// The card arrived again with what it allows now.
        mutating func offer(_ card: CardRequests, dataEpoch: String) {
            line = card.line
            guard !isRead else { return }
            map = card.unread
            self.dataEpoch = dataEpoch
        }
    }

    public struct Held: Equatable, Sendable {
        public let action: WireAction
        /// The reply written with it.
        public let text: String?
    }

    /// The words of a change while they are written.
    public struct Draft: Equatable, Sendable, Identifiable {
        public let id: String
        public let subject: ChangeRequest.Subject
        /// What it is about, as the sheet says it.
        public let about: String
        public var text: String
        /// The change whose words are rewritten; nil when it is asked for the first time.
        public let request: String?
        /// Why the daemon did not take it.
        public var refusal: String?
        /// The command that went out without an answer: the same words go with it again, so the Mac does it once.
        var unsure: ActionRequest?

        public var canSave: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    public enum Action {
        /// The view that carries the map arrived.
        case loaded(ViewDocument)
        /// Reads the map of a card behind it, and keeps it current until `stop`.
        case read
        case stop
        case unread(missing: Bool)
        /// A row or a line was chosen, or the card's button to its specs: the map opens on that node.
        case nodeOpened(String)
        case nodeToggled(String)
        case moved(SpecMapPosition.Move)
        /// An action of a node was chosen.
        case actionTapped(WireAction, node: String)
        case optionPicked(WireAction, optionID: String)
        case menuClosed
        case passageTapped(String)
        case editTapped(ChangeRequest)
        case removeTapped(ChangeRequest)
        case draftChanged(String), draftSaved, draftCancelled
        case listTapped, listClosed
        case sendTapped, sendConfirmed, sendCancelled
        case failureDismissed
        /// A button of the card was pressed while a request is unanswered.
        case hold(WireAction, text: String?)
        case prepared(String, ActionRequest)
        case answered(String, ActionResponse)
        case undelivered(String, ActionRequest, SendFailure)
        case overdue(String)
        /// The view asked for after the daemon did `requests`.
        case refreshed(ViewDocument, requests: Set<String>)
        /// The daemon did it and the map could not be read again.
        case notRefreshed(String)
        case delegate(Delegate)

        @CasePathable
        public enum Delegate: Equatable, Sendable {
            /// The iPhone shows a node as a screen of its own; on the Mac a card leaves its place to the map.
            case open(String)
            case refreshed(ViewDocument)
            /// The daemon did something the card has to show, and the map did not come.
            case changed
            /// Every request is answered: the button held back is pressed again, as the card offers it now.
            case resume(WireAction, text: String?)
        }
    }

    @Dependency(\.viewsClient) var viewsClient
    @Dependency(\.uuid) var uuid
    private enum CancelID: Hashable { case delivery(String), overdue(String), read(String) }

    public var body: some ReducerOf<Self> {
        Reduce { state, action in
            switch action {
            case .loaded(let document):
                state.receive(document)
                return deliver(&state)
            case .refreshed(let document, let requests):
                state.receive(document, asked: requests)
                return .concatenate(.send(.delegate(.refreshed(document))), deliver(&state))
            case .notRefreshed(let id):
                if !state.isRead { state.$requests.withLock { $0.forget(id) } }
                return .concatenate(.send(.delegate(.changed)), deliver(&state))
            case .read:
                state.isReading = true
                return read(state.key)
            case .stop:
                state.isReading = false
                return .cancel(id: CancelID.read(state.key.rawValue))
            case .unread(let missing):
                if missing { state.isReading = false }
                return missing ? .none : readAgain(state.key)
            case .nodeOpened(let node):
                guard state.map.node(node) != nil else { return .none }
                state.listShown = false
                state.position.select(node, in: state.map)
                return .send(.delegate(.open(node)))
            case .nodeToggled(let id):
                guard let node = state.map.node(id) else { return .none }
                if state.position.isOpen(node) { state.position.close(id, in: state.map) } else { state.position.open(id) }
                return .none
            case .moved(let move):
                state.position.move(move, in: state.map)
                return .none
            case .actionTapped(let action, let node):
                guard action.enabled else { return .none }
                if action.extra == "ask" { return compose(.node(node), &state) }
                if action.presentation == .menu { state.choosing = action }
                return .none
            case .optionPicked(let action, let optionID):
                state.choosing = nil
                guard let id = action.id else { return .none }
                return add(.choose(actionID: id, optionID: optionID), &state)
            case .menuClosed:
                state.choosing = nil
                return .none
            case .passageTapped(let text):
                if let asked = state.request(onPassage: text) { return .send(.editTapped(asked)) }
                return compose(.passage(quoting: text), &state)
            case .editTapped(let request):
                state.draft = Draft(id: newID(), subject: request.subject, about: state.map.about(request.subject), text: request.text, request: request.id)
                return .none
            case .removeTapped(let request):
                let id = newID()
                state.$requests.withLock { $0.remove(request.id, commandID: id) }
                if state.shownRequests.isEmpty { state.listShown = false }
                return deliver(&state)
            case .draftChanged(let text):
                state.draft?.text = text
                return .none
            case .draftCancelled:
                state.draft = nil
                showRefused(&state)
                return .none
            case .draftSaved:
                guard let draft = state.draft, draft.canSave else { return .none }
                state.draft = nil
                save(draft, &state)
                showRefused(&state)
                return deliver(&state)
            case .listTapped:
                state.listShown = true
                return .none
            case .listClosed:
                state.listShown = false
                return .none
            case .sendTapped:
                guard state.isRead || state.requests.isSettled else { return .none }
                state.question = question(state)
                return .none
            case .sendCancelled:
                state.question = nil
                return .none
            case .sendConfirmed:
                state.question = nil
                state.listShown = false
                return add(.send, &state)
            case .failureDismissed:
                state.failure = nil
                return .none
            case .hold(let action, let text):
                state.held = Held(action: action, text: text)
                return .none
            case .prepared(let id, let request):
                state.$requests.withLock { $0.sending(request, id: id) }
                return .none
            case .answered(let id, let reply) where reply.outcome == .applied:
                state.delivering.remove(id)
                state.overdue.remove(id)
                state.$requests.withLock { $0.applied(id, shown: state.version) }
                return .merge(.cancel(id: CancelID.overdue(id)), refresh(state, after: id))
            case .answered(let id, let reply):
                return refuse(id, message: OutcomeStyle(reply).message, unsure: nil, &state)
            case .undelivered(let id, let request, let failure):
                return refuse(id, message: failure.message, unsure: failure == .unsure ? request : nil, &state)
            case .overdue(let id):
                if state.delivering.contains(id) { state.overdue.insert(id) }
                return .none
            case .delegate:
                return .none
            }
        }
    }

    private func newID() -> String { uuid().uuidString.lowercased() }

    private func compose(_ subject: ChangeRequest.Subject, _ state: inout State) -> Effect<Action> {
        guard state.canRequest else { return .none }
        state.draft = Draft(id: newID(), subject: subject, about: state.map.about(subject), text: "", request: nil)
        return .none
    }

    private func add(_ operation: ChangeRequests.Operation, _ state: inout State) -> Effect<Action> {
        let id = newID()
        state.$requests.withLock { $0.add(operation, id: id) }
        return deliver(&state)
    }

    private func save(_ draft: Draft, _ state: inout State) {
        let text = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let id = draft.unsure.flatMap { $0.input.text == text ? $0.commandId : nil } ?? draft.id
        let known = Set(state.map.requests.map(\.id))
        let title = state.map.title(of: draft.subject)
        state.$requests.withLock { requests in
            if let request = draft.request {
                requests.rewrite(request, text: text, commandID: id)
            } else {
                requests.add(.ask(draft.subject, title: title, text: text, known: known), id: id)
            }
        }
    }

    /// The daemon words the question for the changes it holds. With one it has not answered yet, the
    /// count is the one on screen, in the same words.
    private func question(_ state: State) -> Confirm? {
        if state.requests.isSettled, let confirm = state.map.action("send")?.confirm { return confirm }
        let count = state.shownRequests.count
        guard count > 0 else { return nil }
        return Confirm(
            title: count == 1 ? String(localized: "Send the requested change to the agent?") : String(localized: "Send the \(count) requested changes to the agent?"),
            message: String(localized: "The agent receives them together, as your request for changes."),
            button: String(localized: "Send")
        )
    }

    /// Sends everything that waits for nothing before it, and gives back the button held for an answer.
    private func deliver(_ state: inout State) -> Effect<Action> {
        if state.requests.isSettled, let held = state.held {
            state.held = nil
            return .send(.delegate(.resume(held.action, text: held.text)))
        }
        var sends: [Effect<Action>] = []
        for (item, action) in state.requests.ready(in: state.map) {
            guard let actionID = action.id else { continue }
            let request = request(for: item, actionID: actionID, state)
            state.$requests.withLock { $0.sending(request, id: item.id) }
        }
        for item in state.requests.pending {
            guard case .sending(let request) = item.phase, state.delivering.insert(item.id).inserted else { continue }
            sends.append(perform(request, id: item.id))
        }
        return .merge(sends)
    }

    private func request(for item: ChangeRequests.Pending, actionID: String, _ state: State) -> ActionRequest {
        var optionID: String?
        let input: ActionInput = switch item.operation {
        case .ask(let subject, let title, let text, _):
            ActionInput(text: text, fields: ["element": .string(subject.element), "title": .string(title)])
        case .edit(_, let text): ActionInput(text: text)
        case .remove, .send: ActionInput()
        case .choose(_, let option): { optionID = option; return ActionInput() }()
        }
        return ActionRequest(commandId: item.id, dataEpoch: state.dataEpoch, client: state.client, lang: state.lang,
                             actionId: actionID, optionId: optionID, input: input, resolvesCard: false)
    }

    /// The delivery goes on when the screen leaves; opened again, it waits for the same answer.
    private func perform(_ request: ActionRequest, id: String) -> Effect<Action> {
        .merge(
            .run { [viewsClient] send in
                let prepared: ActionRequest
                do { prepared = try await viewsClient.prepare(request) }
                catch { return await send(.undelivered(id, request, SendFailure(preparation: error))) }
                await send(.prepared(id, prepared))
                let delivery = Task { try await viewsClient.perform(prepared) }
                do { await send(.answered(id, try await delivery.value)) }
                catch { await send(.undelivered(id, prepared, SendFailure(error))) }
            }
            .cancellable(id: CancelID.delivery(id), cancelInFlight: true),
            Optimistic.confirmation(of: id, viewsClient: viewsClient, cancelID: CancelID.overdue(id), overdue: Action.overdue)
        )
    }

    private func read(_ key: ViewKey) -> Effect<Action> {
        .run { [viewsClient] send in
            do {
                for try await fetch in viewsClient.observe(key) {
                    if case .document(let document) = fetch { await send(.loaded(document)) }
                }
                guard !Task.isCancelled else { return }
                await send(.unread(missing: false))
            } catch ViewsClientError.missingView {
                await send(.unread(missing: true))
            } catch is CancellationError where Task.isCancelled {
                return
            } catch {
                await send(.unread(missing: false))
            }
        }
        .cancellable(id: CancelID.read(key.rawValue), cancelInFlight: true)
    }

    /// Once the Mac answers or the app retries the connection.
    private func readAgain(_ key: ViewKey) -> Effect<Action> {
        .run { [viewsClient] send in
            await viewsClient.waitToRetry()
            guard !Task.isCancelled else { return }
            await send(.read)
        }
        .cancellable(id: CancelID.read(key.rawValue), cancelInFlight: true)
    }

    private func refresh(_ state: State, after id: String) -> Effect<Action> {
        .run { [viewsClient, key = state.key] send in
            guard case .document(let document)? = try? await viewsClient.load(key, nil), document.specMap != nil else { return await send(.notRefreshed(id)) }
            await send(.refreshed(document, requests: [id]))
        }
    }

    /// The words that were refused come back to be corrected or copied; nothing that waited for them goes out.
    private func refuse(_ id: String, message: String, unsure: ActionRequest?, _ state: inout State) -> Effect<Action> {
        state.delivering.remove(id)
        state.overdue.remove(id)
        state.held = nil
        let shown = state.shownRequests
        switch state.$requests.withLock({ $0.refuse(id) }) {
        case .ask(let subject, _, let text, _):
            state.refused.append(Draft(id: newID(), subject: subject, about: state.map.about(subject), text: text, request: nil, refusal: message, unsure: unsure))
        case .edit(let request, let text):
            guard let edited = shown.first(where: { $0.id == request }) else { state.failure = message; break }
            state.refused.append(Draft(id: newID(), subject: edited.subject, about: state.map.about(edited.subject), text: text, request: request, refusal: message, unsure: unsure))
        case .remove, .send, .choose: state.failure = message
        case nil: break
        }
        showRefused(&state)
        return .merge(.cancel(id: CancelID.overdue(id)), deliver(&state))
    }

    private func showRefused(_ state: inout State) {
        guard state.draft == nil, !state.refused.isEmpty else { return }
        state.draft = state.refused.removeFirst()
    }
}

extension SpecMapFeature.State? {
    /// The view of a screen arrived. The screen of a map follows it, and the iPhone goes from its
    /// summary to the node it opens on. A card that takes requests reads its map behind it.
    mutating func follow(_ document: ViewDocument, client: ViewClient) -> Effect<SpecMapFeature.Action> {
        if let map = document.specMap {
            let isNew = self?.key.rawValue != document.key
            if isNew { self = SpecMapFeature.State(document: document, client: client) }
            let opens = isNew && client == .ios && map.selected != map.summaryNode?.id
            return .concatenate(
                self?.isReading == true ? .send(.stop) : .none, .send(.loaded(document)),
                opens ? .send(.nodeOpened(map.selected)) : .none
            )
        }
        guard let card = CardRequests(document) else {
            if self?.isCovered != true { self = nil }
            return .none
        }
        if self?.key == card.map { self?.offer(card, dataEpoch: document.dataEpoch) }
        else { self = SpecMapFeature.State(card: card, dataEpoch: document.dataEpoch, client: client) }
        return self?.isReading == true ? .none : .send(.read)
    }
}
