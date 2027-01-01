// implements: phone-connection/ahead
// implements: iphone-duo
// implements: phone-connection
// implements: phone-connection/measurements
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// What waits for the person and, under it, the tasks: the one list beside whatever is open.
public struct DeskList: View {
    let store: StoreOf<AppFeature>
    @Environment(\.connectionState) private var connection
    @Environment(\.savedSince) private var savedSince

    public init(store: StoreOf<AppFeature>) { self.store = store }

    private var triage: StoreOf<TriageFeature> { store.scope(state: \.triage, action: \.triage) }
    private var tasks: StoreOf<TasksFeature> { store.scope(state: \.tasks, action: \.tasks) }

    public var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    TriageNotices(store: triage)
                    waiting
                    tasksHeader.padding(.top, 28)
                    if let line = store.tasks.screen.document?.status.programs {
                        ProgramsSettingsLine(line: line) { store.send(.settingsPresented(true)) }
                            .padding(.horizontal, 20).padding(.top, 12)
                    }
                    TasksContent(store: tasks, open: open).savedSince(store.tasks.screen.document?.savedAt)
                }
                .padding(.vertical, 12)
                .animation(.smooth, value: store.triage.orderedIDs)
                .animation(.smooth, value: store.tasks.board)
            }
            .onChange(of: store.deskSelection) { _, selection in
                if let card = selection?.cardID { withAnimation(.smooth) { proxy.scrollTo(card) } }
            }
        }
        .asksAhead(as: "desk")
        .environment(\.openView, store.deskSelection)
        .refreshable { await tasks.send(.refresh).finish() }
        .task { await triage.send(.task).finish() }
        .task { await tasks.send(.task).finish() }
        .onContentDrawn(store.triage.screen.document) { triage.send(.screen(.drawn)) }
        .onDisappear { if store.triage.listsQueue { triage.send(.disappeared) } }
        .actionDialogs(tasks.scope(state: \.actions, action: \.actions))
        .accessibilityIdentifier("desk.list")
    }

    private var indicators: ConnectionIndicators {
        ConnectionIndicators(connection, hasSavedData: store.triage.screen.document != nil, savedSince: savedSince)
    }

    private func open(_ link: AlondraContract.Link) {
        if case .view(let key) = link { store.send(.deskOpened(ViewKey(rawValue: key))) } else { tasks.send(.open(link)) }
    }

    @ViewBuilder private var waiting: some View {
        VStack(alignment: .leading, spacing: 4) {
            DeskHeading(title: store.triage.queueTitle ?? String(localized: "Waiting for You"), count: store.triage.orderedIDs.count)
            ConnectionLine(indicators.line, alert: Palette.rose) {
                if let summary = store.triage.headerText { Text(verbatim: summary).foregroundStyle(.secondary) }
            }
            .font(.footnote.weight(.medium))
        }
        .padding(.horizontal, 20)
        if let error = store.triage.loadError, indicators.cover == .none {
            VStack(alignment: .leading, spacing: 10) {
                Text(error).font(.subheadline).foregroundStyle(.secondary)
                Button("Try Again") { triage.send(.screen(.retry)) }.buttonStyle(.glass)
            }
            .padding(20)
        } else if store.triage.screen.document == nil {
            ProgressView().frame(maxWidth: .infinity, minHeight: 88)
        } else if store.triage.orderedIDs.isEmpty {
            Label("Nothing is waiting for you", systemImage: "sunrise.fill")
                .font(.subheadline).foregroundStyle(.secondary)
                .padding(.horizontal, 20).padding(.top, 14)
        } else {
            VStack(spacing: 2) {
                ForEach(store.triage.orderedIDs, id: \.self) { id in
                    DeskCardRow(card: store.triage.cards[id: id]?.card, isNew: store.triage.arrivals.contains(id),
                                isOpen: store.deskSelection?.cardID == id) { store.send(.deskOpened(.card(id))) }
                        .leads(toCard: id, showing: store.triage.cards[id: id]?.card)
                        .id(id)
                }
            }
            .padding(.horizontal, 12).padding(.top, 10)
            .mutedWhileSaved()
        }
    }

    private var tasksHeader: some View {
        DeskHeading(title: String(localized: "Tasks"), count: store.tasks.board?.active.count).padding(.horizontal, 20)
    }
}

private struct DeskHeading: View {
    let title: String
    let count: Int?

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(verbatim: title).font(.display(.title2, weight: .bold)).foregroundStyle(Palette.ink)
            Spacer(minLength: 8)
            if let count, count > 0 {
                Text(count, format: .number).font(.subheadline.weight(.semibold).monospacedDigit())
                    .foregroundStyle(.secondary).contentTransition(.numericText())
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

private struct DeskCardRow: View {
    let card: AlondraContract.Card?
    let isNew: Bool
    let isOpen: Bool
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(alignment: .top, spacing: 12) {
                let kind = Kind(card?.kind)
                Glyph(symbol: kind.symbol, tint: kind.tint)
                VStack(alignment: .leading, spacing: 2) {
                    Text(MarkdownBlock.line(card?.title ?? String(repeating: "—", count: 18)))
                        .font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink).lineLimit(2)
                    if let meta = card?.meta {
                        Text(verbatim: meta).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                if isNew {
                    Circle().fill(Palette.dawn).frame(width: 8, height: 8).padding(.top, 6).accessibilityLabel("New")
                }
            }
            .redacted(reason: card == nil ? .placeholder : [])
            .padding(.horizontal, 12).padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(isOpen ? Palette.card : .clear, in: .rect(cornerRadius: 18, style: .continuous))
            .overlay { if isOpen { RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Palette.hairline) } }
            .contentShape(.rect)
        }
        .buttonStyle(PressStyle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isOpen ? .isSelected : [])
        .accessibilityIdentifier("desk.card")
    }
}
