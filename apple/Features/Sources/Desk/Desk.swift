// implements: iphone-duo
// implements: phone-connection/measurements
import AlondraContract
import ComposableArchitecture
import Foundation

/// The workspace with room for a list beside what is open. It opens the same screens as the tabs, on
/// the same stacks, so changing the arrangement keeps what is open and what was written on it; and
/// something is always open: the card in front, else the task in progress.
enum Desk {
    static func arrange(_ arrangement: DeskArrangement, _ state: inout AppFeature.State) -> Effect<AppFeature.Action> {
        let previous = state.arrangement
        guard previous != arrangement else { return .none }
        state.arrangement = arrangement
        if arrangement == .stack {
            backToStack(&state)
            return .send(.triage(.queueListed(false)))
        }
        return previous == .stack ? .send(.triage(.queueListed(true))) : .none
    }

    static func open(_ key: ViewKey, _ state: inout AppFeature.State) {
        state.deskFiller = nil
        if let card = key.cardID {
            state.tab = .inbox
            keepReply(&state)
            state.inboxPath.removeAll()
            state.triage.bring(card)
            openCard(card, &state)
        } else if key.rawValue.hasPrefix("new_request") {
            state.tab = .newRequest
            state.newRequestPath.removeAll()
        } else if let route = DetailRoute.State(key: key, owner: "ios.tasks.0") {
            state.tab = .tasks
            state.tasksPath.removeAll()
            state.tasksPath.append(route)
        }
    }

    static func back(_ state: inout AppFeature.State) {
        switch state.tab {
        case .inbox: if state.inboxPath.count > 1 { state.inboxPath.removeLast() }
        case .tasks: if state.tasksPath.count > 1 { state.tasksPath.removeLast() }
        case .newRequest: if !state.newRequestPath.isEmpty { state.newRequestPath.removeLast() }
        }
    }

    /// A card answered or settled from its own screen leaves before the queue drops it: it is not opened again meanwhile.
    ///
    /// It is closed here because it cannot count on closing itself: a card opened as the queue loaded
    /// loses its way out when the view that loaded the queue goes, as it does when the phone folds.
    static func leave(_ id: StackElementID, after route: DetailRoute.Action, _ state: inout AppFeature.State) {
        switch route.delegate {
        case .handOff?, .completed?:
            if let card = state.inboxPath[id: id]?.key.cardID { state.deskLeft.insert(card) }
        default: break
        }
        if route.closesItsScreen { state.inboxPath.pop(from: id) }
    }

    static func follow(_ action: AppFeature.Action, _ state: inout AppFeature.State) {
        if case .triage(.handedOff(_, cardID: let card)) = action { state.deskLeft.remove(card) }
    }

    static func settle(_ state: inout AppFeature.State) {
        guard state.arrangement != .stack else { return }
        state.deskLeft.formIntersection(state.triage.orderedIDs)
        switch state.tab {
        case .inbox: settleInbox(&state)
        case .tasks:
            if state.tasksPath.isEmpty, let task = state.tasks.board?.taskToShow { push(task, onto: &state.tasksPath) }
        case .newRequest: break
        }
    }

    private static func settleInbox(_ state: inout AppFeature.State) {
        let next = nextCard(state)
        if next != nil, let filler = state.deskFiller, state.inboxPath.ids.last == filler, !state.inboxPath.isWriting(filler) {
            state.inboxPath.removeAll()
        }
        guard state.inboxPath.isEmpty else { return }
        state.deskFiller = nil
        if let next {
            state.triage.bring(next)
            openCard(next, &state)
        } else if state.triage.screen.document != nil, let task = state.tasks.board?.taskToShow {
            push(task, onto: &state.inboxPath)
            state.deskFiller = state.inboxPath.ids.last
        }
    }

    private static func nextCard(_ state: AppFeature.State) -> String? {
        let ids = state.triage.orderedIDs
        let turned = ids.dropFirst(state.triage.index) + ids.prefix(state.triage.index)
        return turned.first { !state.deskLeft.contains($0) }
    }

    private static func push(_ key: ViewKey, onto path: inout StackState<DetailRoute.State>) {
        if let route = DetailRoute.State(key: key, owner: "ios.desk.0") { path.append(route) }
    }

    /// The card as the queue already holds it, so it shows at once with what was written on it.
    private static func openCard(_ id: String, _ state: inout AppFeature.State) {
        guard var route = DetailRoute.State(key: .card(id), owner: "ios.detail.0") else { return }
        if case .cardDetail(var detail) = route, let card = state.triage.cards[id: id] {
            detail.reply = card.reply
            detail.actions.error = card.actions.error
            if let document = card.screen.document, document.settledNotice == nil {
                detail.screen.document = document
                detail.screen.phase = .loaded
            }
            route = .cardDetail(detail)
        }
        state.inboxPath.append(route)
    }

