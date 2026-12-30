// implements: github-reads
// implements: task-lists
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI
import AlondraContract
import AppKit

public struct MacServiceWorkspace<AccountContent: View>: View {
    @Bindable var store: StoreOf<MacAppFeature>
    let accountContent: AccountContent
    var isActive = true
    private var presentation: StoreOf<MacPresentationFeature> { store.scope(state: \.macPresentation, action: \.macPresentation) }
    private var mcpNoticeText: String? {
        switch store.macPresentation.mcpNotice {
        case .actionCompleted(let text)?, .failure(let text)?: text
        case nil: nil
        }
    }
    @FocusState private var searchFocused: Bool

    private var indicators: ConnectionIndicators {
        ConnectionIndicators(store.connection, hasSavedData: presentation.sidebarDocument != nil)
    }

    private var subtitle: String {
        indicators.subtitle(summary: presentation.sidebarDocument?.status.summary ?? String(localized: "Connecting to your Mac…"))
    }

    /// The cards the sidebar lists as waiting; nil until it has loaded.
    private var waitingIDs: [String]? {
        presentation.sidebarDocument.map { document in
            document.sections.filter { $0.id == "waiting" }.flatMap(\.items).compactMap { item -> String? in
                if case let .row(row) = item { row.id } else { nil }
            }
        }
    }

    public init(store: StoreOf<MacAppFeature>, accountContent: AccountContent, isActive: Bool = true) {
        self.store = store
        self.accountContent = accountContent
        self.isActive = isActive
    }

    public var body: some View {
        NavigationSplitView {
            MacServiceSidebar(presentation: presentation, openSettings: { store.send(.settingsPresented(true)) })
                .searchable(text: Binding(get: { presentation.query }, set: {
                    presentation.send(.queryChanged($0))
                    presentation.send(.searchRequested)
                }), placement: .sidebar, prompt: "Search")
                .searchFocused($searchFocused)
                .navigationSplitViewColumnWidth(min: 260, ideal: 320, max: 440)
        } detail: {
            ZStack {
                MacServiceDetail(presentation: presentation)
                    .id(presentation.selection)
                    .transition(.asymmetric(insertion: .opacity.combined(with: .offset(y: 6)), removal: .opacity))
            }
            .animation(.smooth(duration: 0.22), value: presentation.selection)
            .safeAreaInset(edge: .top, spacing: 0) {
                VStack(spacing: 0) {
                    if let setAside = store.setAside {
                        let cards: SetAsideCards = setAside.cardsLine(queue: waitingIDs)
                        SetAsideAnswersBanner(cards: cards, othersMayBeMissing: setAside.othersMayBeMissing) {
                            store.send(.setAsideDismissed, animation: .snappy)
                        }
                        .frame(maxWidth: 640)
                        .padding(.horizontal, 16).padding(.top, 10)
                    }
                    ForEach(presentation.unsent.items) { item in
                        UnsentTextBanner(text: item.text) { presentation.send(.unsentClosed(item.id), animation: .snappy) }
                            .frame(maxWidth: 640)
                            .padding(.horizontal, 16).padding(.top, 10)
                    }
                    UsageExhaustedWindowBanner(
                        usage: presentation.sidebarDocument?.status.usageExhausted,
                        sessionWait: presentation.sidebarDocument?.status.sessionWait,
                        githubLimit: presentation.sidebarDocument?.status.githubLimit
                    )
                }
            }
            .overlay(alignment: .bottom) { MacNoticeToast(store: store) }
        }
        .environment(\.searchActive, searchFocused)
        .navigationTitle("Alondra")
        .navigationSubtitle(subtitle)
        .toolbar {
            if let status = presentation.sidebarDocument?.status {
                ToolbarItem(placement: .status) { MacViewStatusGauges(gauges: status.gauges).opacity(indicators.figuresLive ? 1 : 0.45) }
                    .sharedBackgroundVisibility(.hidden)
            }
            ToolbarItemGroup(placement: .primaryAction) {
                Button { presentation.send(.select(.viewKey("new_request"))) } label: { Label("New", systemImage: "square.and.pencil") }
                    .keyboardShortcut("n").help("Ask for new work (⌘N)")
            }
        }
        .focusedSceneValue(\.workspaceSettingsStore, isActive ? store : nil)
        .sheet(isPresented: Binding(get: { store.settingsPresented }, set: { store.send(.settingsPresented($0)) })) {
            accountContent.frame(minWidth: 600, minHeight: 520)
        }
        .sheet(item: $store.scope(state: \.macPresentation.mcpSignIn, action: \.macPresentation.mcpSignIn)) { signIn in
            McpSignInSheet(store: signIn).frame(minWidth: 460, minHeight: 280)
        }
        .alert(Text(verbatim: mcpNoticeText ?? ""), isPresented: Binding(get: { mcpNoticeText != nil },
                                                                        set: { if !$0 { presentation.send(.mcpNoticeDismissed) } })) {
            Button("OK") { presentation.send(.mcpNoticeDismissed) }
        }
        .environment(\.mcpLinks, McpLinks(signIn: { presentation.send(.mcpSignInRequested(card: $0, server: $1)) },
                                          reconnect: { presentation.send(.mcpReconnectRequested(card: $0)) }))
        .task { guard isActive else { return }; await store.send(.appeared).finish() }
        .onDisappear { if isActive { store.send(.disappeared) } }
        .frame(minWidth: 860, minHeight: 540)
    }
}

