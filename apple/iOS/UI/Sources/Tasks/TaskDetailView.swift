// implements: phone-connection/ahead
// implements: phone-connection/measurements
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// One task: its state and what its node reports, what the node is doing right now and
/// needs, how far its steps, subagents and workflows have got, what runs in the background and what
/// it said last, what it waits for from you, its request, pull requests, dependencies, documents,
/// options and the commands it lets through without asking, with interrupt, relaunch,
/// cancel and reopen and a composer to
/// write to its node.
public struct TaskDetailView: View {
    @Bindable var store: StoreOf<TaskDetailFeature>
    @Environment(\.referenceDate) private var referenceDate
    @Environment(\.locale) private var locale
    @Environment(\.sharesBackground) private var besideList

    public init(store: StoreOf<TaskDetailFeature>) { self.store = store }

    public var body: some View {
        Group {
            if let detail = store.detail {
                ScrollView {
                    VStack(alignment: .leading, spacing: 24) {
                        if besideList { status(detail).padding(.bottom, -8) }
                        header(detail)
                        notices(detail)
                        activity(detail)
                        needs(detail)
                        waiting(detail)
                        progress(detail.steps, fallback: String(localized: "Steps"), symbol: "checklist")
                        progress(detail.subagents, fallback: String(localized: "Subagents"), symbol: "person.2")
                        progress(detail.subagentsFinished, fallback: String(localized: "Finished subagents"), symbol: "person.2")
                        progress(detail.workflows, fallback: String(localized: "Workflows"), symbol: "flowchart")
                        background(detail)
                        lastMessage(detail)
                        request(detail)
                        pullRequests(detail)
                        dependencies(detail)
                        documents(detail)
                        stages(detail)
                        specs(detail)
                        options(detail)
                        allowed(detail)
                        actions(detail)
                    }
                    .padding(.horizontal, 20)
                    .padding(.top, 4)
                    .padding(.bottom, 32)
                }
                .asksAhead(as: store.screen.key.rawValue)
                .scrollDismissesKeyboard(.interactively)
                .safeAreaBar(edge: .bottom) { if detail.message != nil { composer(detail) } }
            } else {
                ScrollView {
                    ScreenPhaseView(phase: store.screen.phase, missing: "This task is gone") { store.send(.task) }
                }
            }
        }
        .background(DawnBackground(glow: TaskStyle.tint(tone: store.detail?.stateTone)))
        .navigationTitle(besideList ? "" : store.detail?.title ?? "")
        .toolbar {
            if !besideList, let detail = store.detail {
                ToolbarItem(placement: .principal) { status(detail) }
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .task { await store.send(.task).finish() }
        .onContentDrawn(store.screen.document) { store.send(.screen(.drawn)) }
        .actionDialogs(store.scope(state: \.actions, action: \.actions))
        .sensoryFeedback(.success, trigger: store.composer.stamp) { _, new in new != nil }
    }

    private func open(_ link: AlondraContract.Link?) {
        if let link { store.send(.open(link)) }
    }

    /// "since 5 min ago", under the task's state in the navigation bar.
    private func since(_ date: Date) -> Text {
        let now = referenceDate ?? .now
        return abs(date.timeIntervalSince(now)) < 45
            ? Text("since now")
            : Text("since \(RelativeTime.phrase(for: date, relativeTo: now, locale: locale))")
    }

    /// The task's state, in the navigation bar or, beside a list, over the title: its glyph, which pulses while it works, the state in
    /// its tint and since when. The glyph is drawn at a fixed size: a toolbar grows a symbol to its
    /// own icon size, which overflowed `Glyph`'s circle.
    private func status(_ detail: TaskDetail) -> some View {
        let tint = TaskStyle.tint(tone: detail.stateTone)
        return HStack(spacing: 8) {
            Image(systemName: TaskStyle.symbol(tone: detail.stateTone))
                .resizable()
                .scaledToFit()
                .fontWeight(.bold)
                .foregroundStyle(tint)
                .frame(width: 11, height: 11)
                .frame(width: 24, height: 24)
                .background(tint.opacity(0.15), in: .circle)
                .symbolEffect(.pulse, options: .repeating, isActive: detail.stateTone == .accent)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                if let state = detail.state {
                    Text(MarkdownBlock.line(state))
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(tint)
                        .lineLimit(detail.since == nil && detail.runTime == nil ? 2 : 1)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let date = detail.since {
                    since(date)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if let runTime = detail.runTime {
                    HStack(spacing: 4) {
                        Image(systemName: "timer").accessibilityHidden(true)
                        Text(verbatim: runTime.title)
                        ElapsedText(runTime.label).monospacedDigit()
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private func header(_ detail: TaskDetail) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(verbatim: detail.title)
                .font(.display(.largeTitle, weight: .bold))
                .foregroundStyle(Palette.ink)
                .fixedSize(horizontal: false, vertical: true)
            if let request = detail.request {
                Text("from “\(request.text)”")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.leading)
            }
            if !detail.readings.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(detail.readings.enumerated(), id: \.offset) { _, reading in
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            Text(verbatim: reading.label).foregroundStyle(.secondary)
                            Text(verbatim: reading.value)
                                .foregroundStyle(reading.tone.map { TaskStyle.tint(tone: $0) } ?? Palette.ink)
                                .lineLimit(2)
                        }
                        .font(.caption)
                    }
                }
                .accessibilityElement(children: .combine)
            }
            if let now = detail.now {
                Label {
                    Text(verbatim: now.text)
                } icon: {
                    Image(systemName: "clock")
                }
                .font(.mono(.footnote))
                .foregroundStyle(Palette.sky)
                .lineLimit(3)
            }
        }
    }

    @ViewBuilder private func notices(_ detail: TaskDetail) -> some View {
        let retries = detail.mergeRetries.filter { !store.optimistic.hides($0.id) }
        if !detail.notices.isEmpty || !retries.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                ForEach(detail.notices.enumerated(), id: \.offset) { _, notice in
                    let tint = TaskStyle.tint(tone: notice.tone)
                    Label {
                        Text(verbatim: notice.text)
                            .foregroundStyle(Palette.ink)
                            .fixedSize(horizontal: false, vertical: true)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(tint)
                    }
                    .font(.subheadline)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(16)
                    .background(tint.opacity(0.12), in: .rect(cornerRadius: 18, style: .continuous))
                    .accessibilityElement(children: .combine)
                }
                ForEach(retries, id: \.id) { retry($0) }
            }
        }
    }

