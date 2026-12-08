import AlondraFeatures
import AppKit
import SnapshotTesting
import SwiftUI
import XCTest

/// Settings › Licenses on the Mac: Alondra's license and the third-party packages.
@MainActor
final class MacLicensesSnapshotTests: XCTestCase {
    override func setUp() async throws {
        _ = NSApplication.shared
    }

    func test_licenses() {
        let size = CGSize(width: 560, height: 760)
        let hosting = NSHostingView(rootView: NavigationStack { LicensesScreen() }
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.locale, Locale(identifier: "en_US")))
        let window = snapshotWindow(size: size)
        defer { window.close() }
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        hosting.layoutSubtreeIfNeeded()
        assertAppSnapshot(of: hosting as NSView, as: .image(perceptualPrecision: 0.98, size: size), named: "light")
    }
}