public struct MacServiceSidebar: View {
    let presentation: StoreOf<MacPresentationFeature>
    @Environment(\.connectionState) private var connection
    private let openSettings: () -> Void
    public init(presentation: StoreOf<MacPresentationFeature>, openSettings: @escaping () -> Void = {}) {
        self.presentation = presentation
        self.openSettings = openSettings
    }
    public var body: some View {
        VStack(spacing: 0) {
            // A list that goes from empty to loaded in place can leave rows drawn over each other.
            list.id(presentation.sidebarDocument == nil)
            if let line = presentation.sidebarDocument?.status.programs {
                ProgramsSettingsLine(line: line, open: openSettings)
                    .padding(.horizontal, 16).padding(.vertical, 8)
            }
            if let document = presentation.sidebarDocument, let summary = waitingSummary(document) {
                MacSidebarSummary(summary: summary) { presentation.send(.select(.viewKey($0))) }
            }
        }
        .animation(.snappy, value: presentation.sidebarDocument?.version)
    }
    private var list: some View {
        List(selection: Binding(get: { presentation.selection }, set: { presentation.send(.select($0)) })) {
            Section {
                Label("Tasks", systemImage: "checklist").tag(MacPresentationFeature.Selection.viewKey(ViewKey.tasks.rawValue))
            }
            if let document = presentation.sidebarDocument {
                if !presentation.smartStatus.isEmpty {
                    Label(presentation.smartStatus, systemImage: "text.magnifyingglass").font(.callout).foregroundStyle(.secondary)
                }
                ForEach(document.sections.filter(hasRows), id: \.id) { section in
                    Section(isExpanded: Binding(
                        get: { sidebarSectionExpanded(section) },
                        set: { presentation.send(.sidebarSectionExpanded(section.id, $0)) }
                    )) {
                        ForEach(visibleRows(section), id: \.id) { row in
                            MacViewSidebarRow(row: row, presentation: presentation, filterText: presentation.query)
                        }
                    } header: {
                        sectionHeader(section)
                    }
                }
            } else if let error = presentation.viewError, connection.isConnected {
                VStack(spacing: 10) {
                    ContentUnavailableView("Couldn’t load the sidebar", systemImage: "exclamationmark.triangle", description: Text(error))
                    Button("Retry") { presentation.send(.appeared) }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ProgressView("Connecting to your Mac…").frame(maxWidth: .infinity)
            }
        }
    }

    private func hasRows(_ section: ViewSection) -> Bool {
        section.items.contains { if case .row = $0 { true } else { false } }
    }

    /// What waits for the person once the answers already sent are left out.
    private func waitingSummary(_ document: ViewDocument) -> WaitingSummary? {
        guard let waiting = document.sections.first(where: { $0.id == "waiting" }) else {
            let notice = document.sections.flatMap(\.items).compactMap { item -> Notice? in
                if case let .notice(notice) = item { notice } else { nil }
            }.first
            guard let notice, case let .view(key)? = notice.action?.link else { return nil }
            return WaitingSummary(text: notice.text, actionLabel: notice.action?.label ?? "", key: key)
        }
        let open = visibleRows(waiting)
        if let first = open.first, case let .view(key)? = first.link {
            return WaitingSummary(text: String(localized: "\(open.count) things waiting for you"), actionLabel: String(localized: "Start"), key: key)
        }
        return WaitingSummary(text: String(localized: "All caught up"), actionLabel: String(localized: "Ask for Something New…"), key: "new_request")
    }

    private func sidebarSectionExpanded(_ section: ViewSection) -> Bool {
        if section.id == "tasks" { return presentation.tasksExpanded }
        if section.id.hasPrefix("project:") {
            return presentation.withState { $0.projectExpanded(String(section.id.dropFirst("project:".count))) }
        }
        return !section.collapsed
    }

    private func visibleRows(_ section: ViewSection) -> [Row] {
        let rows = section.items.compactMap { item -> Row? in
            guard case let .row(row) = item, !(presentation.optimistic.hides(row.id, undelivered: presentation.undelivered)) else { return nil }
            return row
        }
        return presentation.withState { state in
            if section.id.hasPrefix("project:"), let matches = state.smartMatches {
                return rows.filter { matches.contains($0.id) }
            }
            guard !state.query.isEmpty else { return rows }
            return rows.filter { row in
                let childText = row.children.map { [$0.title, $0.subtitle ?? ""].joined(separator: " ") }.joined(separator: " ")
                return state.matches(([row.title, row.subtitle ?? ""] + row.badges.map(\.text) + [childText]).joined(separator: " "))
            }
        }
    }

    private func waitingCount(_ section: ViewSection) -> Int {
        let count = Int(section.count ?? 0)
        guard section.id == "waiting" else { return count }
        let hidden = section.items.filter { item in
            if case let .row(row) = item { presentation.optimistic.hides(row.id, undelivered: presentation.undelivered) } else { false }
        }.count
        return max(count - hidden, 0)
    }

    @ViewBuilder private func sectionHeader(_ section: ViewSection) -> some View {
        if section.id.hasPrefix("project:") {
            let rows = visibleRows(section)
            let urgent = rows.filter { row in
                if case let .count(count)? = row.trailing { return count > 0 }
                return false
            }.count
            HStack(spacing: 6) {
                Text(section.title ?? String(section.id.dropFirst("project:".count)))
                if urgent > 0 {
                    Circle().fill(.orange).frame(width: 6, height: 6)
                        .help("\(urgent) tasks waiting")
                }
            }
        } else if let title = section.title {
            HStack(spacing: 8) {
                SidebarCountHeader(title: title, count: waitingCount(section), tint: sectionTint(section.id))
                if section.id == "waiting", let first = presentation.arrivals.first {
                    Spacer(minLength: 4)
                    Button { presentation.send(.select(.viewKey(first))) } label: {
                        Label("\(presentation.arrivals.count) new cards", systemImage: "arrow.up")
                            .font(.caption.weight(.semibold))
                            .padding(.horizontal, 7).padding(.vertical, 2)
                            .background(.orange.opacity(0.16), in: .capsule)
                            .foregroundStyle(.orange)
                    }
                    .buttonStyle(.plain)
                    .help("Shows the first card that arrived while you were reading")
                    .accessibilityIdentifier("sidebar.arrivals")
                }
            }
        }
    }
}

private struct WaitingSummary {
    let text: String
    let actionLabel: String
    let key: String
}

private struct MacSidebarSummary: View {
    let summary: WaitingSummary
    let open: (String) -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(summary.text).font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if !summary.actionLabel.isEmpty {
                Button { open(summary.key) } label: { Text(summary.actionLabel).multilineTextAlignment(.leading) }
                    .buttonStyle(.link)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
    }
}

private func sectionTint(_ id: String) -> Color {
    switch id {
    case "waiting": .orange
    case "tasks": .gray
    case "orchestrator": .orange
    default: .secondary
    }
}

public struct MacServiceDetail: View {
    let presentation: StoreOf<MacPresentationFeature>
    @Environment(\.openURL) private var openURL
    @Environment(\.mcpLinks) private var mcpLinks
    @Environment(\.connectionState) private var connection
    @Environment(\.connectionRecovery) private var recovery
    @State private var replying = false
    public init(presentation: StoreOf<MacPresentationFeature>) { self.presentation = presentation }
    public var body: some View {
        Group {
            if presentation.selectedViewKey?.hasPrefix("new_request") == true {
                MacNewRequestView(store: presentation.scope(state: \.newRequest, action: \.newRequest))
            } else if let document = presentation.detailDocument {
                VStack(spacing: 0) {
                    if let specs, document.specMap != nil { mapScreen(document, specs) } else { sections(document) }
                    if let specs, specs.isRead { ChangeRequestsBar(store: specs).frame(maxWidth: 640).padding(.horizontal, 24).padding(.vertical, 10) }
                }
                .background { if let specs { MacSendRequestsShortcut(store: specs, typing: replying) } }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .overlay(alignment: .top) {
                    if let error = presentation.viewError, connection.isConnected {
                        Text(error).font(.callout).foregroundStyle(.red).padding(10)
                            .background(.regularMaterial, in: .capsule).padding(.top, 10)
                    }
                }
                .overlay {
                    VStack(spacing: 0) {
                        ForEach(Array(keyedActions(document).enumerated()), id: \.offset) { _, action in
                            if let key = action.key, key.count == 1, let character = key.first {
                                Button(action.label) { perform(action) }
                                    .keyboardShortcut(KeyEquivalent(character), modifiers: [])
                                    .hidden().frame(width: 0, height: 0)
                            }
                        }
                    }.accessibilityHidden(true)
                }
                .specMapDialogs(specs)
                .confirmationDialog(
                    presentation.choosing?.description ?? presentation.choosing?.label ?? "",
                    isPresented: Binding(get: { presentation.choosing != nil }, set: { if !$0, presentation.choosing != nil { presentation.send(.menuClosed) } }),
                    titleVisibility: .visible, presenting: presentation.choosing
                ) { action in
                    ForEach(action.options, id: \.id) { option in
                        Button(option.label) { presentation.send(.menuOptionPicked(action, optionID: option.id)) }
                    }
                }
                .sheet(item: Binding(get: { presentation.composingSheetComment.map { SheetCommentID(anchor: $0.anchor) } },
                                     set: { if $0 == nil { presentation.send(.sheetCommentCancelled) } })) { composing in
                    MacSheetCommentSheet(presentation: presentation, anchor: composing.anchor)
                }
                .sheet(isPresented: Binding(get: { presentation.actionPresented }, set: { presentation.send(.actionPresented($0)) })) {
                    MacViewActionSheet(presentation: presentation, form: presentation.activeForm,
                                       onDismiss: { presentation.send(.actionPresented(false)) })
                        .frame(minWidth: editsSpecs ? 600 : 420, minHeight: editsSpecs ? 420 : 240)
                }
                .sheet(isPresented: Binding(get: { presentation.contentPresented }, set: { presentation.send(.contentPresented($0)) })) {
                    MacContentViewer(title: presentation.contentTitle, content: presentation.contentShown,
                                     loading: presentation.contentLoading,
                                     error: presentation.contentError)
                        .id(presentation.contentDigest)
                        .frame(minWidth: 620, minHeight: 420)
                        .presentationSizing(.fitted)
                }
            } else if presentation.selectedViewKey != nil,
                      case .lost(let problem) = ConnectionIndicators(connection, hasSavedData: false).cover {
                ConnectionUnavailable(problem: problem) { recovery?.retry() }
            } else if let error = presentation.viewError, connection.isConnected, showsSpecs {
                SheetFailureView(message: error) { presentation.send(.reconnected) }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let error = presentation.viewError, connection.isConnected {
                ContentUnavailableView("Couldn’t load this view", systemImage: "exclamationmark.triangle", description: Text(error))
            } else if presentation.selectedViewKey == nil {
                ContentUnavailableView("Nothing selected", systemImage: "sidebar.left",
                                       description: Text("Choose something in the sidebar."))
            } else if showsSpecs {
                ScrollView { SheetLoadingView().frame(maxWidth: 900).padding(24) }
            } else { ProgressView("Loading…") }
        }
    }

    private var specs: StoreOf<SpecMapFeature>? { presentation.scope(state: \.specs, action: \.specs) }

    private func sections(_ document: ViewDocument) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                if let title = document.title, !showsCard(document) { Text(title).font(.title2.weight(.semibold)) }
                ForEach(document.sections.filter { !presentation.state.hidesSection($0.id) && $0.id != "diff" }, id: \.id) { section in
                    Group {
                        if section.id == CardRequests.sectionID, let specs {
                            if !specs.isRead { UnreadRequestsView(store: specs).frame(maxWidth: 640, alignment: .leading) }
                        } else {
                            MacSectionView(section: section,
                                           returnReasons: presentation.returnReasons,
                                           returnedTexts: presentation.returnedTexts,
                                           onAction: perform,
                                           onReply: { presentation.send(.sendReply($0, text: $1)) },
                                           onLink: openLink,
                                           onMore: { key in
                                               if section.collapsed && section.items.isEmpty {
                                                   presentation.send(.sectionMore(section.id, key: key))
                                               } else {
                                                   presentation.send(.select(.viewKey(key)))
                                               }
                                           },
                                           onForm: { presentation.send(.beginViewForm($0)) },
                                           onContent: { presentation.send(.contentRequested($0)) },
                                           onFilledForm: { presentation.send(.sendForm($0, $1, content: $2)) },
                                           typing: { replying = $0 },
                                           specs: specs,
                                           comments: MacPassageComments(passages: { presentation.state.passages(of: $0) },
                                                                        written: { presentation.sheetComments[$0]?.text },
                                                                        onTap: { presentation.send(.sheetCommentRequested($0)) }),
                                           opened: presentation.openSections.contains(section.id),
                                           page: presentation.sectionPages[section.id],
                                           onToggle: { presentation.send(.sectionToggled(section)) },
                                           onHeaderAction: { presentation.send(.beginViewAction($0, target: section.id)) })
                        }
                    }
                    .id(section.id)
                }
            }.frame(maxWidth: 900, alignment: .leading).padding(24)
        }
        .environment(\.specEdits, presentation.specEdits)
        .environment(\.sheetHandlers, SheetHandlers(
            onComment: canComment(document) ? { presentation.send(.sheetCommentRequested($0)) } : nil,
            commented: Set(presentation.sheetComments.keys)))
    }

    @ViewBuilder private func mapScreen(_ document: ViewDocument, _ specs: StoreOf<SpecMapFeature>) -> some View {
        if let title = document.title {
            Text(title).font(.title2.weight(.semibold)).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 24).padding(.vertical, 14)
            Divider()
        }
        MacSpecMapView(store: specs, follow: openLink)
    }

    private func canComment(_ document: ViewDocument) -> Bool {
        !document.sheetAnchors.isEmpty && document.sections.flatMap(\.items).contains { item in
            if case let .card(card) = item { (card.actions + card.more).contains { $0.comments?.kind == .blocks } } else { false }
        }
    }

    private var showsSpecs: Bool { presentation.selectedViewKey?.hasPrefix("task_specs:") == true }

    private func showsCard(_ document: ViewDocument) -> Bool {
        document.sections.contains { $0.items.contains { if case let .card(card) = $0 { card.need != nil } else { false } } }
    }

    private var editsSpecs: Bool { presentation.activeForm?.submit.id?.hasPrefix("spec_edit:") == true }

    private func perform(_ action: AlondraContract.Action) {
        if let link = action.link { openLink(link) }
        else { presentation.send(.beginViewAction(action)) }
    }

    private func openLink(_ link: AlondraContract.Link) {
        switch link {
        case let .view(key):
            if presentation.selectedViewKey?.hasPrefix("task_specs:") == true, SpecEdits.isEditorForm(key) {
                presentation.send(.editSpec(key))
            } else {
                presentation.send(.select(.viewKey(key)))
            }
        case let .url(raw):
            guard let url = URL(string: raw), url.scheme?.lowercased() == "https",
                  let host = url.host?.lowercased(), host == "github.com" || host.hasSuffix(".github.com") else { return }
            openURL(url)
        case let .local(local):
            if case let .attach(session) = local {
                presentation.send(.select(.viewKey("card:\(session)")))
            } else {
                mcpLinks(link)
            }
        }
    }

    private func keyedActions(_ document: ViewDocument) -> [AlondraContract.Action] {
        document.sections.flatMap(\.items).flatMap(keyedActions)
    }
    private func keyedActions(_ item: ViewItem) -> [AlondraContract.Action] {
        switch item {
        case .card: return []
        case let .row(row): return row.actions + row.children.flatMap { $0.actions }
        case let .form(form): return [form.submit]
        case let .notice(notice): return [notice.action].compactMap { $0 }
        default: return []
        }
    }
}

