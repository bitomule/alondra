// implements: phone-connection
// implements: task-lists
import AlondraContract
import AlondraDesign
import Foundation
import ComposableArchitecture
import AlondraFeed

/// What the content sheet draws: a fetched document is Markdown, so its links open and its images show.
public enum MacContent: Equatable, Sendable {
    case markdown([MarkdownSegment])
    case text(String)
}

/// Per-window navigation and disclosure state. The service graph remains the sole
/// owner of snapshots, drafts and mutations.
@Reducer
public struct MacPresentationFeature: Sendable {
    public init() {}
    public enum Selection: Hashable { case viewKey(String) }
    @ObservableState
    public struct State: Equatable {
        public init() {}
        public var selection: Selection?
        public var query = ""
        @Shared(.appStorage("tasksExpanded")) public var tasksExpanded = true
        @Shared(.appStorage("collapsedProjects")) public var collapsedProjectsRaw = ""
        @Shared(.appStorage("toggledTaskGroups")) public var toggledTaskGroupsRaw = ""
        public var collapsedProjects: Set<String> { Set(collapsedProjectsRaw.split(separator: "\n").map(String.init)) }
        public var toggledTaskGroups: Set<String> { Set(toggledTaskGroupsRaw.split(separator: "\n").map(String.init)) }
        public var smartMatches: Set<String>?
        public var smartStatus = ""
        public var searchRevision: UInt64 = 0
        public var sidebarDocument: ViewDocument?
        public var detailDocument: ViewDocument?
        /// Folded sections of the detail view the user opened, and the rows they were sent when opened.
        public var openSections: Set<String> = []
        public var sectionPages: [String: SectionPage] = [:]
        /// The sections whose next rows the user asked for.
        var sectionsWantingMore: Set<String> = []
        public var selectedViewKey: String?
        /// Cards that arrived while another card was selected and have not been opened yet, in the sidebar's order.
        public var arrivals: [String] = []
        public var viewError: String?
        public var actionFeature = ActionFeature.State(dataEpoch: "", client: .mac, lang: "en")
        public var actionPresented = false
        public var actionTarget: String?
        public var optimistic = Optimistic()
        /// The map of the task's specs: the one in the detail, or the one of the card in it.
        public var specs: SpecMapFeature.State?
        /// A button of a card about specs that offers a choice, open.
        public var choosing: WireAction?
        /// What the person wrote on parts of the sheets of the card they read, by the part it is anchored to.
        public var sheetComments: [String: ActionComment] = [:]
        public var composingSheetComment: SheetComposing?
        /// The passages of one part of the card's text that can be commented on, where no spec map takes a change instead.
        public func passages(of part: String) -> [MarkdownBlock]? {
            guard specs?.canRequest != true, let document = detailDocument,
                  CardDetailFeature.Subject(document: document, key: ViewKey(rawValue: document.key))?.allActions.contains(where: { $0.comments?.kind == .blocks }) == true
            else { return nil }
            return CardDetailFeature.blocks(of: part, in: document, from: commentableBlocks)
        }
        private var commentableBlocks: [MarkdownBlock] {
            detailDocument.flatMap(CardDetailFeature.commentableText).map(MarkdownParser.blocks) ?? []
        }
        /// What was written on the card, in the order it reads.
        var writtenComments: [ActionComment] {
            let order = Dictionary(commentableBlocks.enumerated().map { ($1.anchor, $0) }, uniquingKeysWith: { first, _ in first })
            return sheetComments.values.sorted { (order[$0.anchor] ?? order.count, $0.anchor) < (order[$1.anchor] ?? order.count, $1.anchor) }
        }
        /// What the person edited in the specs of a plan that the Mac has not confirmed yet.
        @Shared(.inMemory("specEdits")) public var specEdits = SpecEdits()
        /// Requests that went out without an answer, by action: pressing the same again resends them.
        public var unsure: [String: ActionRequest] = [:]
        /// Why the daemon did not take a card's answer, by card, shown when the card is listed again.
        public var returnReasons: [String: String] = [:]
        /// What the person wrote on a card whose answer did not go, by card, written again in its field.
        public var returnedTexts: [String: ReturnedText] = [:]
        /// What was written on cards the Mac no longer has.
        public var unsent = UnsentTexts()
        /// Cards whose answer the daemon did not take, by that command, until its reason arrives.
        public var returning: [String: String] = [:]
        /// Cards answered on this Mac whose answer has not reached the daemon yet, also after a relaunch.
        public var undelivered: Set<String> = []
        /// Whether the sidebar leaves a row out: answered here and not yet given back by the daemon.
        public func hides(_ id: String) -> Bool { optimistic.hides(id, undelivered: undelivered) }
        /// Whether a section of a view is left out; clearing ended work empties both of its groups, whichever header asked.
        public func hidesSection(_ id: String) -> Bool {
            let ended = ["finished", "cancelled"]
            return ended.contains(id) ? ended.contains(where: hides) : hides(id)
        }
        public var activeForm: AlondraContract.Form?
        public var pickerFieldID: String?
        public var pickerDocument: ViewDocument?
        public var pickerQuery = ""
        public var pickerLoading = false
        public var pickerError: String?
        public var contentTitle = ""
        public var contentBody = ""
        public var contentKind: ContentKind?
        public var contentLoading = false
        public var contentError: String?
        public var contentPresented = false
        public var contentDigest: String?
        public var contentShown: MacContent {
            switch contentKind {
            case .document: return .markdown(MarkdownParser.segments(from: contentBody))
            case .diff, .file, nil: return .text(contentBody)
            }
        }
        public var newRequest = NewRequestFeature.State(client: .mac)
        @Presents public var mcpSignIn: McpSignInFeature.State?
        /// Why Reconnect on a card did not go, until the person reads it.
        public var mcpNotice: WorkspaceNotice.Event?

        private var terms: [Substring] { query.lowercased().split(separator: " ") }
        public func projectExpanded(_ name: String) -> Bool { !query.isEmpty || !collapsedProjects.contains(name) }
        public func rowExpanded(_ id: String, defaultExpanded: Bool = true) -> Bool {
            !toggledTaskGroups.contains(id) ? defaultExpanded : !defaultExpanded
        }
        public func matches(_ text: String) -> Bool {
            let haystack = text.lowercased()
            return terms.allSatisfy { haystack.contains($0) }
        }
    }
    /// A comment on a part of a sheet while it is written.
    public struct SheetComposing: Equatable, Sendable {
        public let anchor: SheetAnchor
        public var text: String
    }

