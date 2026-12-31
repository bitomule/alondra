// implements: card-reading
import AlondraAttachments
import AlondraContract
import AlondraDesign
import AlondraFeed
import ComposableArchitecture
import Foundation

/// A card opened in full, whatever it is: the sections the daemon sends (content, context,
/// history) and the same actions the card has, pinned at the bottom with the reply field. The text
/// of a document or a plan can be commented block by block; the comments, the reply and the attachments
/// live only while the detail is open and are cleared once the action that carries them is saved
/// on this device; until then, or when it cannot be saved, they stay with the error.
@Reducer
public struct CardDetailFeature: Sendable {
    public init() {}

    @ObservableState
    public struct State: Equatable {
        public var screen: ScreenFeature.State
        public var actions = ActionFeature.State.device()
        public var attachments = AttachmentFeature.State()
        public var content: String?
        public var contentDigest: String?
        public var contentFailed = false
        public var comments: [String: ActionComment] = [:]
        public var reply = ""
        public var composing: Composing?
        public var composition: TriageCardFeature.Composition?
        public var awaitingAttachments = false
        /// What the person filled in the MCP form the card carries, starting from its defaults.
        public var formValues: [String: JSONValue] = [:]
        public var form: RequestedForm?
        /// The map of the task's specs, when changes can be asked for on the card.
        public var specs: SpecMapFeature.State?
        /// A button that offers a choice, open.
        public var choosing: WireAction?
        /// The task the card comes from, while it shows under the card.
        public var askingTask: ScreenFeature.State?
        var observing = false

        public init(key: ViewKey) {
            screen = ScreenFeature.State(key: key)
            actions.handsOff = true
        }

        public var subject: Subject? { Subject(document: screen.document, key: screen.key) }
        public var contentPending: Bool { contentDigest != nil && content == nil && !contentFailed }
        public var markdown: String { content ?? "" }
        public var blocks: [MarkdownBlock] { MarkdownParser.blocks(from: markdown) }
        /// The blocks of one commentable part of the card, anchored as they are in the whole text.
        public func blocks(of part: String) -> [MarkdownBlock]? {
            screen.document.flatMap { CardDetailFeature.blocks(of: part, in: $0, from: blocks) }
        }
        public var sheetAnchors: [SheetAnchor] { screen.document?.sheetAnchors ?? [] }
        public var feedback: [ActionComment] { blocks.compactMap { comments[$0.anchor] } + sheetAnchors.compactMap { comments[$0.id] } }
        public var canComment: Bool { subject?.allActions.contains { $0.comments?.kind == .blocks } == true }
        /// A passage of the text can be tapped: to ask a change on it with the others of the card, or to comment on it.
        public var takesPassages: Bool { requestsChanges || canComment }
        public var requestsChanges: Bool { specs?.canRequest == true }
        /// What the open menu asks: that requests are left unsent, or what its button says.
        public var choiceTitle: String { (specs == nil ? nil : choosing?.description) ?? choosing?.label ?? "" }
        public var hasFeedback: Bool {
            !comments.isEmpty || !reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                || !attachments.entries.isEmpty
        }

        public func isSendable(_ action: WireAction) -> Bool {
            guard action.enabled else { return false }
            let needsFeedback = action.comments != nil || action.id?.hasPrefix("reply:") == true
            return !needsFeedback || hasFeedback
        }
    }

    /// What the detail shows, whether the daemon sent a card or a document revision.
    public struct Subject: Equatable, Sendable {
        /// An action bar shows at most three buttons; the rest go behind "More…".
        static let barLimit = 3
        /// `diff` is the section an older daemon still sends with a pull request; nothing shows it.
        static let hiddenSections: Set<String> = ["card", "actions", "diff"]

        public let card: Card?
        public let title: String
        public let sections: [ViewSection]
        public let buttons: [WireAction]
        public let menu: [WireAction]
        public let replyAction: WireAction?