public struct MacContentViewer: View {
    let title: String
    let content: MacContent
    let loading: Bool
    let error: String?

    public init(title: String, content: MacContent, loading: Bool, error: String?) {
        self.title = title; self.content = content; self.loading = loading; self.error = error
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).font(.title3.weight(.semibold))
            if loading { ProgressView("Loading…") }
            else if let error { ContentUnavailableView("Couldn’t load content", systemImage: "exclamationmark.triangle", description: Text(error)) }
            else {
                switch content {
                case let .markdown(segments):
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 6) {
                            ForEach(segments) { MarkdownSegmentView(segment: $0) }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled).padding(12)
                    }.background(.quaternary.opacity(0.25), in: .rect(cornerRadius: 8))
                case let .text(text):
                    ScrollView([.vertical, .horizontal]) {
                        Text(text).font(.body)
                            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled).padding(12)
                    }.background(.quaternary.opacity(0.25), in: .rect(cornerRadius: 8))
                }
            }
        }.padding(20).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

public struct MacViewActionSheet: View {
    let presentation: StoreOf<MacPresentationFeature>
    let form: AlondraContract.Form?
    let onDismiss: () -> Void
    public init(presentation: StoreOf<MacPresentationFeature>, form: AlondraContract.Form? = nil, onDismiss: @escaping () -> Void = {}) {
        self.presentation = presentation; self.form = form; self.onDismiss = onDismiss
    }
    private var store: StoreOf<ActionFeature> {
        presentation.scope(state: \.actionFeature, action: \.action)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let action = store.action, action.asksForClarification {
                MacClarifyForm(store: store, action: action, onDismiss: onDismiss)
            } else if let action = store.action {
                Text(action.label).font(.title3.weight(.semibold))
                ActionInputView(store: store, form: form,
                                showCommentEditor: store.action?.comments?.kind != .diffLines,
                                onReload: { field, value in presentation.send(.reloadForm(field.id, value)) },
                                onPicker: { field, source in presentation.send(.pickerOpened(field.id, source)) })
                HStack {
                    Spacer()
                    Button(store.stamp == nil ? "Cancel" : "Done") { store.send(.dismiss); onDismiss() }.keyboardShortcut(.cancelAction)
                    Button(action.label) { store.send(.submit) }
                        .buttonStyle(.borderedProminent)
                        .disabled(!action.enabled || store.inFlight)
                }
            }
        }
        .padding(24)
        .sheet(isPresented: Binding(get: { presentation.pickerFieldID != nil },
                                    set: { if !$0 { presentation.send(.pickerClosed) } })) {
            MacViewIssuePicker(presentation: presentation)
                .frame(minWidth: 440, minHeight: 360)
        }
        .actionDialogs(store)
    }
}