    public enum Action {
        case select(Selection?)
        case queryChanged(String)
        case searchRequested
        case searchStarted(UInt64)
        case searchFinished(UInt64, ViewFetch?)
        case disappeared
        case tasksExpanded(Bool)
        case rowExpanded(String, defaultExpanded: Bool, expanded: Bool)
        case sidebarSectionExpanded(String, Bool)
        case appeared
        /// The Mac answers again: whatever failed to load is asked for now.
        case reconnected
        case viewsStale([String])
        case viewsReset
        case viewLoaded(String, ViewFetch)
        case viewFailed(String, String)
        case sectionToggled(ViewSection)
        case sectionMore(String)
        case sectionLoaded(String, of: String, SectionPage?)
        case sectionFailed(String, of: String, String)
        /// The selected card no longer waits for the user: it is never shown, and the window says why.
        case settled(String)
        case beginViewAction(AlondraContract.Action, target: String? = nil)
        case menuOptionPicked(AlondraContract.Action, optionID: String)
        case menuClosed
        case specs(SpecMapFeature.Action)
        /// A button held for the answer to a requested change, once the card says what it offers now.
        case heldPressed(AlondraContract.Action, text: String?)
        case sendReply(AlondraContract.Action, text: String)
        /// The option that accepts a card's MCP form, sent with what the person filled in.
        case sendForm(AlondraContract.Action, RequestedForm, content: [String: JSONValue])
        case beginViewForm(AlondraContract.Form)
        case reloadForm(String, JSONValue)
        case pickerOpened(String, String), pickerQueryChanged(String), pickerLoaded(ViewFetch), pickerFailed(String)
        case pickerSelected(String), pickerClosed
        case contentRequested(AlondraContract.ContentRef)
        case contentLoaded(AlondraContract.ContentRef, String)
        case contentFailed(String)
        case contentPresented(Bool)
        case actionPresented(Bool)
        case action(ActionFeature.Action)
        /// The person chose a part of a plan's specs to edit: its form opens over the list of them.
        case editSpec(String)
        case specEditOverdue(String)
        case sheetCommentRequested(SheetAnchor)
        case sheetCommentChanged(String)
        case sheetCommentSaved
        case sheetCommentDeleted
        case sheetCommentCancelled
        case undeliveredChanged(Set<String>)
        /// The daemon has not confirmed the answer to this card in time: it waits again.
        case answerOverdue(String)
        /// An answer has not reached the daemon in time, so its card waits again: the sentence to show.
        case answerNotConfirmed(String)
        case newRequest(NewRequestFeature.Action)
        /// Connect on the card of the tasks that wait for an MCP server.
        case mcpSignInRequested(card: String, server: String)
        case mcpReconnectRequested(card: String)
        /// An answer no window was following came back: its text returns to its card, or is kept apart.
        case answerReturned(ReturnedAnswer)
        /// The card a text was going to does not wait either.
        case replacementGone(String)
        case unsentClosed(String)
        case mcpReconnected(McpSignInFeature.Failure?)
        case mcpNoticeDismissed
        case mcpSignIn(PresentationAction<McpSignInFeature.Action>)
    }
    @Dependency(\.continuousClock) var clock
    @Dependency(\.mcpSignIn) var mcpSignIn
    @Dependency(\.viewsClient) var viewsClient
    private enum CancelID: Hashable { case search, picker, undelivered, returned, replacement(String), confirmation(String), specEdit(String), section(String) }
    public var body: some ReducerOf<Self> {
        Reduce { state, action in
            switch action {
            case let .beginViewAction(action, _) where state.specs?.requests.isSettled == false:
                return .send(.specs(.hold(action, text: nil)))
            case let .sendReply(action, text) where state.specs?.requests.isSettled == false:
                return .send(.specs(.hold(action, text: text)))
            case let .beginViewAction(action, _) where state.specs != nil && action.presentation == .menu && !action.options.isEmpty:
                state.choosing = action
                return .none
            case .menuClosed:
                state.choosing = nil
                return .none
            case let .menuOptionPicked(action, optionID):
                state.choosing = nil
                guard let document = state.detailDocument else { return .none }
                let lang = Locale.preferredLanguages.first?.lowercased().hasPrefix("es") == true ? "es" : "en"
                state.actionFeature = ActionFeature.State(dataEpoch: document.dataEpoch, client: .mac, lang: lang)
                state.actionFeature.unsure = action.id.flatMap { state.unsure[$0] }
                state.activeForm = nil
                state.actionTarget = state.selectedViewKey.flatMap(Self.cardID)
                state.actionPresented = false
                return .concatenate(.send(.action(.present(action))), .send(.action(.chooseOption(optionID))), .send(.action(.submit)))
            case .specs(.delegate(.refreshed(let document))):
                guard document.key == state.selectedViewKey else { return reloadDetail(state) }
                state.detailDocument = document
                return .send(.viewLoaded(document.key, .document(document)))
            case .specs(.delegate(.changed)):
                return reloadDetail(state)
            case .specs(.delegate(.open)):
                guard let key = state.specs?.key.rawValue, key != state.selectedViewKey else { return .none }
                return .send(.select(.viewKey(key)))
            case .specs(.delegate(.resume(let action, let text))):
                return .concatenate(reloadDetail(state), .send(.heldPressed(action, text: text)))
            case .heldPressed(let action, let text):
                guard let offered = state.detailDocument?.cardActions.offering(action) else { return .none }
                return .send(text.map { .sendReply(offered, text: $0) } ?? .beginViewAction(offered))
            case .specs: return .none
            case let .beginViewAction(action, target):
                guard let document = state.detailDocument ?? state.sidebarDocument else { return .none }
                let lang = Locale.preferredLanguages.first?.lowercased().hasPrefix("es") == true ? "es" : "en"
                state.actionFeature = ActionFeature.State(dataEpoch: document.dataEpoch, client: .mac, lang: lang)
                state.actionFeature.unsure = action.id.flatMap { state.unsure[$0] }
                state.activeForm = nil
                state.actionTarget = target ?? state.selectedViewKey.flatMap(Self.cardID)
                state.actionPresented = !action.sendsWithoutAsking
                if action.sendsWithoutAsking {
                    return .concatenate(.send(.action(.present(action))), .send(.action(.submit)))
                }
                if action.comments != nil, !state.sheetComments.isEmpty {
                    return .concatenate(.send(.action(.present(action))), .send(.action(.commentsChanged(state.writtenComments))))
                }
                return .send(.action(.present(action)))
            case let .sendReply(action, text):
                guard let document = state.detailDocument ?? state.sidebarDocument else { return .none }
                let lang = Locale.preferredLanguages.first?.lowercased().hasPrefix("es") == true ? "es" : "en"
                state.actionFeature = ActionFeature.State(dataEpoch: document.dataEpoch, client: .mac, lang: lang)
                state.actionFeature.unsure = action.id.flatMap { state.unsure[$0] }
                state.activeForm = nil
                state.actionTarget = state.selectedViewKey.flatMap(Self.cardID)
                if action.comments != nil {
                    state.actionPresented = true
                    return .concatenate(.send(.action(.present(action))), .send(.action(.textChanged(text))), .send(.action(.commentsChanged(state.writtenComments))))
                }
                state.actionPresented = false
                return .concatenate(.send(.action(.present(action))), .send(.action(.textChanged(text))), .send(.action(.submit)))
            case let .sendForm(action, form, content):
                guard let document = state.detailDocument ?? state.sidebarDocument else { return .none }
                let lang = Locale.preferredLanguages.first?.lowercased().hasPrefix("es") == true ? "es" : "en"
                state.actionFeature = ActionFeature.State(dataEpoch: document.dataEpoch, client: .mac, lang: lang)
                state.actionFeature.unsure = action.id.flatMap { state.unsure[$0] }
                state.activeForm = nil
                state.actionTarget = state.selectedViewKey.flatMap(Self.cardID)
                state.actionPresented = false
                return .concatenate(.send(.action(.present(action))), .send(.action(.formFilled(form, content))), .send(.action(.submit)))
            case .beginViewForm(let form):
                guard let document = state.detailDocument ?? state.sidebarDocument else { return .none }
                let lang = Locale.preferredLanguages.first?.lowercased().hasPrefix("es") == true ? "es" : "en"
                state.actionFeature = ActionFeature.State(dataEpoch: document.dataEpoch, client: .mac, lang: lang)
                state.activeForm = form
                state.actionTarget = nil
                state.actionPresented = true
                let requiresAttachments = form.fields.contains { if case .attachments = $0.kind { true } else { false } }
                return .send(.action(.presentForm(form.submit, form.initialValues, requiresAttachments: requiresAttachments, modelFields: form.modelFields)))
            case .reloadForm(let fieldID, let value):
                guard fieldID == "project", case let .string(project) = value,
                      let key = state.selectedViewKey else { return .none }
                let next: ViewKey
                if key.hasPrefix("new_request") { next = .newRequest(project: project) }
                else if let form = ViewKey(rawValue: key).newScheduleForm(project: project) { next = form }
                else { return .none }
                guard next.rawValue != key else { return .none }
                state.selectedViewKey = next.rawValue
                return loadAndOpenView(next.rawValue, visibleKeys: visibleViewKeys(state))
            case .pickerOpened(let fieldID, let source):
                guard source == "issue_picker" else { return .none }
                state.pickerFieldID = fieldID
                state.pickerDocument = nil
                state.pickerQuery = ""
                state.pickerLoading = true
                state.pickerError = nil
                return loadPicker(query: "")
            case .pickerQueryChanged(let query):
                guard state.pickerFieldID != nil else { return .none }
                state.pickerQuery = query
                state.pickerLoading = true
                return .run { [clock, viewsClient] send in
                    do {
                        try await clock.sleep(for: .milliseconds(250))
                        await send(.pickerLoaded(try await viewsClient.load(.issuePicker(query: query), nil)))
                    } catch is CancellationError { return }
                    catch { await send(.pickerFailed(String(localized: "Couldn’t load this from your Mac. Try again."))) }
                }.cancellable(id: CancelID.picker, cancelInFlight: true)
            case .pickerLoaded(.document(let document)):
                guard state.pickerFieldID != nil else { return .none }
                state.pickerDocument = document
                state.pickerLoading = false
                state.pickerError = nil
            case .pickerLoaded(.unchanged): state.pickerLoading = false
            case .pickerFailed(let message):
                state.pickerLoading = false
                state.pickerError = message
            case .pickerSelected(let value):
                guard let fieldID = state.pickerFieldID else { return .none }
                state.actionFeature.fields[fieldID] = .string(value)
                state.pickerFieldID = nil
                state.pickerDocument = nil
                return .cancel(id: CancelID.picker)
            case .pickerClosed:
                state.pickerFieldID = nil
                state.pickerDocument = nil
                return .cancel(id: CancelID.picker)
            case .contentRequested(let content):
                guard content.kind != .diff else { return .none }
                state.contentDigest = content.digest ?? content.fetch
                state.contentTitle = content.title
                state.contentKind = content.kind
                state.contentBody = ""
                state.contentError = nil
                state.contentLoading = true
                state.contentPresented = true
                return .run { [viewsClient] send in
                    do { await send(.contentLoaded(content, try await viewsClient.fetchContent(content))) }
                    catch { await send(.contentFailed(String(localized: "Couldn’t load this from your Mac. Try again."))) }
                }
            case let .contentLoaded(content, body):
                state.contentTitle = content.title
                state.contentKind = content.kind
                state.contentBody = body
                state.contentLoading = false
                state.contentError = nil
            case .contentFailed(let message):
                state.contentLoading = false
                state.contentError = message
            case .contentPresented(let value):
                state.contentPresented = value
            case .actionPresented(let value):
                state.actionPresented = value
                if !value {
                    if !state.actionFeature.inFlight { state.actionFeature.action = nil }
                    state.activeForm = nil
                    state.actionTarget = nil
                }
            case .sheetCommentRequested(let anchor):
                state.composingSheetComment = SheetComposing(anchor: anchor, text: state.sheetComments[anchor.id]?.text ?? "")
                return .none
            case .sheetCommentChanged(let text):
                state.composingSheetComment?.text = text
                return .none
            case .sheetCommentSaved:
                guard let composing = state.composingSheetComment else { return .none }
                state.composingSheetComment = nil
                let text = composing.text.trimmingCharacters(in: .whitespacesAndNewlines)
                state.sheetComments[composing.anchor.id] = text.isEmpty ? nil : ActionComment(anchor: composing.anchor.id, text: text, quote: composing.anchor.quote)
                return .none
            case .sheetCommentDeleted:
                if let composing = state.composingSheetComment { state.sheetComments[composing.anchor.id] = nil }
                state.composingSheetComment = nil
                return .none
            case .sheetCommentCancelled:
                state.composingSheetComment = nil
                return .none
            case .editSpec(let key):
                return .run { [viewsClient] send in
                    guard case let .document(document) = try? await viewsClient.load(ViewKey(rawValue: key), nil),
                          let form = document.sections.lazy.flatMap(\.items).compactMap({ item -> AlondraContract.Form? in
                              if case let .form(form) = item { form } else { nil }
                          }).first else { return await send(.viewFailed(key, String(localized: "Couldn’t load this from your Mac. Try again."))) }
                    await send(.beginViewForm(form))
                }
            case .action(.sending(let request)) where SpecEdits.handles(request):
                let form = state.activeForm
                state.$specEdits.withLock { $0.begin(request, form: form) }
                return Optimistic.confirmation(of: request.deliveryCorrelationID, viewsClient: viewsClient,
                                               cancelID: CancelID.specEdit(request.deliveryCorrelationID), overdue: Action.specEditOverdue)
            case .action(.sent(let request)) where SpecEdits.handles(request):
                state.actionPresented = false
                state.activeForm = nil
                return .none
            case .action(.settled(let request, let applied)) where SpecEdits.handles(request):
                state.$specEdits.withLock { $0.settle(request, applied: applied, shown: state.detailDocument?.version) }
                return .cancel(id: CancelID.specEdit(request.deliveryCorrelationID))
            case .action(.answered(let request, let reply)) where SpecEdits.handles(request) && reply.outcome != .applied:
                return reopen(request, field: reply.field, message: OutcomeStyle(reply).message, state: &state)
            case .action(.undelivered(let request, let failure)) where SpecEdits.handles(request):
                state.$specEdits.withLock { $0.settle(request, applied: false, shown: nil) }
                return reopen(request, field: nil, message: failure.message, state: &state)
            case .specEditOverdue(let id):
                state.$specEdits.withLock { $0.expire(id) }
                return .none
            case .action(.sending(let request)):
                guard request.dataEpoch == state.actionFeature.dataEpoch, request.resolvesItsCard,
                      let target = state.actionTarget else { return .none }
                state.actionTarget = nil
                state.optimistic.begin(target, request, dataEpoch: state.actionFeature.dataEpoch)
                state.returnReasons[target] = nil
                state.returnedTexts[target] = nil
                state.actionPresented = false
                return .merge(leaveCard(target, &state), confirmationTimer(target))
            case .action(.sent(let request)):
                guard request.dataEpoch == state.actionFeature.dataEpoch else { return .none }
                state.actionTarget = nil
                if let card = request.writtenCard { state.returnedTexts[card] = nil }
            case .action(.settled(let request, let applied)):
                guard request.dataEpoch == state.actionFeature.dataEpoch else { return .none }
                let shown = state.sidebarDocument?.version
                let target = state.optimistic.target(of: request)
                let returned = state.optimistic.settle(request, applied: applied, shown: shown)
                let stopTimer: Effect<Action> = target.map { state.optimistic.isSending($0) ? .none : .cancel(id: CancelID.confirmation($0)) } ?? .none
                guard let returned else { return stopTimer }
                state.returning[request.commandId] = returned
                if state.detailDocument?.sections.contains(where: { $0.id == returned }) == true { return stopTimer }
                state.optimistic.hold(returned, shown: shown, dataEpoch: request.dataEpoch)
                return .merge(stopTimer, loadView("sidebar", known: shown))
            case .answerOverdue(let id):
                guard state.optimistic.expire(id, undelivered: state.undelivered) else { return .none }
                let row = state.sidebarDocument?.sections.flatMap(\.items).lazy.compactMap { item -> Row? in
                    if case let .row(row) = item, row.id == id { row } else { nil }
                }.first
                return .send(.answerNotConfirmed(Optimistic.notConfirmed(row?.title)))
            case .answerNotConfirmed:
                return .none
            case .action(.undelivered(let request, let failure)):
                guard request.dataEpoch == state.actionFeature.dataEpoch else { return .none }
                state.unsure[request.actionId] = failure == .unsure ? request : nil
                let returning = state.returning.removeValue(forKey: request.commandId)
                if let card = returning ?? request.cardOfItsText {
                    state.returnReasons[card] = failure.message
                    if !Self.sheetHolds(request, state) { state.returnedTexts[card] = ReturnedText(request) }
                }
            case .action(.answered(let request, let reply)):
                guard request.dataEpoch == state.actionFeature.dataEpoch else { return .none }
                if state.unsure[request.actionId]?.commandId == request.commandId { state.unsure[request.actionId] = nil }
                let returning = state.returning.removeValue(forKey: request.commandId)
                if state.unsent.keep(request, reply) {
                    if let returning { state.returnReasons[returning] = OutcomeStyle(reply, answering: request).message }
                    return .merge(placeMoved(&state), loadView("sidebar", known: state.sidebarDocument?.version))
                }
                guard let card = returning ?? (reply.outcome == .applied ? nil : request.cardOfItsText) else { return .none }
                switch OutcomeStyle(reply) {
                case .failure(let reason):
                    state.returnReasons[card] = reason
                    if !Self.sheetHolds(request, state) { state.returnedTexts[card] = ReturnedText(request) }
                case .ask where state.actionFeature.pending?.commandId == request.commandId:
                    state.optimistic.release(card)
                    state.actionTarget = card
                    return bringBack(card, &state)
                case .ask:
                    state.optimistic.release(card)
                    return bringBack(card, &state)
                case .success: break
                }
            case .action(.response(let reply)) where reply.outcome == .changed:
                state.actionPresented = true
            case .action(let childAction):
                if case .response(let reply) = childAction, reply.outcome == .applied {
                    let keys = ["sidebar", state.selectedViewKey].compactMap { $0 }
                    return .merge(keys.map { key in
                        let known = key == "sidebar" ? state.sidebarDocument?.version : state.detailDocument?.version
                        return loadView(key, known: known)
                    })
                }
            case .select(let selection):
                if let key = viewKey(for: selection), !Self.opens(key) { return .none }
                guard let key = viewKey(for: selection) else {
                    state.selection = nil
                    state.selectedViewKey = nil
                    state.detailDocument = nil
                    return openVisibleViews(&state)
                }
                if state.selectedViewKey != key {
                    state.sheetComments = [:]
                    if state.specs?.key.rawValue != key { state.specs = nil }
                    state.choosing = nil
                }
                state.selection = .viewKey(key)
                state.selectedViewKey = key
                state.arrivals.removeAll { $0 == key }
                state.detailDocument = state.specs.flatMap { $0.key.rawValue == key ? $0.document : nil }
                state.openSections = []
                state.sectionPages = [:]
                state.sectionsWantingMore = []
                return loadAndOpenView(key, visibleKeys: visibleViewKeys(state), carried: Self.carried(key, in: state.sidebarDocument))
            case .sectionToggled(let section):
                guard state.openSections.insert(section.id).inserted else {
                    state.openSections.remove(section.id)
                    return .none
                }
                return readSection(section, &state)
            case .sectionMore(let id):
                guard let section = state.detailDocument?.sections.first(where: { $0.id == id }),
                      state.sectionsWantingMore.insert(id).inserted else { return .none }
                return readSection(section, &state)
            case let .sectionLoaded(id, key, page):
                guard key == state.detailDocument?.key else { return .none }
                state.sectionsWantingMore.remove(id)
                if let page { state.sectionPages[id] = page }
            case let .sectionFailed(id, key, message):
                guard key == state.detailDocument?.key else { return .none }
                let asked = state.sectionsWantingMore.remove(id) != nil || state.sectionPages[id] == nil
                if asked { state.viewError = message }
            case .appeared:
                return .merge(loadAndOpenView("sidebar", visibleKeys: visibleViewKeys(state)), watchUndelivered(), watchReturned())
            case let .answerReturned(answer):
                guard let card = answer.request.writtenCard, let text = answer.request.writtenText else { return .none }
                switch answer.ending {
                case .replied(let reply):
                    if state.unsent.keep(answer.request, reply) {
                        return .merge(placeMoved(&state), loadView("sidebar", known: state.sidebarDocument?.version))
                    }
                    state.returnReasons[card] = OutcomeStyle(reply).message
                case .undelivered(let failure):
                    state.returnReasons[card] = SendFailure(failure).message
                }
                state.returnedTexts[card] = ReturnedText(id: answer.request.commandId, text: text)
                return bringBack(card, &state)
            case .replacementGone(let card):
                state.unsent.strand(card)
            case .unsentClosed(let id):
                state.unsent.close(id)
            case .reconnected:
                guard state.viewError != nil else { return .none }
                guard state.sidebarDocument != nil else {
                    return loadAndOpenView("sidebar", visibleKeys: visibleViewKeys(state))
                }
                return .merge(loadView("sidebar", known: state.sidebarDocument?.version),
                              state.selectedViewKey.map { loadView($0, known: state.detailDocument?.version) } ?? .none)
            case .undeliveredChanged(let cards):
                let optimistic = state.optimistic
                let arrived = cards.subtracting(state.undelivered).filter { !optimistic.isSending($0) }
                let delivered = state.undelivered.subtracting(cards).filter { !optimistic.isSending($0) }
                state.undelivered = cards
                state.optimistic.forgetOverdue(keeping: cards)
                return .merge(arrived.map(confirmationTimer) + delivered.map { .cancel(id: CancelID.confirmation($0)) })
            case .viewsStale(let keys):
                let visible = Set(["sidebar", state.selectedViewKey].compactMap { $0 })
                return .merge(keys.filter(visible.contains).map { key in
                    let known = key == "sidebar" ? state.sidebarDocument?.version : state.detailDocument?.version
                    return loadView(key, known: known)
                })
            case .viewsReset:
                state.returnReasons = [:]
                state.sidebarDocument = nil
                state.detailDocument = nil
                return .merge(loadView("sidebar"), state.selectedViewKey.map { loadView($0) } ?? .none)
            case let .viewLoaded(key, fetch):
                if case let .document(document) = fetch {
                    if key != "sidebar", let sidebar = state.sidebarDocument,
                       document.dataEpoch != sidebar.dataEpoch { return .none }
                    state.viewError = nil
                    state.actionFeature.dataEpoch = document.dataEpoch
                    if key == "sidebar", let detail = state.detailDocument, detail.dataEpoch != document.dataEpoch {
                        state.detailDocument = nil
                        state.activeForm = nil
                        state.actionFeature.action = nil
                        state.actionPresented = false
                        state.actionTarget = nil
                    }
                    if key == "sidebar" {
                        let previous = state.sidebarDocument
                        if previous?.version != document.version {
                            let returned = state.returnedTexts
                            state.returnReasons = state.returnReasons.filter { returned[$0.key] != nil }
                        }
                        state.sidebarDocument = document
                        state.optimistic.reconcile(document.version, dataEpoch: document.dataEpoch)
                        noteArrivals(from: previous, &state)
                        let selected = state.selectedViewKey
                        let moved = placeMoved(&state)
                        if state.selectedViewKey != selected { return moved }
                        let links = Self.links(in: document)
                        if case let .viewKey(current)? = state.selection, !links.contains(current),
                           Self.links(in: previous).contains(current) {
                            let next = firstArrival(in: Set(links), state)
                                ?? Self.nextKey(after: current, in: previous, available: Set(links)) ?? links.first
                            state.arrivals.removeAll { $0 == next }
                            state.selection = next.map(Selection.viewKey)
                            state.selectedViewKey = next
                            state.detailDocument = nil
                            if let next {
                                return loadAndOpenView(next, visibleKeys: visibleViewKeys(state), carried: Self.carried(next, in: document))
                            }
                            return openVisibleViews(&state)
                        } else if state.selection == nil, let first = links.first {
                            state.selection = .viewKey(first)
                            state.selectedViewKey = first
                            return loadAndOpenView(first, visibleKeys: visibleViewKeys(state), carried: Self.carried(first, in: document))
                        }
                    }
                    if key == state.selectedViewKey, let why = document.settledNotice {
                        return closeSettled(key, why: why, &state)
                    }
                    if key == state.selectedViewKey {
                        let isNew = state.detailDocument?.version != document.version
                        state.detailDocument = document
                        let sections = isNew ? document.sections.filter { state.openSections.contains($0.id) }.map { readSection($0, &state) } : []
                        let specs = state.specs.follow(document, client: .mac).map(Action.specs)
                        state.$specEdits.withLock { $0.reconcile(document.version) }
                        if state.activeForm != nil,
                           let updated = document.sections.lazy.flatMap(\.items).compactMap({ item -> AlondraContract.Form? in
                               if case let .form(form) = item { form } else { nil }
                           }).first {
                            if let original = state.activeForm, ["model_profile", "task_selection"].contains(original.id), original.submit.id != updated.submit.id {
                                if !state.actionFeature.inFlight, let id = updated.submit.id {
                                    state.actionFeature.formReplacement = ActionFeature.ChangedNotice(title: String(localized: "This selection changed"), body: String(localized: "Your draft is retained. Save these choices against the current selection?"), actionId: id, button: String(localized: "Save retained choices"))
                                }
                                return .none
                            }
                            state.activeForm = updated
                            state.actionFeature.action = updated.submit
                            let edited = state.actionFeature.fields["substitution_was_edited"]
                            state.actionFeature.modelFields = updated.modelFields; state.actionFeature.modelFormAvailable = true
                            state.actionFeature.fields = Dictionary(uniqueKeysWithValues: updated.fields.map {
                                ($0.id, state.actionFeature.fields[$0.id] ?? $0.value)
                            })
                            if let edited = edited ?? updated.initialValues["substitution_was_edited"] { state.actionFeature.fields["substitution_was_edited"] = edited }
                        }
                        return .merge(sections + [specs])
                    }
                } else { state.viewError = nil }
            case let .viewFailed(_, message): state.viewError = message
            case .settled, .newRequest, .mcpSignInRequested, .mcpReconnectRequested, .mcpReconnected, .mcpNoticeDismissed, .mcpSignIn: break
            case .queryChanged(let query):
                state.query = query
                state.smartMatches = nil
                state.smartStatus = ""
                state.searchRevision &+= 1
                return .cancel(id: CancelID.search)
            case .searchRequested:
                let query = state.query.trimmingCharacters(in: .whitespaces)
                guard query.count >= 3 else { return .none }
                let revision = state.searchRevision
                return .run { [viewsClient] send in
                    try await clock.sleep(for: .milliseconds(1200))
                    await send(.searchStarted(revision))
                    let result = try? await viewsClient.load(ViewKey.search(query), nil)
                    try Task.checkCancellation()
                    await send(.searchFinished(revision, result))
                }.cancellable(id: CancelID.search, cancelInFlight: true)
            case .searchStarted(let revision):
                guard revision == state.searchRevision else { return .none }
                state.smartStatus = String(localized: "Searching the conversations…")
            case .searchFinished(let revision, let result):
                guard revision == state.searchRevision else { return .none }
                guard case let .document(document)? = result else {
                    state.smartMatches = nil
                    state.smartStatus = ""
                    return .none
                }
                let matches = viewRowIDs(document.sections.flatMap(\.items))
                state.smartMatches = Set(matches)
                state.smartStatus = matches.isEmpty ? String(localized: "No results") : String(localized: "Search results")
            case .disappeared:
                state.searchRevision &+= 1
                return .merge(.cancel(id: CancelID.search), .run { _ in await viewsClient.closeScreen("mac-presentation") })
            case .tasksExpanded(let expanded): state.$tasksExpanded.withLock { $0 = expanded }
            case .rowExpanded(let key, let defaultExpanded, let expanded):
                state.$toggledTaskGroupsRaw.withLock { raw in
                    var toggled = Set(raw.split(separator: "\n").map(String.init))
                    if expanded == defaultExpanded { toggled.remove(key) } else { toggled.insert(key) }
                    raw = toggled.sorted().joined(separator: "\n")
                }
            case .sidebarSectionExpanded(let id, let expanded):
                if id == "tasks" { state.$tasksExpanded.withLock { $0 = expanded } }
                else if id.hasPrefix("project:") {
                    let name = String(id.dropFirst("project:".count))
                    state.$collapsedProjectsRaw.withLock { raw in
                        var collapsed = Set(raw.split(separator: "\n").map(String.init))
                        if expanded { collapsed.remove(name) } else { collapsed.insert(name) }
                        raw = collapsed.sorted().joined(separator: "\n")
                    }
                }
            }
            return .none
        }
        Scope(state: \.actionFeature, action: \.action) { ActionFeature() }
        Scope(state: \.newRequest, action: \.newRequest) { NewRequestFeature() }
        Reduce { state, action in
            switch action {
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
            case .mcpReconnected(let failure):
                state.mcpNotice = McpSignInFeature.reconnectNotice(failure)
                return .none
            case .mcpSignIn(.presented(.delegate(.signedIn(let server)))):
                state.mcpNotice = McpSignInFeature.signedInNotice(server)
                return .none
            case .mcpNoticeDismissed:
                state.mcpNotice = nil
                return .none
            case .viewLoaded("sidebar", .document):
                let listed = Set(Self.waitingEntries(in: state.sidebarDocument).map(\.id))
                return state.unsent.checkDestinations(notIn: listed, viewsClient: viewsClient,
                                                      cancelID: { CancelID.replacement($0) }, gone: Action.replacementGone)
            default:
                return .none
            }
        }
        .ifLet(\.$mcpSignIn, action: \.mcpSignIn) { McpSignInFeature() }
        .ifLet(\.specs, action: \.specs) { SpecMapFeature() }
    }