        init?(document: ViewDocument?, key: ViewKey) {
            guard let document else { return nil }
            let card = document.sections.lazy.flatMap(\.items).compactMap { item -> Card? in
                if case .card(let card) = item { card } else { nil }
            }.first
            self.card = card
            title = card?.title ?? card?.need ?? document.title ?? ""
            sections = document.sections.filter { !Self.hiddenSections.contains($0.id) }
            if let card {
                buttons = card.actions
                menu = card.more
                replyAction = card.reply
            } else {
                let bar = document.sections.flatMap(\.items).flatMap { item -> [WireAction] in
                    if case .actions(let bar) = item { bar.actions } else { [] }
                }
                buttons = Array(bar.prefix(Self.barLimit))
                menu = Array(bar.dropFirst(Self.barLimit))
                replyAction = nil
            }
        }

        public var allActions: [WireAction] { buttons + menu + (replyAction.map { [$0] } ?? []) }

        /// The same button as the card offers it now, whatever revision it was pressed at.
        func offers(_ action: WireAction) -> WireAction? { allActions.offering(action) }
    }

    public struct Composing: Equatable, Identifiable, Sendable {
        public let anchor: String
        public let quote: String
        public var text: String
        public var id: String { anchor }

        public init(anchor: String, quote: String, text: String) {
            self.anchor = anchor
            self.quote = quote
            self.text = text
        }
    }

    public enum Action {
        case task, disappeared
        case screen(ScreenFeature.Action)
        case actions(ActionFeature.Action)
        case attachments(AttachmentFeature.Action)
        case contentLoaded(digest: String?, String)
        case contentFailed
        case blockTapped(anchor: String, quote: String)
        case composingChanged(String)
        case commentSaved
        case commentDeleted
        case commentCancelled
        case replyChanged(String)
        case formChanged([String: JSONValue])
        case actionTapped(WireAction)
        case menuOptionPicked(WireAction, optionID: String)
        case reasonChanged(String)
        case noteChanged(String)
        case compositionConfirmed
        case compositionCancelled
        case menuClosed
        case specs(SpecMapFeature.Action)
        case opened(ViewKey)
        /// The card as it is after the daemon did what was asked, with the button that waited for it.
        case cardReloaded(ViewDocument?, held: WireAction?)
        case submit
        case askingTaskShown
        case askingTask(ScreenFeature.Action)
        case delegate(Delegate)

        @CasePathable
        public enum Delegate: Equatable, Sendable {
            case open(ViewKey)
            case handOff(ActionRequest)
            /// The card no longer waits for the user: the screen leaves, saying why.
            case settled(String)
        }
    }

    @Dependency(\.viewsClient) var viewsClient
    @Dependency(\.dismiss) var dismiss
    @Dependency(\.continuousClock) var clock
    private enum CancelID: Hashable { case reload(String) }