extension AlondraContract.Action {
    public var asksForClarification: Bool { id?.hasPrefix("clarify:") == true && presentation == .options }
}

/// The reason for asking the node to clarify, and what it should explain, if anything.
private struct MacClarifyForm: View {
    @Bindable var store: StoreOf<ActionFeature>
    let action: AlondraContract.Action
    let onDismiss: () -> Void
    @FocusState private var noteFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text(action.label).font(.title3.weight(.semibold))
                Text("The node replaces this card with a clearer one.").font(.callout).foregroundStyle(.secondary)
            }
            VStack(alignment: .leading, spacing: 6) {
                ForEach(action.options, id: \.id) { option in reason(option) }
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("What should it clarify? (optional)").font(.subheadline.weight(.semibold))
                ZStack(alignment: .topLeading) {
                    Text(verbatim: "\n\n").hidden().accessibilityHidden(true)
                    TextField(placeholder, text: Binding(get: { store.text }, set: { store.send(.textChanged($0)) }), axis: .vertical)
                        .textFieldStyle(.plain).lineLimit(6).focused($noteFocused)
                }
                .padding(10)
                .background(.quaternary.opacity(0.4), in: .rect(cornerRadius: 8))
            }
            if let error = store.error { Text(error).font(.callout).foregroundStyle(.red) }
            StallNoticeView(store: store)
            HStack {
                Spacer()
                Button("Cancel") { store.send(.dismiss); onDismiss() }.keyboardShortcut(.cancelAction)
                Button("Request clarification") { store.send(.submit) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(store.selectedOptionID == nil || !action.enabled || store.inFlight)
            }
        }
    }

    private var placeholder: String {
        if case let .text(placeholder, _, _, _) = action.input, let placeholder { return placeholder }
        return String(localized: "What should it clarify?")
    }

    private func reason(_ option: ActionOption) -> some View {
        let chosen = store.selectedOptionID == option.id
        return Button { store.send(.chooseOption(option.id)) } label: {
            HStack(spacing: 10) {
                Image(systemName: chosen ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(chosen ? Color.accentColor : .secondary)
                Text(option.label)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 10).padding(.vertical, 7)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(chosen ? Color.accentColor.opacity(0.12) : .clear, in: .rect(cornerRadius: 8))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

private struct MacViewIssuePicker: View {
    let presentation: StoreOf<MacPresentationFeature>
    private var rows: [Row] {
        presentation.pickerDocument?.sections.flatMap(\.items).compactMap { item in
            if case let .row(row) = item { row } else { nil }
        } ?? []
    }
    var body: some View {
        NavigationStack {
            List {
                if let error = presentation.pickerError {
                    Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary)
                }
                ForEach(rows, id: \.id) { row in
                    Button { presentation.send(.pickerSelected(row.id)) } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(row.title)
                            if let subtitle = row.subtitle { Text(subtitle).font(.caption).foregroundStyle(.secondary) }
                        }.frame(maxWidth: .infinity, alignment: .leading)
                    }.buttonStyle(.plain)
                }
                if rows.isEmpty, let empty = presentation.pickerDocument?.empty {
                    Text(empty.text).foregroundStyle(.secondary)
                }
            }
            .overlay { if presentation.pickerLoading && rows.isEmpty { ProgressView() } }
            .searchable(text: Binding(get: { presentation.pickerQuery },
                                      set: { presentation.send(.pickerQueryChanged($0)) }),
                        prompt: Text("Filter issues"))
            .navigationTitle(presentation.pickerDocument?.title ?? String(localized: "Issues"))
            .toolbar { ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { presentation.send(.pickerClosed) }
            } }
        }
    }
}