    /// The daemon asks about an answer again: its card is shown, unless the person is already
    /// answering another one.
    /// A refused edit goes back to what it was and its form opens again with what the person wrote.
    private func reopen(_ request: ActionRequest, field: String?, message: String, state: inout State) -> Effect<Action> {
        guard let edit = state.$specEdits.withLock({ $0.refused(request) }), let form = edit.form else { return .none }
        return .concatenate(
            .send(.beginViewForm(form)),
            .send(.action(.fieldsChanged(edit.fields))),
            .send(.action(.fieldRejected(field: field ?? "", message: message)))
        )
    }

    private func bringBack(_ id: String, _ state: inout State) -> Effect<Action> {
        guard !state.actionPresented || state.actionTarget == id,
              let key = Self.waitingEntries(in: state.sidebarDocument).first(where: { $0.id == id })?.key,
              key != state.selectedViewKey else { return .none }
        state.selection = .viewKey(key)
        state.selectedViewKey = key
        state.detailDocument = nil
        return loadAndOpenView(key, visibleKeys: visibleViewKeys(state))
    }

    /// An answer the daemon has not confirmed in time brings its card back and says so; until then
    /// it goes on being delivered without showing anything.
    private func confirmationTimer(_ id: String) -> Effect<Action> {
        .run { [viewsClient] send in
            guard await viewsClient.waitUntilOverdue(), !Task.isCancelled else { return }
            await send(.answerOverdue(id))
        }
        .cancellable(id: CancelID.confirmation(id), cancelInFlight: true)
    }

