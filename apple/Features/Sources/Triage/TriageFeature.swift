// implements: phone-connection
import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// Waiting for You: the ordered queue from the `home` view, and the cards around the one in front.
/// The server decides what is waiting and in which order. Swiping a card either way only moves on:
/// it goes to the back of the queue and nothing is answered, accepted, marked read or sent; answers
/// travel only with a tap on a button. A card answered here or from its own screen leaves at once
/// and stays out while its answer travels, however long the network takes. It comes back to the
/// front, with what was written and why, when the answer could not be saved, the Mac refused it or
/// it can never be delivered; otherwise only the daemon brings it back: in a newer queue that still
/// lists it, or at once when it asks about the answer again.
/// A card that arrives while another is in front never takes its place: it waits right behind it,
/// in the server's order, and is announced until the person brings it forward or it comes by itself.
@Reducer
public struct TriageFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        public init() {}
        public var screen = ScreenFeature.State(key: .home)
        public var cards: IdentifiedArrayOf<TriageCardFeature.State> = []
        public var orderedIDs: [String] = []
        public var index = 0
        /// Cards that arrived while another was in front and have not been in front yet, in the server's order.
        public var arrivals: [String] = []
        /// Cards this queue has shown, so one that comes back after an answer is not announced as new.
        public var seen: Set<String> = []
        public var machinePresented = false
        public var focusedID: String?
        public var newerQueueWaiting = false
        /// Whether the whole queue is on screen as a list, so every card is loaded and not only the front ones.
        public var listsQueue = false
        public var swipe: Swipe?
        public var skips = 0
        public var optimistic = Optimistic()
        /// Cards the daemon applied an answer to. They stay out of the queue until a view no longer lists them or `answeredTimeToLive` passes.
        public var answered: Set<String> = []
        /// Cards answered on this device whose answer has not reached the Mac yet, also after a relaunch.
        public var undelivered: Set<String> = []
        /// Answers set aside with a store this device could not read; shown until dismissed.
        public var setAside: SetAsideAnswers?
        /// What was written on cards no longer drawn, and why it did not go, until the card is drawn again.
        public var drafts: [String: Draft] = [:]
        /// What was written on cards the Mac no longer has.
        public var unsent = UnsentTexts()
        /// Answers that came back before the first queue, which says where each text goes.
        var returnedEarly: [ReturnedAnswer] = []
        public var setAsideCards: SetAsideCards? {
            setAside?.cardsLine(queue: screen.document?.sections.first { $0.id == "queue" }?.cardIds)
        }

        public var currentID: String? { orderedIDs.indices.contains(index) ? orderedIDs[index] : nil }
        public var currentCard: Card? { currentID.flatMap { cards[id: $0]?.card } }
        public var visibleIDs: [String] {
            guard !orderedIDs.isEmpty else { return [] }
            return (0 ..< min(TriageFeature.depth, orderedIDs.count)).map { orderedIDs[(index + $0) % orderedIDs.count] }
        }
        public var status: ViewStatus? { screen.document?.status }
        /// The cards the queue shows that ask for something, so the tab and the app icon never count
        /// one the queue hides nor one that is only read.
        public var badge: Int {
            guard let queue = screen.document?.sections.first(where: { $0.id == "queue" }),
                  let ids = queue.cardIds, let waits = queue.cardWaits, waits.count == ids.count else { return orderedIDs.count }
            let waiting = Dictionary(zip(ids, waits), uniquingKeysWith: { first, _ in first })
            return orderedIDs.filter { waiting[$0] != "read" }.count
        }
        /// Nil until the Mac's first queue arrives, so a fresh launch keeps the number a push set.
        public var iconBadge: Int? { screen.document == nil || screen.document?.savedAt != nil ? nil : badge }
        public var queueTitle: String? { screen.document?.sections.first { $0.id == "queue" }?.title }
        /// The header sentence the Mac writes, recounted for the cards the person just hid while its queue
        /// still lists them: it drops with the card, and once the Mac's view agrees nothing is subtracted twice.
        public var headerText: String? {
            guard let status else { return nil }
            guard let parts = status.summaryParts,
                  let queue = screen.document?.sections.first(where: { $0.id == "queue" }),
                  let ids = queue.cardIds, let waits = queue.cardWaits, waits.count == ids.count else { return status.summary }
            let shown = Set(orderedIDs)
            let hidden = zip(ids, waits).filter { !shown.contains($0.0) }.map(\.1)
            guard !hidden.isEmpty else { return status.summary }
            let hiddenQuestions = UInt32(hidden.filter { $0 == "question" }.count)
            let hiddenToRead = UInt32(hidden.count) - hiddenQuestions
            let lines = parts.compactMap { part -> String? in
                let count = switch part.id {
                case "questions": part.count - min(part.count, hiddenQuestions)
                case "to_read": part.count - min(part.count, hiddenToRead)
                default: part.count
                }
                return count == 0 && part.id != "working" ? nil : part.text(count: count)
            }
            return lines.joined(separator: " · ")
        }
        public var loadError: String? {
            guard screen.document == nil else { return nil }
            switch screen.phase {
            case .failed(let message): return message
            case .missing: return TriageFeature.loadFailure
            case .loading, .loaded: return nil
            }
        }

        mutating func bring(_ id: String) {
            guard let position = orderedIDs.firstIndex(of: id) else { return }
            index = position
            arrivals.removeAll { $0 == id }
        }

        fileprivate var stampShowing: Bool { visibleIDs.contains { cards[id: $0]?.actions.stamp != nil } }
    }

    /// A drag on the front card, from its first movement until the card has left or sprung back.
    public struct Swipe: Equatable, Sendable {
        public let cardID: String
        public var released = false
        public var leaving: Direction?

        public init(cardID: String, released: Bool = false, leaving: Direction? = nil) {
            self.cardID = cardID
            self.released = released
            self.leaving = leaving
        }
    }

    public enum Direction: Equatable, Sendable {
        case left, right
    }

    /// A card's reply field, kept while the card is not drawn, and the error its answer last got.
    public struct Draft: Equatable, Sendable {
        public var reply: String
        public var error: String?

        public init(reply: String, error: String? = nil) {
            self.reply = reply
            self.error = error
        }
    }

    public enum Action {
        case task
        case disappeared
        case focus(String)
        case queueListed(Bool)
        case screen(ScreenFeature.Action)
        case cards(IdentifiedActionOf<TriageCardFeature>)
        case next
        case showArrivals
        case leaveForLater
        case dragChanged
        case dragEnded(translation: Double, predicted: Double)
        case swipeSettled
        case machinePresented(Bool)
        case stampElapsed
        /// A screen opened from a card sent its answer and left; the app delivers it.
        case handedOff(ActionRequest, cardID: String)
        case handOffSettled(ActionRequest, ActionResponse)
        /// A screen's answer can never be delivered: its card comes back with what was written and why.
        case handOffUndelivered(ActionRequest, SendFailure)
        case undeliveredChanged(Set<String>)
        case setAsideDismissed
        /// An answer no screen was following came back: its text returns to its card, or is kept apart.
        case answerReturned(ReturnedAnswer)
        /// The card a kept text was written on has said why: the text shows where it is now.
        case keptTextArrived
        /// The card a text was going to does not wait either.
        case replacementGone(String)
        case unsentClosed(String)
        case answeredExpired(String)
        /// The Mac has not confirmed the answer to this card in time: it waits again, and the app says so.
        case answerOverdue(String)
        case delegate(Delegate)

        @CasePathable
        public enum Delegate: Equatable, Sendable {
            case open(ViewKey)
            /// A card opened from a notification, or shown in the queue, no longer waits: why, when
            /// the daemon said.
            case noLongerPending(String?)
            /// An answer has not reached the Mac in time, so its card waits again: the sentence to show.
            case answerNotConfirmed(String)
            /// An answer from a card's own screen did not go, and its card cannot come back: why.
            case answerNotSent(String)
            /// The card of an answer sent from its own screen is gone and its text waits in the queue's screen.
            case textKept(String)
        }
    }

    /// The front card and the two behind it. All three are loaded so the next card already has its
    /// content; only the front one is drawn in full (and the next one while the front one leaves),
    /// the others are shapes peeking behind it.
    public static let depth = 3
    public static let leaveDuration = Duration.milliseconds(160)
    public static let stampDuration = Duration.milliseconds(900)
    /// How long an answered card stays hidden when no view ever stops listing it; then the daemon's word rules.
    public static let answeredTimeToLive = Duration.seconds(120)

    @Dependency(\.continuousClock) var clock
    @Dependency(\.viewsClient) var viewsClient
    private enum CancelID: Hashable { case stamp, swipe, answered(String), undelivered, returned, replacement(String), confirmation(String) }
    public static var loadFailure: String { String(localized: "Couldn’t load this from your Mac. Try again.") }

    public static func commits(translation: Double, predicted: Double) -> Bool {
        abs(translation) > 90 || (abs(predicted) > 240 && abs(translation) > 30)
    }

    public var body: some ReducerOf<Self> {
        Scope(state: \.screen, action: \.screen) { ScreenFeature() }
        Reduce { state, action in
            switch action {
            case .task:
                state.setAside = viewsClient.setAsideAnswers()
                return .merge([.send(.screen(.task)), state.stampShowing ? stampTimer() : .none, watchUndelivered(), watchReturned()] + state.cards.ids.map {
                    .send(.cards(.element(id: $0, action: .screen(.task))))
                })
            case .disappeared:
                state.swipe = nil
                return .merge([
                    .send(.screen(.stop)), .cancel(id: CancelID.stamp), .cancel(id: CancelID.swipe),
                ] + state.cards.ids.map {
                    .send(.cards(.element(id: $0, action: .screen(.stop))))
                })
            case .focus(let id):
                state.focusedID = id
                let shown = Self.show(.focusedHome(id), in: &state)
                state.orderedIDs = []
                state.index = 0
                state.arrivals = []
                state.seen = []
                let optimistic = state.optimistic
                discardCards(&state) { !optimistic.isSending($0) }
                state.newerQueueWaiting = false
                return shown
            case .queueListed(let listed):
                state.listsQueue = listed
                return keepWindowObserved(&state)
            case .screen(.missing) where state.screen.key != .home:
                return Self.show(.home, in: &state)
            case .screen(.loaded(let document)):
                guard document.key == state.screen.key.rawValue else { return .none }
                state.optimistic.reconcile(document.version, dataEpoch: document.dataEpoch)
                let listed = Set(document.sections.first { $0.id == "queue" }?.cardIds ?? [])
                // A card answered here is forgotten once it is no longer drawn: until then its own
                // view still arrives, settled, and must not announce what the person just did.
                let gone = state.answered.subtracting(listed).filter { state.cards[id: $0] == nil }
                state.answered.subtract(gone)
                state.drafts = state.drafts.filter { listed.contains($0.key) }
                let forgotten: Effect<Action> = .merge(gone.map { .cancel(id: CancelID.answered($0)) })
                let front = state.returnedEarly.compactMap { place($0, &state) }.first
                state.returnedEarly = []
                let checks = state.unsent.checkDestinations(notIn: listed, viewsClient: viewsClient,
                                                            cancelID: { CancelID.replacement($0) }, gone: Action.replacementGone)
                if state.stampShowing {
                    state.newerQueueWaiting = true
                    return .merge(forgotten, checks)
                }
                return .merge(forgotten, checks, showQueue(&state, front: front))
            case .screen:
                return .none
            case .next:
                return advance(&state)
            case .showArrivals:
                guard state.swipe == nil, let first = state.arrivals.first,
                      let position = state.orderedIDs.firstIndex(of: first) else { return .none }
                state.index = position
                state.arrivals.removeAll { $0 == first }
                return keepWindowObserved(&state)
            case .leaveForLater:
                guard state.swipe == nil, state.orderedIDs.count > 1, let id = state.currentID else { return .none }
                state.swipe = Swipe(cardID: id, released: true, leaving: .left)
                return settle()
            case .dragChanged:
                guard state.swipe == nil, let id = state.currentID else { return .none }
                state.swipe = Swipe(cardID: id)
                return .none
            case .dragEnded(let translation, let predicted):
                guard state.swipe?.released == false else { return .none }
                state.swipe?.released = true
                guard Self.commits(translation: translation, predicted: predicted) else { return settle() }
                let direction: Direction = translation > 0 ? .right : .left
                if state.orderedIDs.count > 1 {
                    state.swipe?.leaving = direction
                }
                return settle()
            case .swipeSettled:
                guard let swipe = state.swipe else { return .none }
                state.swipe = nil
                guard swipe.leaving != nil, swipe.cardID == state.currentID else { return .none }
                return advance(&state)
            case .machinePresented(let presented):
                state.machinePresented = presented
                return .none
            case .cards(.element(id: let id, action: .delegate(.settled(let why)))):
                guard !state.answered.contains(id), !state.optimistic.hides(id) else { return .none }
                state.answered.insert(id)
                return .merge(showQueue(&state), .send(.delegate(.noLongerPending(why))), answeredTimer(id))
            case .cards(.element(id: _, action: .delegate(.open(let key)))):
                guard state.swipe == nil else { return .none }
                return .send(.delegate(.open(key)))
            case .cards(.element(id: let id, action: .actions(.sending(let request)))):
                guard request.resolvesItsCard else { return .none }
                state.optimistic.begin(id, request, dataEpoch: state.screen.document?.dataEpoch)
                return .merge(stampTimer(), confirmationTimer(id))
            case .cards(.element(id: _, action: .actions(.sent(let request)))):
                return request.resolvesItsCard ? .none : stampTimer()
            case .cards(.element(id: _, action: .actions(.settled(let request, applied: true)))):
                return settle(request, applied: true, &state)
            case .cards(.element(id: _, action: .actions(.answered(let request, let reply)))) where reply.outcome != .applied:
                _ = state.unsent.keep(request, reply)
                return giveBack(request, error: nil, gone: reply.outcome == .noLongerAvailable, &state)
            case .cards(.element(id: let id, action: .actions(.delegate(.failed)))) where state.unsent.keeps(textOf: id):
                return .send(.keptTextArrived)
            case .keptTextArrived:
                return showKept(&state)
            case .cards(.element(id: _, action: .actions(.undelivered(let request, _)))):
                return giveBack(request, error: nil, gone: false, &state)
            case .cards(.element(id: let id, action: .actions(.answered(_, let reply)))):
                guard case .ask = OutcomeStyle(reply), state.optimistic.hides(id), !state.optimistic.isSending(id) else { return .none }
                state.optimistic.release(id)
                return bringBack(id, &state)
            case .handOffSettled(let request, let reply):
                guard reply.outcome != .applied else { return settle(request, applied: true, &state) }
                if state.unsent.keep(request, reply) {
                    return .merge(giveBack(request, error: nil, gone: true, &state), showKept(&state),
                                  .send(.delegate(.textKept(OutcomeStyle(reply, answering: request).message))))
                }
                let gone = reply.outcome == .noLongerAvailable && state.optimistic.target(of: request) != nil
                return .merge(giveBack(request, error: OutcomeStyle(reply).message, gone: gone, &state),
                              gone ? .send(.delegate(.answerNotSent(OutcomeStyle.cardGone))) : .none)
            case .handOffUndelivered(let request, let failure):
                return giveBack(request, error: failure.message, gone: false, &state)
            case .undeliveredChanged(let cards):
                guard cards != state.undelivered else { return .none }
                let optimistic = state.optimistic
                let arrived = cards.subtracting(state.undelivered).filter { !optimistic.isSending($0) }
                let delivered = state.undelivered.subtracting(cards).filter { !optimistic.isSending($0) }
                state.undelivered = cards
                state.optimistic.forgetOverdue(keeping: cards)
                let timers: [Effect<Action>] = arrived.map(confirmationTimer) + delivered.map { .cancel(id: CancelID.confirmation($0)) }
                return .merge(timers + [state.stampShowing ? .none : showQueue(&state)])
            case .answerOverdue(let id):
                guard state.optimistic.expire(id, undelivered: state.undelivered) else { return .none }
                state.cards[id: id]?.actions.stamp = nil
                state.cards[id: id]?.actions.inFlight = false
                let card = state.cards[id: id]?.card
                let late = LateNotice.answer(card?.need ?? card?.title)
                return .merge(showQueue(&state, front: id),
                              .run { [viewsClient] send in await send(.delegate(.answerNotConfirmed(await viewsClient.lateNotice(late)))) })
            case .answerReturned(let answer):
                guard state.screen.document != nil else {
                    state.returnedEarly.append(answer)
                    return .none
                }
                let front = place(answer, &state)
                return .merge(.send(.screen(.retry)), state.stampShowing ? .none : showQueue(&state, front: front))
            case .replacementGone(let card):
                state.unsent.strand(card)
                return .none
            case .unsentClosed(let id):
                state.unsent.close(id)
                return .none
            case .setAsideDismissed:
                state.setAside = nil
                return .run { [viewsClient] _ in viewsClient.dismissSetAsideAnswers() }
            case .answeredExpired(let id):
                guard state.answered.remove(id) != nil else { return .none }
                let queue = showQueue(&state)
                guard state.cards[id: id] != nil else { return queue }
                return .merge(queue, .send(.cards(.element(id: id, action: .actions(.dismiss)))))
            case .handedOff(let request, let cardID):
                guard request.resolvesItsCard else { return .none }
                state.optimistic.begin(cardID, request, dataEpoch: state.screen.document?.dataEpoch)
                guard !state.stampShowing else {
                    state.newerQueueWaiting = true
                    return confirmationTimer(cardID)
                }
                return .merge(showQueue(&state), confirmationTimer(cardID))
            case .stampElapsed:
                state.newerQueueWaiting = false
                let queue = showQueue(&state)
                let stamped = state.cards.filter { $0.actions.stamp != nil && !state.optimistic.isSending($0.id) }.map(\.id)
                return .merge([queue, .send(.screen(.retry))] + stamped.map {
                    .send(.cards(.element(id: $0, action: .actions(.dismiss))))
                })
            case .cards, .delegate:
                return .none
            }
        }
        .forEach(\.cards, action: \.cards) { TriageCardFeature() }
    }

    private func showQueue(_ state: inout State, front: String? = nil) -> Effect<Action> {
        guard let document = state.screen.document else { return .none }
        let listed = document.sections.first { $0.id == "queue" }?.cardIds ?? []
        let moved = state.unsent.arrive(listed: listed)
        for (card, item) in moved {
            let written = state.cards[id: card]?.reply ?? state.drafts[card]?.reply ?? ""
            restore(card, text: UnsentTexts.adding(item.text, to: written), error: OutcomeStyle.cardReplaced, &state)
        }
        let previousID = moved.first?.card ?? front ?? state.currentID
        let ids = listed.filter {
            !state.optimistic.hides($0, undelivered: state.undelivered) && !state.answered.contains($0)
        }
        let seen = state.seen
        if let previousID, ids.contains(previousID), state.orderedIDs.contains(previousID) {
            let announced = state.arrivals
            let arrived = ids.filter { (!seen.contains($0) || announced.contains($0)) && $0 != previousID }
            var ring = ids.filter { !arrived.contains($0) }
            let position = ring.firstIndex(of: previousID) ?? 0
            ring.insert(contentsOf: arrived, at: position + 1)
            state.orderedIDs = ring
            state.index = position
            state.arrivals = arrived
        } else {
            state.orderedIDs = ids
            state.index = previousID.flatMap(ids.firstIndex(of:)) ?? min(state.index, max(ids.count - 1, 0))
        }
        state.seen = seen.union(state.orderedIDs).intersection(listed)
        let current = state.currentID
        let shownNow = Set(state.orderedIDs)
        state.arrivals = state.arrivals.filter { $0 != current && shownNow.contains($0) }
        var effects = [keepWindowObserved(&state)]
        if let focused = state.focusedID {
            state.focusedID = nil
            if ids.first != focused {
                state.index = min(state.index, max(ids.count - 1, 0))
                effects.append(.run { [viewsClient] send in
                    let fetch = try? await viewsClient.load(.card(focused), nil)
                    guard case .document(let document)? = fetch else { return await send(.delegate(.noLongerPending(nil))) }
                    await send(.delegate(.noLongerPending(document.settledNotice)))
                })
            }
        }
        return .merge(effects)
    }

    /// The daemon asks about an answer again: its card returns to the front, where it was answered,
    /// keeping what it showed and what it sent.
    private func bringBack(_ id: String, _ state: inout State) -> Effect<Action> {
        showQueue(&state, front: id)
    }

    /// The answer is final once the daemon applied it: the card stays out, the queue is pulled again
    /// even when no push comes, and a card no view ever stops listing returns after the time to live.
    private func settle(_ request: ActionRequest, applied: Bool, _ state: inout State) -> Effect<Action> {
        let target = state.optimistic.target(of: request)
        let shown = state.screen.document?.version
        let wasOverdue = target.map(state.optimistic.isOverdue) ?? false
        let returned = state.optimistic.settle(request, applied: applied, shown: shown)
        let stopTimer: Effect<Action> = target.map { state.optimistic.isSending($0) ? .none : .cancel(id: CancelID.confirmation($0)) } ?? .none
        if let returned {
            state.optimistic.hold(returned, shown: shown, dataEpoch: request.dataEpoch)
            return .merge(stopTimer, .send(.screen(.retry)))
        }
        guard applied, let target else { return stopTimer }
        state.answered.insert(target)
        return .merge(stopTimer, .send(.screen(.retry)), answeredTimer(target), wasOverdue ? showQueue(&state) : .none)
    }

    /// An answer the Mac refused, or that could not be saved or delivered: its card comes back to
    /// the front with what was written and why. One the Mac no longer has stays out, and the reply
    /// says so; the next queue the daemon draws decides whether it still waits.
    private func giveBack(_ request: ActionRequest, error: String?, gone: Bool, _ state: inout State) -> Effect<Action> {
        guard let target = state.optimistic.target(of: request) else {
            guard !gone, let error, let card = request.writtenCard, let text = request.writtenText else { return .none }
            let front = write(text, sentBy: request, on: card, error: error, &state)
            return .merge(.send(.screen(.retry)), state.stampShowing ? .none : showQueue(&state, front: front))
        }
        let shown = state.screen.document?.version
        let wasOverdue = state.optimistic.isOverdue(target)
        guard state.optimistic.settle(request, applied: false, shown: shown) != nil || wasOverdue else { return .none }
        let stopTimer: Effect<Action> = .cancel(id: CancelID.confirmation(target))
        if gone {
            state.optimistic.hold(target, shown: shown, dataEpoch: request.dataEpoch)
            return .merge(stopTimer, .send(.screen(.retry)))
        }
        restore(target, text: request.input.text, error: error, &state)
        let listed = state.screen.document?.sections.first { $0.id == "queue" }?.cardIds ?? []
        return .merge(stopTimer, .send(.screen(.retry)), listed.contains(target) ? showQueue(&state, front: target) : .none)
    }

    /// Puts the text of an answer that came back where it can be seen, and says which card goes to the front.
    private func place(_ answer: ReturnedAnswer, _ state: inout State) -> String? {
        guard let card = answer.request.writtenCard, let text = answer.request.writtenText else { return nil }
        switch answer.ending {
        case .replied(let reply):
            if state.unsent.keep(answer.request, reply) { return nil }
            return write(text, sentBy: answer.request, on: card, error: OutcomeStyle(reply).message, &state)
        case .undelivered(let failure):
            return write(text, sentBy: answer.request, on: card, error: SendFailure(failure).message, &state)
        }
    }

    /// Writes the text back on its card with why it did not go, and names the card; without it in the
    /// queue the text is kept apart.
    private func write(_ text: String, sentBy request: ActionRequest, on card: String, error: String, _ state: inout State) -> String? {
        guard state.screen.document?.sections.first(where: { $0.id == "queue" })?.cardIds?.contains(card) == true else {
            state.unsent.keep(text, of: card, sentBy: request)
            return nil
        }
        let written = state.cards[id: card]?.reply ?? state.drafts[card]?.reply ?? ""
        restore(card, text: UnsentTexts.adding(text, to: written), error: error, &state)
        return card
    }

    /// A text kept apart shows at once: on its new card when the queue already lists it.
    private func showKept(_ state: inout State) -> Effect<Action> {
        state.stampShowing ? .none : showQueue(&state)
    }

    private func watchReturned() -> Effect<Action> {
        .run { [viewsClient] send in
            for await answer in viewsClient.returnedAnswers() { await send(.answerReturned(answer)) }
        }
        .cancellable(id: CancelID.returned, cancelInFlight: true)
    }

    private func restore(_ id: String, text: String?, error: String?, _ state: inout State) {
        let written = text.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        guard state.cards[id: id] != nil else {
            let draft = state.drafts[id]
            state.drafts[id] = Draft(reply: written ?? draft?.reply ?? "", error: error ?? draft?.error)
            return
        }
        if let written { state.cards[id: id]?.reply = written }
        if let error { state.cards[id: id]?.actions.error = error }
        state.cards[id: id]?.actions.stamp = nil
        state.cards[id: id]?.actions.inFlight = false
    }

    /// Cards no longer drawn are let go; what was written on them waits in `drafts`.
    private func discardCards(_ state: inout State, where discarded: (String) -> Bool) {
        for card in state.cards where discarded(card.id) {
            let written = !card.reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            guard written || card.actions.error != nil else { continue }
            state.drafts[card.id] = Draft(reply: card.reply, error: card.actions.error)
        }
        state.cards.removeAll { discarded($0.id) }
    }

    private func watchUndelivered() -> Effect<Action> {
        .run { [viewsClient] send in
            for await cards in viewsClient.undeliveredCards() { await send(.undeliveredChanged(cards)) }
        }
        .cancellable(id: CancelID.undelivered, cancelInFlight: true)
    }

    private func answeredTimer(_ id: String) -> Effect<Action> {
        .run { [clock] send in
            try await clock.sleep(for: Self.answeredTimeToLive)
            await send(.answeredExpired(id))
        }
        .cancellable(id: CancelID.answered(id), cancelInFlight: true)
    }

    /// An answer the Mac has not confirmed in time brings its card back and says so; until then it
    /// goes on being delivered without showing anything.
    private func confirmationTimer(_ id: String) -> Effect<Action> {
        .run { [viewsClient] send in
            guard await viewsClient.waitUntilOverdue(), !Task.isCancelled else { return }
            await send(.answerOverdue(id))
        }
        .cancellable(id: CancelID.confirmation(id), cancelInFlight: true)
    }

    private func stampTimer() -> Effect<Action> {
        .run { [clock] send in
            try await clock.sleep(for: Self.stampDuration)
            await send(.stampElapsed)
        }
        .cancellable(id: CancelID.stamp, cancelInFlight: true)
    }

    /// Shows another queue, and no longer follows the one it replaces.
    private static func show(_ key: ViewKey, in state: inout State) -> Effect<Action> {
        let replaced = state.screen.key
        state.screen = ScreenFeature.State(key: key)
        return .concatenate(ScreenFeature.stopObserving(replaced).map(Action.screen), .send(.screen(.task)))
    }

    private func settle() -> Effect<Action> {
        .run { [clock] send in
            try await clock.sleep(for: Self.leaveDuration)
            await send(.swipeSettled, animation: .spring(duration: 0.5, bounce: 0.2))
        }
        .cancellable(id: CancelID.swipe, cancelInFlight: true)
    }

    private func advance(_ state: inout State) -> Effect<Action> {
        guard state.orderedIDs.count > 1 else { return .none }
        state.index = (state.index + 1) % state.orderedIDs.count
        state.skips += 1
        let current = state.currentID
        state.arrivals.removeAll { $0 == current }
        return keepWindowObserved(&state)
    }

    private func keepWindowObserved(_ state: inout State) -> Effect<Action> {
        let wanted = state.listsQueue ? state.orderedIDs : state.visibleIDs
        let optimistic = state.optimistic
        discardCards(&state) { !wanted.contains($0) && !optimistic.isSending($0) }
        let epoch = state.screen.document?.dataEpoch ?? ""
        var started: [Effect<Action>] = []
        for id in wanted where state.cards[id: id] == nil {
            var card = TriageCardFeature.State(id: id, dataEpoch: epoch)
            if let draft = state.drafts.removeValue(forKey: id) {
                card.reply = draft.reply
                card.actions.error = draft.error
            }
            state.cards.append(card)
            started.append(.send(.cards(.element(id: id, action: .screen(.task)))))
        }
        return .merge(started)
    }
}
