// implements: settings-screen/models-and-prices
import AlondraContract
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// The sections of a server-drawn part of Settings, each a list of `ListRowView`s under its title;
/// a notice in a section is its footer. Absent until the view arrives; the screen showing it starts
/// `.task`.
public struct ServerSettingsSection: View {
    @Bindable var store: StoreOf<ServerSettingsFeature>
    private let showsTitle: Bool

    public init(store: StoreOf<ServerSettingsFeature>, showsTitle: Bool = true) { self.store = store; self.showsTitle = showsTitle }

    public var body: some View {
        Group {
            if let document = store.document {
                if document.sections.isEmpty, let empty = document.empty {
                    Section { Text(verbatim: empty.text).foregroundStyle(.secondary) } header: { title(document) }
                }
                ForEach(Array(document.sections.enumerated()), id: \.element.id) { index, section in
                    Section {
                        ForEach(entries(section)) { entry in
                            switch entry {
                            case .row(let row) where row.account != nil:
                                AccountRowView(row: row) { store.send(.accountOpened(row.id)) }
                            case .row(let row):
                                ListRowView(row: row, busy: busy, onAction: { store.send(.perform($0)) }, onLink: { store.send(.follow($0)) },
                                            onOption: { store.send(.performOption($0, optionID: $1)) })
                            case .note(_, let text):
                                Text(verbatim: text).font(.footnote).foregroundStyle(Palette.ember)
                            }
                        }
                        ForEach(section.actions, id: \.label) { action in
                            Button { store.send(.perform(action)) } label: { Text(verbatim: action.label) }.disabled(!action.enabled)
                            if let reason = action.disabledReason { Text(verbatim: reason).font(.footnote).foregroundStyle(.secondary) }
                        }
                        if index == document.sections.count - 1 { messages }
                    } header: {
                        VStack(alignment: .leading, spacing: 6) {
                            if index == 0 { title(document) }
                            if let heading = section.title { Text(verbatim: heading) }
                        }
                    } footer: {
                        if !notes(section).isEmpty { Text(verbatim: notes(section).joined(separator: "\n")) }
                    }
                }
            }
        }
    }

    private var busy: Set<String> {
        Set([store.actions.pending?.actionId].compactMap { $0 })
    }

    @ViewBuilder private func title(_ document: ViewDocument) -> some View {
        if showsTitle, let title = document.title { Text(verbatim: title).font(.headline).foregroundStyle(Palette.ink).textCase(nil) }
    }

    @ViewBuilder private var messages: some View {
        if let notice = store.notice {
            Label { Text(verbatim: notice) } icon: { Image(systemName: "checkmark.circle.fill") }.font(.footnote).foregroundStyle(Palette.sage)
        }
        if let error = store.error ?? store.actions.error {
            Label { Text(verbatim: error) } icon: { Image(systemName: "exclamationmark.triangle.fill") }.font(.footnote).foregroundStyle(Palette.rose)
        }
    }

    private enum Entry: Identifiable {
        case row(AlondraContract.Row)
        case note(id: String, text: String)

        var id: String {
            switch self {
            case .row(let row): row.id
            case .note(let id, _): id
            }
        }
    }

    /// Each program's notes belong under its row, not together at the foot of the section.
    private func notesFollowRows(_ section: ViewSection) -> Bool {
        store.key == .programs && section.id == "programs"
    }

    private func entries(_ section: ViewSection) -> [Entry] {
        let hidden = store.hiddenRows
        return section.items.enumerated().compactMap { index, item in
            switch item {
            case .row(let row) where !hidden.contains(row.id): .row(store.state.shown(row))
            case .notice(let notice) where notesFollowRows(section): .note(id: "note:\(index)", text: notice.text)
            default: nil
            }
        }
    }

    private func notes(_ section: ViewSection) -> [String] {
        guard !notesFollowRows(section) else { return [] }
        return section.items.compactMap { item in if case .notice(let notice) = item { notice.text } else { nil } }
    }
}

public extension View {
    /// The sheets and dialogs of a server-drawn part of Settings: an account's details, the account
    /// order and the MCP sign-in. They go once on the Form that holds its sections, never on the
    /// sections themselves: a Form gives a Group's modifiers to each of its sections, and several
    /// presenters of one sheet dismiss it as it opens, and the Settings sheet with it.
    func serverSettingsPresentations(_ store: StoreOf<ServerSettingsFeature>) -> some View {
        modifier(ServerSettingsPresentations(store: store))
    }
}

struct ServerSettingsPresentations: ViewModifier {
    @Bindable var store: StoreOf<ServerSettingsFeature>

    func body(content: Content) -> some View {
        content
            .actionDialogs(store.scope(state: \.actions, action: \.actions))
            .sheet(item: $store.accountDetail.sending(\.accountDetailPresented), onDismiss: { store.send(.accountDetailClosed) }) { row in
                AccountDetailView(row: row, onAction: { store.send(.fromAccountDetail(.perform($0))) },
                    onLink: { store.send(.fromAccountDetail(.follow($0))) }, onOption: { store.send(.fromAccountDetail(.option($0, $1))) },
                    onReorder: store.reorderAction == nil ? nil : { store.send(.fromAccountDetail(.reorder)) },
                    keyField: AccountKeyField(draft: $store.credentialDraft.sending(\.credentialDraftChanged), send: store.credentialSend,
                        onSave: { store.send(.credentialSaved) }, onRemove: { store.send(.credentialRemoved) }))
            }
            .sheet(item: $store.orderDraft.sending(\.orderDraftPresented)) { _ in AccountOrderSheet(store: store) }
            .sheet(item: $store.scope(state: \.signIn, action: \.signIn)) { signIn in
                McpSignInSheet(store: signIn)
            }
    }
}