    /// Whether the words are still in the open sheet they were sent from.
    private static func sheetHolds(_ request: ActionRequest, _ state: State) -> Bool {
        state.actionPresented && state.actionFeature.pending?.commandId == request.commandId
    }

    /// Writes each text kept apart on the card that replaced its own, once the sidebar lists it, and
    /// opens that card unless the person is answering another one.
    private func placeMoved(_ state: inout State) -> Effect<Action> {
        let moved = state.unsent.arrive(listed: Self.waitingEntries(in: state.sidebarDocument).map(\.id))
        for (card, item) in moved {
            let text = UnsentTexts.adding(item.text, to: state.returnedTexts[card]?.text ?? "")
            state.returnedTexts[card] = ReturnedText(id: item.id, text: text)
            state.returnReasons[card] = OutcomeStyle.cardReplaced
        }
        return moved.first.map { bringBack($0.card, &state) } ?? .none
    }

    private func watchReturned() -> Effect<Action> {
        .run { [viewsClient] send in
            for await answer in viewsClient.returnedAnswers() { await send(.answerReturned(answer)) }
        }
        .cancellable(id: CancelID.returned, cancelInFlight: true)
    }

    private func watchUndelivered() -> Effect<Action> {
        .run { [viewsClient] send in
            for await cards in viewsClient.undeliveredCards() { await send(.undeliveredChanged(cards)) }
        }
        .cancellable(id: CancelID.undelivered, cancelInFlight: true)
    }