    private static func keepReply(_ state: inout AppFeature.State) {
        guard case .cardDetail(let detail)? = state.inboxPath.first, let card = detail.screen.key.cardID else { return }
        state.triage.cards[id: card]?.reply = detail.reply
    }

    /// The card that was open goes to the front of the stack. One with comments, files or a form
    /// started stays open on its own screen, which is what holds them.
    private static func backToStack(_ state: inout AppFeature.State) {
        if let filler = state.deskFiller, state.inboxPath.ids.last == filler, !state.inboxPath.isWriting(filler) {
            state.inboxPath.removeAll()
        }
        state.deskFiller = nil
        state.deskLeft = []
        guard state.inboxPath.count == 1, let route = state.inboxPath.first, let card = route.key.cardID,
              state.triage.orderedIDs.contains(card), !route.holdsWork else { return }
        keepReply(&state)
        state.triage.bring(card)
        state.inboxPath.removeAll()
    }
}

public extension AppFeature.State {
    /// The row of the list that what is open belongs to; nil while nothing is.
    var deskSelection: ViewKey? {
        switch tab {
        case .inbox: inboxPath.first?.key
        case .tasks: tasksPath.first?.key
        case .newRequest: nil
        }
    }

    /// The screen open beside the list: the last one on the stack of the current tab.
    var openScreen: StackElementID? { openPath.ids.last }

    /// What is open beside the list; nil until something is.
    var openKey: ViewKey? { openPath.last?.key ?? (tab == .newRequest ? newRequest.screen.key : nil) }

    /// Whether what is open was opened from another screen beside the list.
    var canGoBack: Bool { openPath.count > (tab == .newRequest ? 0 : 1) }

    private var openPath: StackState<DetailRoute.State> {
        switch tab {
        case .inbox: inboxPath
        case .tasks: tasksPath
        case .newRequest: newRequestPath
        }
    }

    /// With no screen to open beside the list, a new request takes its place.
    var deskOffersNewRequest: Bool { openScreen == nil && !deskIsLoading }

    /// Whether the list and what goes beside it are still on their way, as opposed to having nothing in them.
    var deskIsLoading: Bool {
        switch tab {
        case .inbox: triage.screen.document == nil || tasks.board == nil
        case .tasks: tasks.board == nil
        case .newRequest: false
        }
    }
}

public extension DetailRoute.State {
    /// Whether the person answers it with buttons and words, which can go apart from its text.
    var takesAnswers: Bool {
        switch self {
        case .cardDetail(let card): Self.hasAnswers(card.screen)
        case .prReview(let review): Self.hasAnswers(review.screen)
        default: false
        }
    }

    private static func hasAnswers(_ screen: ScreenFeature.State) -> Bool {
        if screen.document != nil { return true }
        return switch screen.phase {
        case .missing, .failed: false
        case .loading, .loaded: true
        }
    }
}

public extension ViewKey {
    /// The card a key opens, whether by its own view or by the pull request it is about.
    var cardID: String? {
        ["card:", "pull_request:"].first { rawValue.hasPrefix($0) }.map { String(rawValue.dropFirst($0.count)) }
    }
}

private extension TasksBoard {
    /// The task worth showing when nothing else is open: the one at work, else the first.
    var taskToShow: ViewKey? {
        let lines = active.requests.flatMap(\.tasks).filter { !$0.isWait && !$0.isChain }
        let keys = { (lines: [Line]) in
            lines.lazy.compactMap { line -> ViewKey? in
                guard case .view(let key)? = line.link, key.hasPrefix("task:") else { return nil }
                return ViewKey(rawValue: key)
            }.first
        }
        return keys(lines.filter { $0.icon == .mission }) ?? keys(lines)
    }
}

private extension StackState where Element == DetailRoute.State {
    func isWriting(_ id: StackElementID) -> Bool {
        if case .taskDetail(let task)? = self[id: id] { task.canSend } else { false }
    }
}

private extension DetailRoute.Action {
    /// Whether the screen that sent it is done and leaves with it.
    var closesItsScreen: Bool {
        switch self {
        case .cardDetail(.delegate(.settled)), .cardDetail(.delegate(.handOff)), .prReview(.delegate(.handOff)): true
        default: false
        }
    }
}

private extension DetailRoute.State {
    var holdsWork: Bool {
        switch self {
        case .cardDetail(let card):
            !card.comments.isEmpty || !card.attachments.entries.isEmpty || card.composing != nil || card.composition != nil
                || (card.form != nil && card.formValues != card.form?.initialValues)
        case .prReview(let review): review.isComposing
        default: true
        }
    }
}
