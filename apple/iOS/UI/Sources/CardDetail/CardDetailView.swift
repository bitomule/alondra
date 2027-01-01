// implements: iphone-duo
// implements: phone-connection
// implements: phone-connection/measurements
import AlondraAttachments
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// Any card opened in full: what it needs and why, then the sections the daemon sends (content,
/// context, history), with the card's own actions and the reply field pinned at the bottom. A
/// document's text can be commented block by block before one of the actions sends the comments.
public struct CardDetailView: View {
    @Bindable var store: StoreOf<CardDetailFeature>
    @Environment(\.openURL) private var openURL
    @Environment(\.mcpLinks) private var mcpLinks
    @FocusState private var replyFocused: Bool
    @State private var technicalOpen = false
    @State private var openFolds: Set<String> = []
    @State private var fit = AnswersFit()
    @Environment(\.dynamicTypeSize) private var typeSize
    private let part: CardPart

    public init(store: StoreOf<CardDetailFeature>, part: CardPart = .whole) {
        self.store = store
        self.part = part
    }

    private var kind: Kind { Kind(store.subject?.card?.kind) }

    public var body: some View {
        if part == .answering || part == .replying {
            Apart { answering }
        } else {
            screen
        }
    }

    private var screen: some View {
        methodDialog(specDialogs(sheets(alerts(base))))
            .sensoryFeedback(.selection, trigger: store.composing?.anchor)
            .sensoryFeedback(.success, trigger: store.comments.count) { old, new in new > old }
    }

    /// One container while the card loads and once it is read, so arriving never looks like leaving.
    private var base: some View {
        ZStack {
            if let subject = store.subject {
                reader(subject)
            } else {
                placeholder
            }
        }
        .background(DawnBackground(glow: kind.tint))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .task { store.send(.task) }
        .onContentDrawn(store.screen.document != nil) { store.send(.screen(.drawn)) }
        .onDisappear { store.send(.disappeared) }
    }

    private var specs: StoreOf<SpecMapFeature>? { store.scope(state: \.specs, action: \.specs) }

    private func specDialogs<Content: View>(_ view: Content) -> some View {
        view.specMapDialogs(specs, active: store.specs?.isCovered == false)
    }

    private func methodDialog<Content: View>(_ view: Content) -> some View {
        view.confirmationDialog(
            store.choiceTitle, isPresented: Binding(get: { store.choosing != nil }, set: { if !$0, store.choosing != nil { store.send(.menuClosed) } }),
            titleVisibility: .visible, presenting: store.choosing
        ) { action in
            ForEach(action.options, id: \.id) { option in
                Button(option.label) { store.send(.menuOptionPicked(action, optionID: option.id)) }
            }
        }
    }

    private func sheets<Content: View>(_ view: Content) -> some View {
        view
            .sheet(item: Binding(get: { store.composing }, set: { if $0 == nil { store.send(.commentCancelled) } })) { composing in
                CommentSheet(store: store, composing: composing)
            }
            .sheet(item: Binding(get: { store.composition }, set: { if $0 == nil { store.send(.compositionCancelled) } })) { composition in
                CompositionSheet(
                    composition: composition, tint: kind.tint,
                    reasonChanged: { store.send(.reasonChanged($0)) }, noteChanged: { store.send(.noteChanged($0)) },
                    cancel: { store.send(.compositionCancelled) }, send: { store.send(.compositionConfirmed) }
                )
            }
    }

    private func alerts<Content: View>(_ view: Content) -> some View {
        view
            .actionDialogs(store.scope(state: \.actions, action: \.actions))
    }

    @ViewBuilder private var placeholder: some View {
        switch store.screen.phase {
        case .missing:
            ContentUnavailableView("This screen is no longer available", systemImage: "doc.questionmark")
        case .failed(let message):
            ContentUnavailableView {
                Label("Couldn’t open it", systemImage: "doc.questionmark")
            } description: {
                Text(message)
            } actions: {
                Button("Try Again") { store.send(.screen(.retry)) }.buttonStyle(.glass)
            }
            .accessibilityIdentifier("cardDetail.failed")
        case .loading, .loaded:
            ScrollView { skeleton.padding(20) }
                .accessibilityIdentifier("cardDetail.loading")
        }
    }