    /// A card that arrives while another is open never replaces it: it is announced, and it is the
    /// one that comes next when the open card leaves.
    private func noteArrivals(from previous: ViewDocument?, _ state: inout State) {
        let waiting = Self.waitingEntries(in: state.sidebarDocument).map(\.key)
        if let previous, let current = state.selectedViewKey, Self.cardID(forViewKey: current) != nil {
            let before = Set(Self.waitingEntries(in: previous).map(\.key))
            let known = state.arrivals
            state.arrivals += waiting.filter { !before.contains($0) && $0 != current && !known.contains($0) }
        }
        let listed = Set(waiting)
        let selected = state.selectedViewKey
        state.arrivals = state.arrivals.filter { listed.contains($0) && $0 != selected }
    }

    private func firstArrival(in available: Set<String>, _ state: State) -> String? {
        state.arrivals.first { available.contains($0) && !state.hides(Self.cardID(forViewKey: $0) ?? $0) }
    }

    /// A settled card leaves the detail for the next waiting one, or for nothing.
    private func closeSettled(_ key: String, why: String, _ state: inout State) -> Effect<Action> {
        let available = Set(Self.waitingEntries(in: state.sidebarDocument).map(\.key)).subtracting([key])
        let next = firstArrival(in: available, state) ?? Self.nextKey(after: key, in: state.sidebarDocument, available: available)
        state.arrivals.removeAll { $0 == next }
        state.selection = next.map(Selection.viewKey)
        state.selectedViewKey = next
        state.detailDocument = nil
        let move = next.map { loadAndOpenView($0, visibleKeys: visibleViewKeys(state)) } ?? openVisibleViews(&state)
        return .merge(move, .send(.settled(why)))
    }