private struct MacViewSidebarRow: View {
    let row: Row
    let presentation: StoreOf<MacPresentationFeature>
    let filterText: String
    @ViewBuilder var body: some View {
        if let selectionTag { rowContent.tag(selectionTag) }
        else { rowContent }
    }
    @ViewBuilder private var rowContent: some View {
        Group {
            if row.icon == .node && !row.children.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    rowLabel
                    ForEach(visibleChildren, id: \.id) { child in
                        if let selection = selectionTag(for: child) {
                            Button { presentation.send(.select(selection)) } label: {
                                MacNodeTaskRow(row: child)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .contentShape(.rect)
                            }
                            .buttonStyle(.plain)
                        } else {
                            MacNodeTaskRow(row: child)
                        }
                    }
                }
            } else if row.children.isEmpty {
                rowLabel
            } else {
                DisclosureGroup(isExpanded: Binding(
                    get: { presentation.withState { $0.rowExpanded(row.id, defaultExpanded: true) } },
                    set: { presentation.send(.rowExpanded(row.id, defaultExpanded: true, expanded: $0)) }
                )) {
                    ForEach(visibleChildren, id: \.id) { child in
                        MacTaskTree(row: child, presentation: presentation)
                    }
                } label: { rowLabel }
            }
        }
        .contextMenu {
            ForEach(Array(row.actions.enumerated()), id: \.offset) { _, action in
                Button(role: action.style == .destructive ? .destructive : nil) {
                    presentation.send(.beginViewAction(action, target: cardTarget))
                } label: { Text(action.label) }
                    .disabled(!action.enabled)
            }
        }
    }
    @ViewBuilder private var rowLabel: some View {
        if row.icon == .task && !row.children.isEmpty {
            HStack(spacing: 7) {
                StatusDot(color: taskTint(row))
                Text(row.title).fontWeight(.semibold)
                Spacer(minLength: 4)
                trailingLabel
            }.font(.callout)
        } else if row.icon == .node || row.icon == .orchestrator {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    StatusDot(color: nodeTint).frame(width: 16)
                    Text(shortName(row.title)).fontWeight(.medium).lineLimit(1)
                    if row.icon == .orchestrator { Image(systemName: "sparkle").font(.caption2).foregroundStyle(.secondary) }
                    Spacer(minLength: 4)
                    trailingLabel
                }
                if let subtitle = row.subtitle {
                    Text(MarkdownBlock.line(subtitle)).font(.caption).foregroundStyle(.secondary)
                        .lineLimit(2).fixedSize(horizontal: false, vertical: true).padding(.leading, 24)
                }
                if !row.badges.isEmpty {
                    ElapsedText(row.badges).font(.caption)
                        .foregroundStyle(nodeTint == .yellow ? .orange : .secondary)
                        .lineLimit(2).fixedSize(horizontal: false, vertical: true).padding(.leading, 24)
                }
            }
            .padding(.vertical, 2)
            .help(([row.title, row.subtitle].compactMap { $0 } + row.badges.map(\.text)).filter { !$0.isEmpty }.joined(separator: " · "))
            .accessibilityElement(children: .combine)
        } else if let kind = row.kind {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(row.badges.first?.text ?? "").font(.caption2.weight(.bold)).kerning(0.8).textCase(.uppercase)
                        .foregroundStyle(MacCardPalette.kind(kind)).lineLimit(1)
                    Spacer(minLength: 4)
                    trailingLabel
                }
                Text(MarkdownBlock.line(row.title)).fontWeight(.medium).strikethrough(row.struck).lineLimit(2)
                if let subtitle = row.subtitle { Text(MarkdownBlock.line(subtitle)).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
            }
            .padding(.vertical, 3)
            .accessibilityElement(children: .combine)
        } else {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 8) {
                Image(systemName: symbol).foregroundStyle(tint).frame(width: 16)
                Text(row.title).fontWeight(.medium).strikethrough(row.struck).lineLimit(2)
                Spacer(minLength: 4)
                trailingLabel
            }
            if let subtitle = row.subtitle { Text(MarkdownBlock.line(subtitle)).font(.caption).foregroundStyle(.secondary).lineLimit(1).padding(.leading, 24) }
            if !row.badges.isEmpty && row.children.isEmpty { ElapsedText(row.badges).font(.caption).foregroundStyle(.secondary).padding(.leading, 24).lineLimit(1) }
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
        }
    }
    private var cardTarget: String? {
        guard case let .view(key)? = row.link, MacPresentationFeature.cardID(forViewKey: key) != nil else { return nil }
        return row.id
    }
    private var selectionTag: MacPresentationFeature.Selection? {
        guard case let .view(key)? = row.link else { return nil }
        return .viewKey(key)
    }
    @ViewBuilder private var trailingLabel: some View {
        if let trailing = row.trailing {
            Group {
                switch trailing {
                case let .count(value): Text(value, format: .number)
                case let .time(at, format): ViewsDateText(at, format: format)
                case let .text(value): Text(value)
                }
            }.font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        }
    }
    private var visibleChildren: [Row] {
        guard !filterText.isEmpty else { return row.children }
        return row.children.filter { child in
            let text = ([child.title, child.subtitle ?? ""] + child.badges.map(\.text)).joined(separator: " ")
            return text.localizedCaseInsensitiveContains(filterText)
        }
    }
    private var symbol: String {
        switch row.icon {
        case .question: "questionmark.bubble.fill"
        case .action: "hand.point.right.fill"
        case .document: "doc.text.fill"
        case .pullRequest: "arrow.triangle.pull"
        case .node: "cpu"
        case .orchestrator: "point.3.connected.trianglepath.dotted"
        case .mission: "scope"
        case .request: "paperplane"
        case .schedule: "calendar.badge.clock"
        case .task: "checklist"
        case .check: "checkmark.circle"
        case .branch: "arrow.branch"
        case .warning: "exclamationmark.triangle"
        default: "bell.fill"
        }
    }
    private var tint: Color {
        if !row.children.isEmpty { return color(forTaskRow: row) }
        switch row.icon {
        case .question: return .orange
        case .action: return .pink
        case .document: return .blue
        case .pullRequest: return .green
        case .notice: return .purple
        case .node: return nodeTint
        default: return .secondary
        }
    }
    private var nodeTint: Color { SidebarTint.node(row.badges.first?.tone) }
    private func taskTint(_ row: Row) -> Color {
        color(forTaskRow: row)
    }
    private func selectionTag(for row: Row) -> MacPresentationFeature.Selection? {
        guard case let .view(key)? = row.link else { return nil }
        return .viewKey(key)
    }
}

