import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI
import UIKit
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
        assertScreen([.light, .dark]) { ScreenFrame(height: 1200) { settings(document) } }
    }

    func test_accounts_spanish() throws {
        let document = try SampleViews.document("accounts-ios-es")
        assertScreen([.light], language: .spanish) { ScreenFrame(height: 1200) { settings(document) } }
    }

    func test_codexAccounts() throws {
        let document = try SampleViews.document("accounts-codex-ios")
        assertScreen([.light, .dark]) { ScreenFrame(height: 1200) { settings(document) } }
    }

    func test_codexAccounts_spanish() throws {
        let document = try SampleViews.document("accounts-codex-ios-es")
        assertScreen([.light, .dark], language: .spanish) { ScreenFrame(height: 1200) { settings(document) } }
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
        assertScreen([.light, .dark]) { ScreenFrame(height: 1000) { detail } }
    }

    func test_antigravityNoKey() throws {
        let detail = try keyDetail("accounts-antigravity-ios", account: "fresh")
        assertScreen([.light, .dark]) { ScreenFrame(height: 1000) { detail } }
    }

    func test_antigravityKeySaved_checkResult() throws {
        let detail = try keyDetail("accounts-antigravity-ios", account: "studio", send: CredentialSend(phase: .done("Key saved"), removing: false))
        assertScreen([.light]) { ScreenFrame(height: 1000) { detail } }
    }

    func test_antigravityKey_spanish() throws {
        let set = try keyDetail("accounts-antigravity-ios-es", account: "studio")
        assertScreen([.light, .dark], language: .spanish) { ScreenFrame(height: 1000) { set } }
    }

    func test_antigravityNoKey_spanish() throws {
        let unset = try keyDetail("accounts-antigravity-ios-es", account: "lab")
        assertScreen([.light, .dark], language: .spanish) { ScreenFrame(height: 1000) { unset } }
    }

    func test_antigravityKeySaved_checkResult_spanish() throws {
        let detail = try keyDetail("accounts-antigravity-ios-es", account: "studio", send: CredentialSend(phase: .done("Clave guardada"), removing: false))
        assertScreen([.light], language: .spanish) { ScreenFrame(height: 1000) { detail } }
    }

    // spec: antigravity-apps/apps/iphone-key-screens
    func test_antigravityKeyScreensReadWhole() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        for screen in ClientScreenTexts.keys {
            let send = screen.saved.map { CredentialSend(phase: .done($0), removing: false) }
            let detail = try keyDetail(screen.code == "es" ? "accounts-antigravity-ios-es" : "accounts-antigravity-ios", account: screen.account, send: send)
            let texts = DrawnTexts()
            let window = try reader.open(language: screen.code == "es" ? .spanish : .english) { detail.watched(by: texts) }
            defer { window.isHidden = true }
            let said = try await reader.read(window)
            assertReads(said, [screen.field] + screen.reads)
            texts.assertWhole("in \(said)")

            let buttons = ScreenReader.elements(in: window).filter { $0.accessibilityTraits.contains(.button) }.compactMap(\.accessibilityLabel)
            XCTAssertEqual(buttons.filter(ClientScreenTexts.keyButtons.contains), screen.buttons, "\(said)")

            let fields = secureFields(in: window)
            XCTAssertEqual(fields.count, 1, "the secure field of \(screen.account)")
            let field = try XCTUnwrap(fields.first)
            XCTAssertEqual(field.text ?? "", "", "a key is never filled in")
            let hint = try XCTUnwrap(field.attributedPlaceholder)
            XCTAssertEqual(hint.string, screen.field)
            XCTAssertLessThanOrEqual(hint.size().width, field.bounds.width, "«\(hint.string)» is cut")
        }
    }

    private func secureFields(in view: UIView) -> [UITextField] {
        [view as? UITextField].compactMap(\.self).filter(\.isSecureTextEntry) + view.subviews.flatMap(secureFields)
    }
}