    private func leaveCard(_ id: String, _ state: inout State) -> Effect<Action> {
        guard let key = state.selectedViewKey, Self.cardID(forViewKey: key) == id else { return .none }
        let hidden = state
        let available = Set(Self.waitingEntries(in: state.sidebarDocument).filter { !hidden.hides($0.id) }.map(\.key))
        guard let next = firstArrival(in: available, state) ?? Self.nextKey(after: key, in: state.sidebarDocument, available: available)
        else { return .none }
        state.arrivals.removeAll { $0 == next }
        state.selection = .viewKey(next)
        state.selectedViewKey = next
        state.detailDocument = nil
        return loadAndOpenView(next, visibleKeys: visibleViewKeys(state))
    }

    /// The Mac opens tasks, never the fleet or a node: a node lives and dies with its task.
    private static func opens(_ key: String) -> Bool {
        key != "fleet" && !key.hasPrefix("node:")
    }

    public static func cardID(forViewKey key: String) -> String? {
        for prefix in ["card:", "pull_request:"] where key.hasPrefix(prefix) {
            return String(key.dropFirst(prefix.count))
        }
        return nil
    }

    public static func waitingKeys(in document: ViewDocument?) -> [String] {
        waitingEntries(in: document).map(\.key)
    }

    /// What waits for the person, in the order the sidebar lists it.
    static func waitingEntries(in document: ViewDocument?) -> [(id: String, key: String)] {
        guard let document else { return [] }
        return document.sections.filter { $0.id == "waiting" }
            .flatMap(\.items)
            .compactMap { item in
                guard case let .row(row) = item, case let .view(key)? = row.link else { return nil }
                return (row.id, key)
            }
    }

