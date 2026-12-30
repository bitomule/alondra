// implements: card-reading
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraMacWorkspace
import AppKit
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import XCTest

/// Runs with Spanish as the process language, which `String(localized:)` reads and the SwiftUI environment's
/// locale does not change.
@MainActor
final class MacSpanishAgeTests: XCTestCase {
    private let created = Date(timeIntervalSince1970: 1_793_069_487)

    override func setUp() async throws {
        _ = NSApplication.shared
        RelativeClock.now = { [created] in created }
    }

    func test_cardAgeInItsFirstMinuteReadsInSpanish() throws {
        XCTAssertEqual(relative(Int64(created.timeIntervalSince1970 * 1_000)), "ahora")
        XCTAssertEqual(StepsDraft.Keyword.given.localized, "Partiendo de")

        let url = try Fixtures.directory().deletingLastPathComponent().appendingPathComponent("pr-images/card-es-mac.json")
        let document = try ContractCodec.decode(ViewDocument.self, from: Data(contentsOf: url))
        var state = MacPresentationFeature.State()
        state.detailDocument = document
        state.selection = .viewKey(document.key)
        state.selectedViewKey = document.key
        let store = Store(initialState: state) { MacPresentationFeature() }
        let size = CGSize(width: 900, height: 300)
        let hosting = NSHostingView(rootView: MacServiceDetail(presentation: store)
            .environment(\.locale, Locale(identifier: "es_ES"))
            .background(Color(nsColor: .windowBackgroundColor)))
        let window = snapshotWindow(size: size)
        defer { window.close() }
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        hosting.layoutSubtreeIfNeeded()
        assertAppSnapshot(of: hosting as NSView, as: .image(size: size))
    }
}
