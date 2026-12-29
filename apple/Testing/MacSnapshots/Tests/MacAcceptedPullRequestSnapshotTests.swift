// implements: merge-queue
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraMacWorkspace
import AppKit
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import XCTest

/// The Mac's screen of a task whose accepted pull request could not be brought up to date.
@MainActor
final class MacAcceptedPullRequestSnapshotTests: XCTestCase {
    private let size = CGSize(width: 900, height: 800)

    override func setUp() async throws {
        _ = NSApplication.shared
        RelativeClock.now = { Date(timeIntervalSince1970: 1_790_762_400) }
    }

    private func document(_ name: String) throws -> ViewDocument {
        let environment = ProcessInfo.processInfo.environment
        let root = URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
        return try ContractCodec.decode(ViewDocument.self, from: Data(contentsOf: root.appendingPathComponent("fixtures/views/cards/\(name).json")))
    }

    private func assertTask(_ name: String, appearance: NSAppearance.Name = .aqua, spanish: Bool = false, named: String, testName: String = #function) throws {
        let document = try document(name)
        var state = MacPresentationFeature.State()
        state.sidebarDocument = try self.document("sidebar-mac")
        state.detailDocument = document
        state.selection = .viewKey(document.key)
        state.selectedViewKey = document.key
        let store = Store(initialState: state) { MacPresentationFeature() }
        let hosting = NSHostingView(rootView: MacServiceDetail(presentation: store)
            .environment(\.locale, spanish ? Locale(identifier: "es_ES") : .current)
            .background(Color(nsColor: .windowBackgroundColor)))
        let window = snapshotWindow(size: size)
        defer { window.close() }
        window.appearance = NSAppearance(named: appearance)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        hosting.layoutSubtreeIfNeeded()
        assertAppSnapshot(of: hosting as NSView, as: .image(perceptualPrecision: 0.98, size: size), named: named, testName: testName)
    }

    func test_taskDetail_notUpToDate() throws {
        try assertTask("task-update-failed-mac", named: "light")
    }
}