    /// The card that takes the place of `key` once it is gone: the one after it, else the last before it.
    public static func nextKey(after key: String, in document: ViewDocument?, available: Set<String>) -> String? {
        let entries = Self.waitingEntries(in: document)
        guard let index = entries.firstIndex(where: { $0.key == key }) else { return nil }
        let remaining = entries.enumerated().filter { $0.offset != index && available.contains($0.element.key) }
        return (remaining.first { $0.offset > index } ?? remaining.last)?.element.key
    }

    static func links(in document: ViewDocument?) -> [String] {
        document?.sections.flatMap(\.items).flatMap { item -> [String] in
            guard case let .row(row) = item else { return [] }
            return viewLinks(in: row)
        } ?? []
    }

    private func loadView(_ key: String, known: String? = nil) -> Effect<Action> {
        .run { [viewsClient] send in
            do {
                await send(.viewLoaded(key, try await viewsClient.load(ViewKey(rawValue: key), known)))
            } catch { await send(.viewFailed(key, ScreenFeature.State.failure(for: error))) }
        }
    }

    private func reloadDetail(_ state: State) -> Effect<Action> {
        state.selectedViewKey.map { loadView($0, known: state.detailDocument?.version) } ?? .none
    }

    /// The rows of a section that came folded without them. The ones on screen stay until the ones
    /// that take their place arrive, all at once.
    private func readSection(_ section: ViewSection, _ state: inout State) -> Effect<Action> {
        let id = section.id
        guard let document = state.detailDocument, section.items.isEmpty, section.more != nil else {
            state.sectionPages[id] = nil
            state.sectionsWantingMore.remove(id)
            return .cancel(id: CancelID.section(id))
        }
        guard let read = SectionRead(section, list: document.version, holding: state.sectionPages[id],
                                     wantingMore: state.sectionsWantingMore.contains(id)) else {
            state.sectionsWantingMore.remove(id)
            return .none
        }
        return .run { [viewsClient, key = document.key] send in
            do { await send(.sectionLoaded(id, of: key, try await read(viewsClient))) }
            catch { await send(.sectionFailed(id, of: key, ScreenFeature.State.failure(for: error))) }
        }.cancellable(id: CancelID.section(id), cancelInFlight: true)
    }