    private var skeleton: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(0..<6, id: \.self) { index in
                RoundedRectangle(cornerRadius: 6)
                    .fill(Palette.hairline)
                    .frame(height: 14)
                    .frame(maxWidth: index.isMultiple(of: 3) ? 220 : .infinity, alignment: .leading)
            }
        }
        .phaseAnimator([0.45, 1]) { view, opacity in view.opacity(opacity) } animation: { _ in .easeInOut(duration: 0.8) }
    }

    @ViewBuilder private func reader(_ subject: CardDetailFeature.Subject) -> some View {
        if part == .whole { whole(subject) } else { Apart { besideList(subject) } }
    }

    private func whole(_ subject: CardDetailFeature.Subject) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                header(subject)
                ownText(subject)
                if optionsScroll(subject) { options(subject).controlSize(.large).buttonBorderShape(.capsule).font(.headline) }
            }
            .padding(.horizontal, 20).padding(.bottom, 24)
        }
        .accessibilityIdentifier("cardDetail.loaded")
        .scrollDismissesKeyboard(.interactively)
        .safeAreaBar(edge: .bottom) { actionBar(subject) }
    }

    private func besideList(_ subject: CardDetailFeature.Subject) -> some View {
        VStack(spacing: 0) {
            text(subject)
            if part == .desk, !fit.follows { measuredBar(subject) }
        }
        .background {
            Color.clear
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fit.room = $0 }
                .ignoresSafeArea(.keyboard)
        }
        .onChange(of: fit) { if !replyFocused { fit.settle() } }
        .onChange(of: replyFocused) { if !replyFocused { fit.settle() } }
    }

    private func text(_ subject: CardDetailFeature.Subject) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 20) {
                    header(subject)
                    ownText(subject)
                    if part == .desk, optionsScroll(subject) {
                        options(subject).controlSize(.large).buttonBorderShape(.capsule).font(.headline)
                    }
                }
                .padding(.horizontal, 20).padding(.bottom, 24)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fit.text = $0 }
                if part == .desk {
                    if fit.follows { measuredBar(subject) }
                    if let task = subject.card?.askingTask {
                        AskingTaskPanel(store: store, task: task).padding(20)
                    }
                }
            }
            .frame(maxWidth: Self.readableWidth, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .accessibilityIdentifier("cardDetail.loaded")
        .scrollDismissesKeyboard(.interactively)
    }

    private static let readableWidth: CGFloat = 700

    /// As tall under the text as pinned: a height that changed with the place would move it back and forth forever.
    private func measuredBar(_ subject: CardDetailFeature.Subject) -> some View {
        actionBar(subject)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: Self.readableWidth)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fit.bar = $0 }
    }

    /// The card's buttons and its reply on their own, away from its text, with the task it comes from in
    /// the room left. While a reply is written only the field is there, over the keyboard.
    @ViewBuilder private var answering: some View {
        if let subject = store.subject {
            VStack(spacing: 0) {
                GlassActionBar {
                    if part == .answering { commentHint }
                    if let specs, specs.isRead { ChangeRequestsBar(store: specs) }
                    if let error = store.actions.error { Text(error).font(.caption).foregroundStyle(Palette.rose) }
                    if part == .answering {
                        ViewThatFits(in: .vertical) {
                            options(subject)
                            ScrollView { options(subject) }.scrollBounceBehavior(.basedOnSize)
                        }
                    }
                    if let reply = subject.replyAction {
                        AttachmentStrip(store: store.scope(state: \.attachments, action: \.attachments))
                        composer(reply)
                    }
                }
                .layoutPriority(1)
                if part == .answering, let task = subject.card?.askingTask {
                    ScrollView { AskingTaskPanel(store: store, task: task).padding(20) }
                        .scrollBounceBehavior(.basedOnSize)
                }
            }
            .fixedSize(horizontal: false, vertical: part == .replying)
            .frame(maxHeight: part == .replying ? nil : .infinity, alignment: .top)
            .accessibilityIdentifier("cardDetail.answering")
        } else {
            placeholder
        }
    }

    private func ownText(_ subject: CardDetailFeature.Subject) -> some View {
        Group {
            if let attachments = subject.card?.attachments, !attachments.isEmpty {
                CardAttachmentGallery(attachments: attachments)
            }
            if let form = subject.card?.form {
                RequestedFormView(form: form, values: Binding(get: { store.formValues }, set: { store.send(.formChanged($0)) }))
            }
            ForEach(subject.sections, id: \.id) { section in
                sectionView(section)
            }
            if store.canComment, !store.requestsChanges, store.content != nil || store.contentPending || !store.sheetAnchors.isEmpty { commentsSummary }
        }
        .mutedWhileSaved()
    }

    private func header(_ subject: CardDetailFeature.Subject) -> some View {
        VStack(alignment: .leading, spacing: 20) {
            Group {
                if let card = subject.card { origin(card) }
                Text(MarkdownBlock.line(subject.title)).font(.display(.title2, weight: .bold))
                    .foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                if let card = subject.card, let meta = card.meta { subjectLine(meta, link: card.subjectLink) }
            }
            .mutedWhileSaved()
            SavedCardLine()
            headerDetail(subject).mutedWhileSaved()
        }
    }

    private func origin(_ card: AlondraContract.Card) -> some View {
        let line = [card.origin, card.timestamps.first.flatMap { relativeSince($0.at) }]
            .compactMap { $0 }.joined(separator: " · ")
        let badge = KindBadge(kind: kind, title: card.eyebrow?.text)
        let text = Text(verbatim: line).font(.caption).foregroundStyle(.secondary)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { badge; text.lineLimit(1) }
            VStack(alignment: .leading, spacing: 6) { badge; text.fixedSize(horizontal: false, vertical: true) }
        }
    }

    @ViewBuilder private func subjectLine(_ meta: String, link: AlondraContract.Link?) -> some View {
        let text = Text(meta).font(.subheadline).foregroundStyle(.secondary)
            .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
        if let link {
            Button { follow(link) } label: {
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    text
                    Text(verbatim: "›").font(.subheadline).foregroundStyle(.secondary).accessibilityHidden(true)
                }
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("cardDetail.subject")
        } else {
            text
        }
    }

    @ViewBuilder private func headerDetail(_ subject: CardDetailFeature.Subject) -> some View {
        if let card = subject.card, let need = card.need, need != subject.title {
            Text(MarkdownBlock.line(need)).font(.body.weight(.medium)).foregroundStyle(Palette.ink)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let why = subject.card?.openedText, !why.isEmpty {
            MarkdownView(markdown: Markdown(text: why)).fixedSize(horizontal: false, vertical: true)
        }
        BlockChips(blocks: subject.card?.blocks ?? [], blockedBy: subject.card?.blockedBy ?? [], open: follow)
    }

    @ViewBuilder private var commentHint: some View {
        if store.requestsChanges {
            barHint("Tap a block to request a change")
        } else if store.canComment, store.content != nil || !store.sheetAnchors.isEmpty {
            barHint("Tap a block to comment on it")
        }
    }

    private func barHint(_ hint: LocalizedStringKey) -> some View {
        Label(hint, systemImage: "hand.tap")
            .font(.footnote.weight(.medium)).foregroundStyle(kind.tint)
            .padding(.horizontal, 12).padding(.vertical, 6).glassEffect(in: .rect(cornerRadius: 16))
    }

    @ViewBuilder private func sectionView(_ section: ViewSection) -> some View {
        if section.id == "technical" {
            technicalDetail(section)
        } else if section.id == CardRequests.sectionID, let specs {
            UnreadRequestsView(store: specs)
        } else if section.collapsed, section.title != nil {
            foldedSection(section)
        } else if section.style == "callout" {
            openSection(section)
                .padding(14).frame(maxWidth: .infinity, alignment: .leading)
                .background(kind.tint.opacity(0.1), in: .rect(cornerRadius: 16, style: .continuous))
                .overlay { RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(kind.tint.opacity(0.5)) }
        } else {
            openSection(section)
        }
    }

    private func foldedSection(_ section: ViewSection) -> some View {
        let open = Binding(
            get: { openFolds.contains(section.id) },
            set: { if $0 { openFolds.insert(section.id) } else { openFolds.remove(section.id) } })
        return DisclosureGroup(isExpanded: open) {
            openSection(section, titled: false).frame(maxWidth: .infinity, alignment: .leading).padding(.top, 8)
        } label: {
            Text(section.title ?? "").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
        }
        .tint(.secondary)
        .accessibilityIdentifier("cardDetail.fold.\(section.id)")
    }

    private func technicalDetail(_ section: ViewSection) -> some View {
        DisclosureGroup(isExpanded: $technicalOpen) {
            ForEach(Array(section.items.enumerated()), id: \.offset) { _, item in
                if case .markdown(let markdown) = item {
                    Text(verbatim: markdown.text).font(.mono(.footnote)).foregroundStyle(.secondary)
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(.top, 8)
                }
            }
        } label: {
            Text(section.title ?? "").font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
        }
        .tint(.secondary)
        .accessibilityIdentifier("cardDetail.technical")
    }

    private func openSection(_ section: ViewSection, titled: Bool = true) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            if titled, let title = section.title {
                Text(title).font(.footnote.weight(.bold)).textCase(.uppercase).kerning(0.6).foregroundStyle(.secondary)
            }
            ForEach(Array(section.items.enumerated()), id: \.offset) { _, item in
                if section.id == "description", case .markdown(let markdown) = item {
                    PRDescription(markdown: markdown)
                } else if section.id == "documents", case .facts(let facts) = item {
                    DocumentLinks(facts: facts, tint: kind.tint, open: follow)
                } else if section.id == "specs" || section.id == "agent_actions", case .actions(let bar) = item {
                    ForEach(Array(bar.actions.enumerated()), id: \.offset) { _, action in barButton(action) }
                } else {
                    itemView(item)
                }
            }
        }
    }

    @ViewBuilder private func itemView(_ item: ViewItem) -> some View {
        switch item {
        case .markdown(let markdown):
            if markdown.commentable, store.canComment, let blocks = store.state.blocks(of: markdown.text) {
                commentable(markdown.text, blocks: blocks)
            } else if store.requestsChanges {
                ArtifactLinks(text: markdown.text, tint: kind.tint)
                passages(MarkdownParser.blocks(from: markdown.text))
            } else {
                ArtifactLinks(text: markdown.text, tint: kind.tint)
                MarkdownView(markdown: markdown)
            }
        case .facts(let facts):
            FactsView(facts: facts, onLink: follow)
        case .checks(let checks):
            ChecksView(checks: checks, onLink: follow)
        case .contentRef(let reference):
            contentReference(reference)
        case .row(let row):
            historyRow(row)
        case .notice(let notice):
            NoticeView(notice: notice)
        case .timeline(let timeline):
            TimelineView(timeline: timeline)
        case .specMap, .unsupported:
            UnsupportedItemView()
        case .specSheet(let sheet):
            SpecSheetView(sheet: sheet).environment(\.sheetHandlers, sheetHandlers)
        case .decisionSheet(let sheet):
            DecisionSheetView(sheet: sheet).environment(\.sheetHandlers, sheetHandlers)
        case .card, .form, .actions:
            EmptyView()
        }
    }

    private var sheetHandlers: SheetHandlers {
        SheetHandlers(
            onLink: follow, onAction: { store.send(.actionTapped($0)) },
            onComment: store.canComment ? { store.send(.blockTapped(anchor: $0.id, quote: $0.quote)) } : nil,
            commented: Set(store.comments.keys)
        )
    }

    @ViewBuilder private func contentReference(_ reference: ContentRef) -> some View {
        switch reference.kind {
        case .document:
            documentBody
        case .diff, .file:
            EmptyView()
        }
    }

    private func historyRow(_ row: Row) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: row.icon == .check ? "checkmark.circle.fill" : "clock.arrow.circlepath")
                .foregroundStyle(row.icon == .check ? Palette.sage : .secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(MarkdownBlock.line(row.title)).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                if let subtitle = row.subtitle { Text(MarkdownBlock.line(subtitle)).font(.footnote).foregroundStyle(.secondary) }
                ForEach(row.children, id: \.id) { child in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(MarkdownBlock.line(child.title)).font(.footnote).foregroundStyle(Palette.ink)
                        if let subtitle = child.subtitle { Text(MarkdownBlock.line(subtitle)).font(.caption).foregroundStyle(.secondary) }
                    }
                    .padding(.top, 4)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card.opacity(0.9), in: .rect(cornerRadius: 16, style: .continuous))
    }

    @ViewBuilder private var documentBody: some View {
        if store.contentFailed {
            ContentUnavailableView {
                Label("Couldn’t open it", systemImage: "doc.questionmark")
            } description: {
                Text("Couldn’t load this from your Mac. Try again.")
            } actions: {
                Button("Try Again") { store.send(.screen(.retry)) }.buttonStyle(.glass)
            }
            .frame(maxWidth: .infinity).padding(.top, 40)
        } else if store.contentPending {
            skeleton
        } else {
            commentableText
        }
    }

    private var commentableText: some View { commentable(store.markdown, blocks: store.blocks) }

    private func commentable(_ text: String, blocks: [MarkdownBlock]) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            ArtifactLinks(text: text, tint: kind.tint)
            if store.takesPassages {
                passages(blocks)
            } else {
                LazyVStack(alignment: .leading, spacing: 6) {
                    ForEach(MarkdownParser.segments(blocks)) { MarkdownSegmentView(segment: $0) }
                }
            }
        }
    }

    private func passages(_ blocks: [MarkdownBlock]) -> some View {
        PassageText(blocks: blocks, tint: kind.tint, purpose: store.requestsChanges ? .change : .comment) { block in
            store.requestsChanges ? store.specs?.request(onPassage: block.plainText)?.text : store.comments[block.anchor]?.text
        } onTap: { store.send(.blockTapped(anchor: $0.anchor, quote: $0.plainText)) }
    }

    private var commentsSummary: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Your comments").font(.display(.title3))
                Spacer()
                if !store.feedback.isEmpty {
                    Text(store.feedback.count, format: .number)
                        .font(.subheadline.monospacedDigit().weight(.bold)).foregroundStyle(kind.tint)
                }
            }
            if store.feedback.isEmpty {
                Text("You haven’t commented on any block yet.")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
            ForEach(store.sheetAnchors.filter { store.comments[$0.id] != nil }, id: \.id) { anchor in
                Button { store.send(.blockTapped(anchor: anchor.id, quote: anchor.quote)) } label: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("“\(ReviewFeedback.quote(anchor.quote))”")
                            .font(.footnote.italic()).foregroundStyle(.secondary).lineLimit(3)
                        Text(store.comments[anchor.id]?.text ?? "")
                            .font(.subheadline).foregroundStyle(Palette.ink)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).padding(14)
                    .background(Palette.card, in: .rect(cornerRadius: 14))
                }
                .buttonStyle(.plain)
            }
            ForEach(store.blocks.filter { store.comments[$0.anchor] != nil }) { block in
                Button { store.send(.blockTapped(anchor: block.anchor, quote: block.plainText)) } label: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("“\(ReviewFeedback.quote(block.plainText))”")
                            .font(.footnote.italic()).foregroundStyle(.secondary).lineLimit(3)
                        Text(store.comments[block.anchor]?.text ?? "")
                            .font(.subheadline).foregroundStyle(Palette.ink)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).padding(14)
                    .background(Palette.card, in: .rect(cornerRadius: 14))
                }
                .buttonStyle(.plain)
            }
        }
    }

    // MARK: The pinned actions

    private func actionBar(_ subject: CardDetailFeature.Subject) -> some View {
        GlassActionBar {
            commentHint
            if let specs, specs.isRead { ChangeRequestsBar(store: specs) }
            if let error = store.actions.error { Text(error).font(.caption).foregroundStyle(Palette.rose) }
            if !optionsScroll(subject) { options(subject) }
            if let reply = subject.replyAction {
                AttachmentStrip(store: store.scope(state: \.attachments, action: \.attachments))
                composer(reply)
            }
        }
    }

    /// Options that say what they do are stacked, each with its words under it.
    private func described(_ subject: CardDetailFeature.Subject) -> Bool {
        (subject.buttons + subject.menu).contains { $0.description != nil }
    }

    /// At accessibility sizes stacked options would cover the card, so they scroll after it.
    private func optionsScroll(_ subject: CardDetailFeature.Subject) -> Bool {
        described(subject) && typeSize.isAccessibilitySize
    }

    @ViewBuilder private func options(_ subject: CardDetailFeature.Subject) -> some View {
        if described(subject) {
            let all = subject.buttons + subject.menu
            let shown = all.count > 3 ? Array(all.prefix(2)) : all
            VStack(spacing: 10) {
                ForEach(Array(shown.enumerated()), id: \.offset) { index, action in
                    barButton(action, family: index == 0 || action.cardRole == .advance ? kind.fill : nil, alignment: .leading)
                }
                if shown.count < all.count { moreMenu(Array(all.dropFirst(shown.count)), stacked: true) }
            }
        } else if !subject.buttons.isEmpty || !subject.menu.isEmpty {
            GlassBarRow {
                if let main = subject.buttons.first { barButton(main, family: kind.fill) }
            } secondary: {
                ForEach(Array(subject.buttons.dropFirst().enumerated()), id: \.offset) { _, action in
                    barButton(action)
                }
            } accessory: { stacked in
                if !subject.menu.isEmpty { moreMenu(subject.menu, stacked: stacked) }
            }
        }
    }

    private func title(of action: AlondraContract.Action) -> String {
        guard action.comments != nil, !store.feedback.isEmpty else { return action.label }
        return "\(action.label) (\(store.feedback.count))"
    }

    @ViewBuilder private func barButton(
        _ action: AlondraContract.Action, family: Color? = nil, alignment: Alignment = .center
    ) -> some View {
        let disabled = !store.state.isSendable(action)
        VStack(spacing: 6) {
            Button {
                perform(action)
            } label: {
                GlassBarLabel(title(of: action), alignment: alignment)
                    .multilineTextAlignment(alignment == .leading ? .leading : .center)
            }
            .glassRole(action.cardRole, family: family)
            .disabled(disabled)
            ButtonCaption(action: action)
        }
    }

    private func moreMenu(_ actions: [AlondraContract.Action], stacked: Bool) -> some View {
        Menu {
            ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
                Button(action.label) { perform(action) }.disabled(!store.state.isSendable(action))
            }
        } label: {
            if stacked {
                Label("More", systemImage: "ellipsis.circle").frame(maxWidth: .infinity)
            } else {
                Image(systemName: "ellipsis.circle")
            }
        }
        .menuStyle(.button).buttonStyle(.glass)
        .accessibilityLabel("More actions")
    }

    private func composer(_ action: AlondraContract.Action) -> some View {
        let empty = !store.state.hasFeedback
        return HStack(alignment: .bottom, spacing: 8) {
            if action.attachments {
                AttachButton(store: store.scope(state: \.attachments, action: \.attachments)).mutedWhileSaved(fades: false).padding(.leading, 6).padding(.bottom, 4)
            }
            let reply = Binding(get: { store.reply }, set: { store.send(.replyChanged($0)) })
            Group {
                if action.repliesSecret {
                    SecureField(action.replyPlaceholder, text: reply).textContentType(.password)
                } else {
                    TextField(action.replyPlaceholder, text: reply, axis: .vertical)
                }
            }
                .lineLimit(1...4).focused($replyFocused)
                .padding(.leading, 16).padding(.vertical, 10)
            Button {
                replyFocused = false
                store.send(.actionTapped(action))
            } label: {
                Image(systemName: "arrow.up").font(.body.weight(.bold)).foregroundStyle(Palette.onAccent)
                    .frame(width: 34, height: 34).background(empty ? Palette.slate.opacity(0.5) : kind.tint, in: .circle)
            }
            .buttonStyle(PressStyle())
            .disabled(empty || !action.enabled)
            .padding(4)
            .accessibilityLabel("Send")
        }
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 25, style: .continuous))
    }

    private func perform(_ action: AlondraContract.Action) {
        if mcpLinks(action.link) { return }
        if case .url(let url) = action.link, let destination = URL(string: url) {
            openURL(destination)
        } else {
            store.send(.actionTapped(action))
        }
    }

    private func follow(_ link: AlondraContract.Link) {
        switch link {
        case .view(let key): store.send(.opened(ViewKey(rawValue: key)))
        case .url(let url): if let destination = URL(string: url) { openURL(destination) }
        case .local: break
        }
    }
}

private extension AlondraContract.Card {
    /// A plan's opened card does not repeat the summary its face says.
    var openedText: String? { contentRow?.kind == "plan" ? openedWhy ?? why : why }
}

/// Which part of a card a screen shows.
public enum CardPart: Equatable, Sendable {
    /// The card on a screen of its own, with its answers pinned at the bottom.
    case whole
    /// The card beside a list: its answers follow the text when both fit, and its task goes under them.
    case desk
    /// The text alone, with the answers elsewhere on screen.
    case reading
    /// The answers alone.
    case answering
    /// The reply alone, while it is written.
    case replying
}

/// Whether the answers fit right under the text, or stay pinned at the bottom.
private struct AnswersFit: Equatable {
    var text: CGFloat = 0
    var bar: CGFloat = 0
    var room: CGFloat = 0
    private(set) var follows = false

    mutating func settle() { follows = text > 0 && bar > 0 && text + bar <= room }
}

/// A view of its own for a layout only some screens use, so drawing the others never holds it on the
/// iPhone's main thread stack.
private struct Apart<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View { content() }
}