    public var body: some ReducerOf<Self> {
        Scope(state: \.screen, action: \.screen) { ScreenFeature() }
        Scope(state: \.actions, action: \.actions) { ActionFeature() }
        Scope(state: \.attachments, action: \.attachments) { AttachmentFeature() }
        Reduce { state, action in
            switch action {
            case .task:
                guard !state.observing else { return .none }
                state.observing = true
                return .send(.screen(.task))
            case .disappeared:
                guard state.specs?.isCovered != true else { return .none }
                state.observing = false
                return .merge(.send(.screen(.stop)), state.specs == nil ? .none : .send(.specs(.stop)),
                              state.askingTask == nil ? .none : .send(.askingTask(.stop)))
            case .screen(.loaded(let document)):
                guard document.key == state.screen.key.rawValue else { return .none }
                if let why = document.settledNotice {
                    return .merge(.send(.delegate(.settled(why))), .run { [dismiss] _ in await dismiss() })
                }
                state.actions.dataEpoch = document.dataEpoch
                let specs = state.specs.follow(document, client: .ios).map(Action.specs)
                if let form = state.subject?.card?.form, form != state.form {
                    state.form = form
                    state.formValues = form.initialValues
                }
                if let inline = Self.commentableText(of: document) {
                    state.content = inline
                    state.contentDigest = nil
                    state.contentFailed = false
                    return specs
                }
                return .merge(specs, fetchContent(of: document, state: &state))
            case .specs(.delegate(.refreshed)), .specs(.delegate(.changed)):
                return reload(state)
            case .specs(.delegate(.resume(let action, _))):
                return reload(state, held: action)
            case .cardReloaded(let document, let held):
                let shown = document.map { Effect<Action>.send(.screen(.loaded($0))) } ?? .none
                let offered = Subject(document: document ?? state.screen.document, key: state.screen.key).flatMap { card in held.flatMap(card.offers) }
                return .concatenate(shown, offered.map { .send(.actionTapped($0)) } ?? .none)
            case .specs:
                return .none
            case .askingTaskShown:
                guard let key = state.subject?.card?.askingTask else { return .none }
                if state.askingTask?.key != key { state.askingTask = ScreenFeature.State(key: key) }
                return .send(.askingTask(.task))
            case .screen, .askingTask, .delegate:
                return .none
            case .opened(let key):
                if let specs = state.specs, specs.isRead, specs.key == key { return .send(.specs(.nodeOpened(specs.map.selected))) }
                return .send(.delegate(.open(key)))
            case .contentLoaded(let digest, let text):
                guard digest == state.contentDigest else { return .none }
                state.content = text
                state.contentFailed = false
                return .none
            case .contentFailed:
                state.contentFailed = true
                return .none
            case .blockTapped(_, let quote) where state.requestsChanges:
                return .send(.specs(.passageTapped(quote)))
            case .blockTapped(let anchor, let quote):
                state.composing = Composing(anchor: anchor, quote: quote, text: state.comments[anchor]?.text ?? "")
                return .none
            case .composingChanged(let text):
                state.composing?.text = text
                return .none
            case .commentSaved:
                guard let composing = state.composing else { return .none }
                state.composing = nil
                let text = composing.text.trimmingCharacters(in: .whitespacesAndNewlines)
                state.comments[composing.anchor] = text.isEmpty ? nil
                    : ActionComment(anchor: composing.anchor, text: text, quote: composing.quote)
                return .none
            case .commentDeleted:
                guard let composing = state.composing else { return .none }
                state.composing = nil
                state.comments[composing.anchor] = nil
                return .none
            case .commentCancelled:
                state.composing = nil
                return .none
            case .replyChanged(let text):
                state.reply = text
                return .none
            case .formChanged(let values):
                state.formValues = values
                return .none
            case .actionTapped(let action):
                let field = action == state.subject?.replyAction
                if !field, case .view(let key) = action.link {
                    return .send(.opened(ViewKey(rawValue: key)))
                }
                guard field || action.link == nil, state.isSendable(action) else { return .none }
                if state.specs?.requests.isSettled == false { return .send(.specs(.hold(action, text: nil))) }
                if action.presentation == .menu, !action.options.isEmpty {
                    state.choosing = action
                    return .none
                }
                if action.comments == nil, action != state.subject?.replyAction, TriageCardFeature.asksForWords(action) {
                    state.composition = TriageCardFeature.Composition(action: action)
                    return .none
                }
                return .concatenate(
                    .send(.actions(.present(action))),
                    state.form.map { .send(.actions(.formFilled($0, state.formValues))) } ?? .none,
                    .send(.actions(.commentsChanged(state.feedback))),
                    .send(.actions(.textChanged(state.reply))),
                    .send(.submit)
                )
            case .menuClosed:
                state.choosing = nil
                return .none
            case .menuOptionPicked(let action, let optionID):
                state.choosing = nil
                return .concatenate(
                    .send(.actions(.present(action))), .send(.actions(.chooseOption(optionID))), .send(.submit)
                )
            case .reasonChanged(let reason):
                state.composition?.reason = reason
                return .none
            case .noteChanged(let note):
                state.composition?.note = note
                return .none
            case .compositionCancelled:
                state.composition = nil
                return .none
            case .compositionConfirmed:
                guard let composition = state.composition, composition.canSend else { return .none }
                state.composition = nil
                return .concatenate(
                    .send(.actions(.present(composition.action))),
                    composition.reason.map { .send(.actions(.chooseOption($0))) } ?? .none,
                    composition.note.isEmpty ? .none : .send(.actions(.textChanged(composition.note))),
                    .send(.submit)
                )
            case .submit:
                guard state.actions.action != nil else { return .none }
                guard state.attachments.canPrepareSubmission else {
                    state.actions.error = state.attachments.importError
                    return .none
                }
                if !state.attachments.allReady {
                    state.awaitingAttachments = true
                    return .send(.attachments(.prepareForSubmission))
                }
                state.awaitingAttachments = false
                return .concatenate(
                    .send(.actions(.attachmentsChanged(state.attachments.storedIDs))),
                    .send(.actions(.submit))
                )
            case .attachments:
                guard state.awaitingAttachments else { return .none }
                if let failure = state.attachments.failedUploadMessage {
                    state.awaitingAttachments = false
                    state.actions.error = failure
                    return .none
                }
                return state.attachments.allReady ? .send(.submit) : .none
            case .actions(.sent(let request)):
                state.comments = [:]
                state.reply = ""
                return .merge(.send(.delegate(.handOff(request))), .run { [dismiss] _ in await dismiss() })
            case .actions:
                return .none
            }
        }
        .ifLet(\.specs, action: \.specs) { SpecMapFeature() }
        .ifLet(\.askingTask, action: \.askingTask) { ScreenFeature() }
    }