/// A task with what goes under it: a request's tasks open by default, a chain the daemon folds ("+7 waiting for
/// this") stays closed until clicked.
private struct MacTaskTree: View {
    let row: Row
    let presentation: StoreOf<MacPresentationFeature>
    var body: some View {
        if row.children.isEmpty {
            tagged(MacTaskSidebarRow(row: row))
        } else {
            DisclosureGroup(isExpanded: Binding(
                get: { presentation.withState { $0.rowExpanded(row.id, defaultExpanded: !row.folded) } },
                set: { presentation.send(.rowExpanded(row.id, defaultExpanded: !row.folded, expanded: $0)) }
            )) {
                ForEach(row.children, id: \.id) { child in
                    MacTaskTree(row: child, presentation: presentation)
                }
            } label: { tagged(MacTaskSidebarRow(row: row)) }
        }
    }
    @ViewBuilder private func tagged(_ content: MacTaskSidebarRow) -> some View {
        if case let .view(key)? = row.link {
            content.tag(MacPresentationFeature.Selection.viewKey(key))
        } else {
            content
        }
    }
}

private struct MacTaskSidebarRow: View {
    let row: Row
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 7) {
                StatusDot(color: taskColor).frame(width: 6)
                Text(row.title).fontWeight(.medium).strikethrough(row.struck).lineLimit(2)
                if let elapsed = row.badges.last(where: { $0.elapsed != nil }) {
                    Spacer(minLength: 4)
                    ElapsedText(elapsed).font(.caption.monospacedDigit()).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                }
            }
            if let line {
                Text(MarkdownBlock.line(line)).font(.caption).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }.padding(.vertical, 2).accessibilityElement(children: .combine)
    }
    private var taskColor: Color {
        color(forTaskRow: row)
    }
    /// The task's state and the fact that explains it, each once.
    private var line: String? {
        let state = row.badges.first?.text
        guard let subtitle = row.subtitle else { return state }
        guard let state, !subtitle.hasPrefix(state) else { return subtitle }
        return "\(state) · \(subtitle)"
    }
}