    @ViewBuilder private func retry(_ action: WireAction) -> some View {
        if action.options.isEmpty {
            ActionButton(title: action.label, symbol: Self.symbol(for: action), tint: Self.tint(for: action)) {
                store.send(.perform(action))
            }
        } else {
            Menu {
                ForEach(action.options, id: \.id) { option in
                    Button(option.label) { store.send(.choose(action, option)) }
                }
            } label: {
                ActionButtonLabel(title: action.label, symbol: Self.symbol(for: action), tint: Self.tint(for: action))
            }
        }
    }

    @ViewBuilder private func activity(_ detail: TaskDetail) -> some View {
        if !detail.activity.elements.isEmpty {
            DetailSection(title: detail.activity.title ?? String(localized: "Right now"), symbol: "wrench.and.screwdriver") {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(detail.activity.elements) { ActivityLine(activity: $0) }
                }
                .padding(16)
            }
        }
    }

    @ViewBuilder private func needs(_ detail: TaskDetail) -> some View {
        if let needs = detail.needs.elements.first {
            DetailSection(title: detail.needs.title ?? String(localized: "What it needs"), symbol: "hand.raised") {
                MarkdownView(markdown: needs).padding(16)
            }
        }
    }

    @ViewBuilder private func progress(_ section: TaskDetail.Section<TaskDetail.Progress>, fallback: String, symbol: String) -> some View {
        if !section.elements.isEmpty {
            DetailSection(title: section.title ?? fallback, symbol: symbol, collapsed: section.collapsed, count: section.count) {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(section.elements.enumerated(), id: \.offset) { _, item in ProgressLine(item: item) }
                }
                .padding(16)
            }
        }
    }

    @ViewBuilder private func background(_ detail: TaskDetail) -> some View {
        activities(detail.background, fallback: String(localized: "Running in the background"))
        activities(detail.backgroundFinished, fallback: String(localized: "Finished in the background"))
    }

    @ViewBuilder private func activities(_ section: TaskDetail.Section<TaskDetail.Activity>, fallback: String) -> some View {
        if !section.elements.isEmpty {
            DetailSection(title: section.title ?? fallback, symbol: "square.stack.3d.up", collapsed: section.collapsed, count: section.count) {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(section.elements) { BackgroundRow(activity: $0) }
                }
                .padding(16)
            }
        }
    }

    @ViewBuilder private func lastMessage(_ detail: TaskDetail) -> some View {
        if let message = detail.lastMessage {
            DetailSection(title: message.title ?? String(localized: "What it said last"), symbol: "text.bubble") {
                VStack(alignment: .leading, spacing: 8) {
                    MarkdownView(markdown: message.markdown)
                    if let at = message.at {
                        TimeText(raw: at).font(.caption).foregroundStyle(.tertiary)
                    }
                }
                .padding(16)
            }
        }
    }

    private func composer(_ detail: TaskDetail) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            AttachmentStrip(store: store.scope(state: \.composer.attachmentPicker, action: \.composer.attachmentPicker))
            HStack(alignment: .bottom, spacing: 10) {
                HStack(alignment: .bottom, spacing: 4) {
                    AttachButton(store: store.scope(state: \.composer.attachmentPicker, action: \.composer.attachmentPicker))
                        .padding(.leading, 6).padding(.bottom, 4)
                    TextField(composerPlaceholder(detail.message), text: Binding(get: { store.message }, set: { store.send(.messageChanged($0)) }),
                              axis: .vertical)
                        .lineLimit(1...5)
                        .padding(.trailing, 16).padding(.vertical, 12)
                }
                .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22))
                Button { store.send(.send) } label: {
                    Image(systemName: "arrow.up")
                        .font(.body.weight(.bold)).frame(width: 26, height: 26)
                }
                .buttonStyle(.glassProminent).buttonBorderShape(.circle).tint(Palette.dawn)
                .disabled(!store.canSend)
                .accessibilityLabel("Send")
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 8)
    }

    private func composerPlaceholder(_ action: WireAction?) -> String {
        if case .text(let placeholder, _, _, _)? = action?.input, let placeholder { return placeholder }
        return String(localized: "Write a message")
    }

    @ViewBuilder private func waiting(_ detail: TaskDetail) -> some View {
        if !detail.waiting.elements.isEmpty {
            DetailSection(title: detail.waiting.title ?? String(localized: "Waiting for You"), symbol: "tray.full") {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(detail.waiting.elements, id: \.id) { card in
                        Button {
                            open(card.link)
                        } label: {
                            HStack(spacing: 10) {
                                KindBadge(kind: Kind(card))
                                Text(verbatim: card.title)
                                    .font(.subheadline.weight(.medium))
                                    .foregroundStyle(Palette.ink)
                                    .lineLimit(2)
                                    .multilineTextAlignment(.leading)
                                Spacer(minLength: 0)
                                Image(systemName: "chevron.right")
                                    .font(.caption.weight(.bold))
                                    .foregroundStyle(.tertiary)
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(PressStyle())
                        .leads(to: card.screenAhead)
                    }
                }
                .padding(16)
            }
        }
    }

    @ViewBuilder private func request(_ detail: TaskDetail) -> some View {
        if let text = detail.requestText.elements.first {
            DetailSection(title: detail.requestText.title ?? String(localized: "Request"), symbol: "text.quote", collapsed: detail.requestText.collapsed) {
                Text(verbatim: text)
                    .font(.body)
                    .foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(16)
            }
        }
    }

    @ViewBuilder private func pullRequests(_ detail: TaskDetail) -> some View {
        if !detail.pullRequests.elements.isEmpty {
            DetailSection(title: detail.pullRequests.title ?? String(localized: "Pull requests"), symbol: "arrow.triangle.merge") {
                VStack(spacing: 0) {
                    ForEach(Array(detail.pullRequests.elements.enumerated()), id: \.element.id) { index, row in
                        Button {
                            open(row.link)
                        } label: {
                            PullRequestLine(row: row)
                        }
                        .buttonStyle(PressStyle())
                        .overlay(alignment: .top) { if index > 0 { Hairline() } }
                    }
                }
            }
        }
    }

    @ViewBuilder private func dependencies(_ detail: TaskDetail) -> some View {
        if !detail.dependencies.elements.isEmpty {
            DetailSection(title: detail.dependencies.title ?? String(localized: "Dependencies"), symbol: "link") {
                VStack(spacing: 0) {
                    ForEach(Array(detail.dependencies.elements.enumerated()), id: \.element.id) { index, row in
                        Button {
                            open(row.link)
                        } label: {
                            DependencyLine(row: row)
                        }
                        .buttonStyle(PressStyle())
                        .overlay(alignment: .top) { if index > 0 { Hairline() } }
                    }
                }
            }
        }
    }

    @ViewBuilder private func documents(_ detail: TaskDetail) -> some View {
        if !detail.documents.elements.isEmpty {
            DetailSection(title: detail.documents.title ?? String(localized: "Documents"), symbol: "doc.text") {
                VStack(spacing: 0) {
                    ForEach(Array(detail.documents.elements.enumerated()), id: \.element.id) { index, row in
                        Button {
                            open(row.link)
                        } label: {
                            HStack(spacing: 12) {
                                Image(systemName: "doc.text")
                                    .font(.title3)
                                    .foregroundStyle(Palette.sky)
                                    .frame(width: 22)
                                Text(verbatim: row.title)
                                    .font(.body.weight(.semibold))
                                    .foregroundStyle(Palette.ink)
                                    .multilineTextAlignment(.leading)
                                Spacer(minLength: 0)
                                Image(systemName: "chevron.right")
                                    .font(.caption.weight(.bold))
                                    .foregroundStyle(.tertiary)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 13)
                            .contentShape(.rect)
                        }
                        .buttonStyle(PressStyle())
                        .overlay(alignment: .top) { if index > 0 { Hairline() } }
                    }
                }
            }
        }
    }

    @ViewBuilder private func stages(_ detail: TaskDetail) -> some View {
        if !detail.stages.elements.isEmpty {
            DetailSection(title: detail.stages.title ?? String(localized: "Stages"), symbol: "person.3.sequence") {
                VStack(spacing: 0) { factLines(detail.stages.elements) }
            }
        }
    }

    @ViewBuilder private func specs(_ detail: TaskDetail) -> some View {
        if !detail.specs.elements.isEmpty {
            DetailSection(title: detail.specs.title ?? "Specs", symbol: "checklist.checked") {
                VStack(spacing: 0) {
                    factLines(detail.specs.elements)
                    if let button = detail.specsLink {
                        Button { open(button.link) } label: {
                            HStack {
                                Text(verbatim: button.label)
                                Spacer(minLength: 12)
                                Image(systemName: "chevron.right")
                                    .font(.footnote.weight(.semibold))
                                    .foregroundStyle(.tertiary)
                                    .accessibilityHidden(true)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 13)
                            .contentShape(.rect)
                        }
                        .accessibilityIdentifier("task.specs.open")
                        .leads(to: detail.specsAhead)
                        .overlay(alignment: .top) { Hairline() }
                    }
                }
            }
        }
    }

    private func factLines(_ facts: [Fact]) -> some View {
        ForEach(facts.enumerated(), id: \.offset) { index, fact in
            HStack(alignment: .firstTextBaseline) {
                Text(verbatim: fact.label)
                Spacer(minLength: 12)
                Text(verbatim: fact.value)
                    .foregroundStyle(fact.tone == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(TaskStyle.tint(tone: fact.tone)))
                    .multilineTextAlignment(.trailing)
            }
            .accessibilityElement(children: .combine)
            .padding(.horizontal, 16)
            .padding(.vertical, 13)
            .overlay(alignment: .top) { if index > 0 { Hairline() } }
        }
    }

    @ViewBuilder private func options(_ detail: TaskDetail) -> some View {
        if !detail.options.elements.isEmpty {
            DetailSection(title: detail.options.title ?? String(localized: "Options"), symbol: "slider.horizontal.3") {
                VStack(spacing: 0) {
                    ForEach(Array(detail.options.elements.enumerated()), id: \.offset) { index, fact in
                        Group {
                            if let priority = detail.priorityMenu(for: fact) {
                                priorityMenu(priority, value: fact.value)
                            } else {
                                HStack(alignment: .firstTextBaseline) {
                                    Text(verbatim: fact.label)
                                    Spacer(minLength: 12)
                                    Text(verbatim: fact.value)
                                        .foregroundStyle(.secondary)
                                        .multilineTextAlignment(.trailing)
                                }
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 13)
                        .overlay(alignment: .top) { if index > 0 { Hairline() } }
                    }
                }
            }
        }
    }

    private func priorityMenu(_ priority: WireAction, value: String) -> some View {
        let shown = store.optimistic.hides(priority.id) ? store.choices[priority.id ?? ""] ?? value : value
        return Menu {
            ForEach(priority.options, id: \.id) { option in
                Button { store.send(.choose(priority, option)) } label: {
                    Text(option.label)
                    if let description = option.description { Text(description) }
                }
            }
        } label: {
            HStack(alignment: .firstTextBaseline) {
                Text(verbatim: priority.label).foregroundStyle(Palette.ink)
                Spacer(minLength: 12)
                Text(verbatim: shown).foregroundStyle(Palette.dawn)
                Image(systemName: "chevron.up.chevron.down").font(.caption).foregroundStyle(.secondary)
            }
            .contentShape(.rect)
        }
        .accessibilityIdentifier("task.priority")
    }

    /// A revoked grant leaves at once and comes back with the error if the daemon refuses.
    @ViewBuilder private func allowed(_ detail: TaskDetail) -> some View {
        let shown = detail.allowed.elements.filter { !store.optimistic.hides($0.revoke?.id) }
        if !shown.isEmpty {
            DetailSection(title: detail.allowed.title ?? String(localized: "Allowed in this task"), symbol: "checkmark.shield") {
                VStack(spacing: 0) {
                    ForEach(shown.enumerated(), id: \.element.id) { index, grant in
                        GrantLine(grant: grant) { revoke in store.send(.perform(revoke)) }
                            .overlay(alignment: .top) { if index > 0 { Hairline() } }
                    }
                }
            }
        }
    }

    @ViewBuilder private func actions(_ detail: TaskDetail) -> some View {
        let shown = [detail.interrupt, detail.resume, detail.relaunch, detail.pause, detail.modelSelection, detail.cancel, detail.reopen].compactMap(\.self).filter { !store.optimistic.hides($0.id) }
        if !shown.isEmpty {
            VStack(spacing: 10) {
                ForEach(shown, id: \.id) { action in
                    ActionButton(
                        title: action.label, symbol: Self.symbol(for: action), tint: Self.tint(for: action)
                    ) { store.send(.perform(action)) }
                }
            }
        }
    }

    private static func symbol(for action: WireAction) -> String {
        switch action.command {
        case "relaunch", "merge": "arrow.triangle.2.circlepath"
        case "interrupt", "force_stop": "stop.circle"
        case "resume": "play.circle"
        case "pause": "pause.circle"
        case "cancel": "xmark.circle"
        default: "arrow.clockwise"
        }
    }

    private static func tint(for action: WireAction) -> Color {
        switch action.command {
        case "relaunch", "merge": Palette.sage
        case "interrupt", "force_stop": Palette.ember
        case "resume": Palette.sky
        case "cancel": Palette.rose
        case "reopen": Palette.sky
        default: Palette.slate
        }
    }
}

private struct PullRequestLine: View {
    let row: Row

    var body: some View {
        let state = row.badges.first
        let tint = TaskStyle.tint(icon: row.icon, tone: state?.tone)
        HStack(spacing: 10) {
            Glyph(symbol: TaskStyle.symbol(icon: row.icon, struck: row.struck), tint: tint, size: .small)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: row.title)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Palette.ink)
                    .multilineTextAlignment(.leading)
                if let task = row.subtitle {
                    Text(verbatim: task)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.leading)
                }
                if let state {
                    Text(verbatim: state.text)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(tint)
                }
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.right")
                .font(.caption.weight(.bold))
                .foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
        .contentShape(.rect)
    }
}

private struct DependencyLine: View {
    let row: Row

    var body: some View {
        let tint = TaskStyle.tint(icon: row.icon, tone: row.badges.first?.tone)
        HStack(spacing: 10) {
            Glyph(symbol: TaskStyle.symbol(icon: row.icon, struck: row.struck), tint: tint, size: .small)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: row.title)
                    .font(.body.weight(.medium))
                    .foregroundStyle(row.struck ? AnyShapeStyle(.secondary) : AnyShapeStyle(Palette.ink))
                    .strikethrough(row.struck)
                    .multilineTextAlignment(.leading)
                if let state = row.subtitle {
                    Text(verbatim: state)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(tint)
                }
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.right")
                .font(.caption.weight(.bold))
                .foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
        .contentShape(.rect)
    }
}