    private func reload(_ state: State, held: WireAction? = nil) -> Effect<Action> {
        .run { [viewsClient, key = state.screen.key] send in
            let fetch = try? await viewsClient.load(key, nil)
            guard !Task.isCancelled else { return }
            if case .document(let document)? = fetch { await send(.cardReloaded(document, held: held)) }
            else { await send(.cardReloaded(nil, held: held)) }
        }
        .cancellable(id: CancelID.reload(state.screen.key.rawValue), cancelInFlight: true)
    }

    /// The text a card carries itself, such as a plan Claude Code holds, when it can be commented on.
    static func commentableText(of document: ViewDocument) -> String? {
        let parts = commentableParts(of: document)
        return parts.isEmpty ? nil : parts.joined(separator: "\n\n")
    }

    static func blocks(of part: String, in document: ViewDocument, from blocks: [MarkdownBlock]) -> [MarkdownBlock]? {
        var before = 0
        for text in commentableParts(of: document) {
            let count = MarkdownParser.blocks(from: text).count
            if text == part { return Array(blocks.dropFirst(before).prefix(count)) }
            before += count
        }
        return nil
    }

    static func commentableParts(of document: ViewDocument) -> [String] {
        document.sections.flatMap(\.items).compactMap { item -> String? in
            if case .markdown(let markdown) = item, markdown.commentable { markdown.text } else { nil }
        }
    }

    private func fetchContent(of document: ViewDocument, state: inout State) -> Effect<Action> {
        guard let reference = document.sections.lazy.flatMap(\.items).compactMap({ item -> ContentRef? in
            if case .contentRef(let reference) = item, reference.kind == .document { reference } else { nil }
        }).first, reference.digest != state.contentDigest || state.contentFailed else { return .none }
        state.contentDigest = reference.digest
        state.content = nil
        state.contentFailed = false
        return .run { [viewsClient] send in
            do { await send(.contentLoaded(digest: reference.digest, try await viewsClient.fetchContent(reference))) }
            catch is CancellationError { return }
            catch { await send(.contentFailed) }
        }
    }
}

public extension CardDetailFeature.State {
    var askingTaskDetail: TaskDetail? { askingTask?.document.map(TaskDetail.init(document:)) }
}

public extension Card {
    /// The task this card comes from.
    var askingTask: ViewKey? {
        context.lazy.compactMap { line -> ViewKey? in
            guard case .view(let key)? = line.link, key.hasPrefix("task:") else { return nil }
            return ViewKey(rawValue: key)
        }.first
    }
}

extension Collection where Element == WireAction {
    /// The one that does the same as `action`. A merge that asks first about the requests not sent
    /// holds its method in its choices.
    func offering(_ action: WireAction) -> WireAction? {
        let same = filter { $0.standing == action.standing }
        return same.first { $0.optionId == action.optionId } ?? same.first { $0.presentation == .menu }
    }
}