private struct MacNodeTaskRow: View {
    let row: Row
    var body: some View {
        HStack(spacing: 7) {
            StatusDot(color: row.struck ? .gray : taskTint).frame(width: 6)
            Text(row.title).strikethrough(row.struck).lineLimit(1)
        }
        .font(.caption).foregroundStyle(.secondary).padding(.leading, 19)
        .accessibilityElement(children: .combine)
    }
    private var taskTint: Color {
        color(forTaskRow: row)
    }
}

private func color(forTaskRow row: Row) -> Color {
        if row.struck { return .gray }
        switch row.icon {
        case .mission: return .green
        case .action: return .pink
        case .pullRequest: return .mint
        case .branch: return .indigo
        case .check: return .gray
        case .warning: return .gray
        default: break
        }
        return SidebarTint.task(row.badges.first?.tone)
}

private struct MacViewStatusGauges: View {
    let gauges: [WireGauge]
    @State private var opened: String?
    var body: some View {
        HStack(spacing: 12) {
            ForEach(Array(gauges.enumerated()), id: \.offset) { _, gauge in
                if let parts = gauge.parts {
                    Button { opened = gauge.id } label: { reading(gauge) }
                        .buttonStyle(.plain)
                        .popover(isPresented: Binding(get: { opened == gauge.id }, set: { if !$0 { opened = nil } })) {
                            MacGaugeParts(gauge: gauge, parts: parts)
                        }
                        .help(gauge.detail ?? "\(gauge.label): \(gauge.text)")
                        .accessibilityLabel("\(gauge.label): \(gauge.text)")
                } else {
                    reading(gauge)
                        .help(gauge.detail ?? "\(gauge.label): \(gauge.text)")
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel("\(gauge.label): \(gauge.text)")
                }
            }
        }.padding(.horizontal, 6)
    }
    private func reading(_ gauge: WireGauge) -> some View {
        HStack(spacing: 5) {
            MacGaugeBar(width: 28, value: gauge.neutral == true ? nil : gauge.value, level: gauge.level)
            Text(gauge.text).font(.caption).monospacedDigit().foregroundStyle(gauge.level == .hot ? .red : .secondary)
        }
        .contentShape(.rect)
    }
}

struct SheetCommentID: Identifiable {
    let anchor: SheetAnchor
    var id: String { anchor.id }
}

/// A comment on a part of a sheet: what it quotes and the person's words, kept until an action that takes comments sends it.
struct MacSheetCommentSheet: View {
    let presentation: StoreOf<MacPresentationFeature>
    let anchor: SheetAnchor

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Comment").font(.title3.weight(.semibold))
            Text(anchor.quote).font(.callout.monospaced()).foregroundStyle(.secondary)
            TextEditor(text: Binding(get: { presentation.composingSheetComment?.text ?? "" }, set: { presentation.send(.sheetCommentChanged($0)) }))
                .font(.body).frame(minHeight: 120).padding(6)
                .background(.quaternary.opacity(0.35), in: .rect(cornerRadius: 8))
            HStack {
                if presentation.sheetComments[anchor.id] != nil {
                    Button("Delete", role: .destructive) { presentation.send(.sheetCommentDeleted) }
                }
                Spacer()
                Button("Cancel") { presentation.send(.sheetCommentCancelled) }.keyboardShortcut(.cancelAction)
                Button("Save") { presentation.send(.sheetCommentSaved) }.keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
            }
        }
        .padding(20).frame(minWidth: 460)
    }
}
