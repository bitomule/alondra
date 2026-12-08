import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI
import XCTest

/// Settings › Claude accounts as the daemon serves it to the iPhone.
@MainActor
final class ClaudeAccountsSnapshotTests: XCTestCase {
    private func settings(_ document: ViewDocument) -> some View {
        var state = ServerSettingsFeature.State(key: .accounts)
        state.document = document
        let store = Store(initialState: state) { ServerSettingsFeature() }
        return Form { ServerSettingsSection(store: store) }
            .scrollContentBackground(.hidden)
            .background(DawnBackground())
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
    }

    func test_accounts() throws {
        let document = try SampleViews.document("accounts-ios")
        assertScreen { ScreenFrame(height: 1200) { settings(document) } }
    }

    func test_codexAccounts() throws {
        let document = try SampleViews.document("accounts-codex-ios")
        assertScreen { ScreenFrame(height: 1200) { settings(document) } }
    }

    /// The settings of a named Antigravity account, opened from the list, with its key section.
    private func keyDetail(_ name: String, account: String, send: CredentialSend? = nil) throws -> some View {
        let document = try SampleViews.document(name)
        let row = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> AlondraContract.Row? in
            if case let .row(row) = item, row.account?.key.account == account { row } else { nil }
        }.first)
        return AccountDetailView(row: row, onAction: { _ in }, onLink: { _ in }, onOption: { _, _ in },
            keyField: AccountKeyField(draft: .constant(""), send: send, onSave: {}, onRemove: {}))
    }

    func test_antigravityKeySet() throws {
        let detail = try keyDetail("accounts-antigravity-ios", account: "studio")
        assertScreen { ScreenFrame(height: 1000) { detail } }
    }

    func test_antigravityNoKey() throws {
        let detail = try keyDetail("accounts-antigravity-ios", account: "fresh")
        assertScreen { ScreenFrame(height: 1000) { detail } }
    }

    func test_antigravityKeySaved_checkResult() throws {
        let detail = try keyDetail("accounts-antigravity-ios", account: "studio", send: CredentialSend(phase: .done("Key saved"), removing: false))
        assertScreen { ScreenFrame(height: 1000) { detail } }
    }

}