    private func loadPicker(query: String) -> Effect<Action> {
        .run { [viewsClient] send in
            do { await send(.pickerLoaded(try await viewsClient.load(.issuePicker(query: query), nil))) }
            catch { await send(.pickerFailed(String(localized: "Couldn’t load this from your Mac. Try again."))) }
        }.cancellable(id: CancelID.picker, cancelInFlight: true)
    }

    /// The card the sidebar brought inside it, so selecting it draws it without asking the Mac again.
    static func carried(_ key: String, in sidebar: ViewDocument?) -> ViewDocument? {
        sidebar?.firstCards.first { $0.key == key && $0.dataEpoch == sidebar?.dataEpoch }
    }

    private func loadAndOpenView(_ key: String, visibleKeys: Set<ViewKey>, carried: ViewDocument? = nil) -> Effect<Action> {
        if let carried {
            return .merge(.send(.viewLoaded(key, .document(carried))),
                          .run { [viewsClient] _ in await viewsClient.openScreen("mac-presentation", visibleKeys) })
        }
        return .run { [viewsClient] send in
            let viewKey = ViewKey(rawValue: key)
            if await viewsClient.current(viewKey) != nil {
                await viewsClient.openScreen("mac-presentation", visibleKeys)
                if let document = await viewsClient.current(viewKey) {
                    return await send(.viewLoaded(key, .document(document)))
                }
            }
            do {
                let result = try await viewsClient.load(viewKey, nil)
                await viewsClient.openScreen("mac-presentation", visibleKeys)
                await send(.viewLoaded(key, result))
            } catch { await send(.viewFailed(key, ScreenFeature.State.failure(for: error))) }
        }
    }

    private func visibleViewKeys(_ state: State) -> Set<ViewKey> {
        Set(["sidebar", state.selectedViewKey].compactMap { $0 }.map { ViewKey(rawValue: $0) })
    }

    private func viewKey(for selection: Selection?) -> String? {
        guard let selection else { return nil }
        switch selection {
        case .viewKey(let key): return key
        }
    }

    private func openVisibleViews(_ state: inout State) -> Effect<Action> {
        let keys = visibleViewKeys(state)
        return .run { [viewsClient] _ in await viewsClient.openScreen("mac-presentation", keys) }
    }
}

private func viewLinks(in row: Row) -> [String] {
    let own: [String]
    if case let .view(key)? = row.link { own = [key] } else { own = [] }
    return own + row.children.flatMap(viewLinks(in:))
}

private func viewRowIDs(_ items: [ViewItem]) -> [String] {
    items.flatMap { item -> [String] in
        switch item {
        case let .row(row): return [row.id] + row.children.flatMap { viewRowIDs([.row($0)]) }
        case let .card(card): return [card.id]
        default: return []
        }
    }
}

private extension ViewDocument {
    var cardActions: [WireAction] {
        sections.flatMap(\.items).flatMap { item -> [WireAction] in
            if case let .card(card) = item { card.actions + card.more + (card.reply.map { [$0] } ?? []) } else { [] }
        }
    }
}

extension AlondraContract.Action {
    /// The words written in the card's own field that go with this button when it is pressed: an
    /// option carries them, any other button leaves them where they are.
    public func carrying(_ written: String) -> String? {
        let words = written.trimmingCharacters(in: .whitespacesAndNewlines)
        guard optionId != nil, link == nil, !words.isEmpty else { return nil }
        return words
    }

    /// A button that needs nothing more from the person: no text, no choice, no confirmation. An
    /// option is always one: it answers when pressed.
    var sendsWithoutAsking: Bool {
        guard enabled, id != nil, link == nil, confirm == nil, comments == nil,
              presentation == .button, options.isEmpty else { return false }
        if optionId != nil { return true }
        if case .none = input { return !attachments }
        return false
    }
}
