import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraMacWorkspace
import AppKit
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import XCTest

/// Every Done, Problem and Permission card of the catalog the daemon keeps in
/// `fixtures/views/card-catalog`, read in the Mac window in light and dark, English and Spanish. It
/// writes pictures and checks nothing: it runs only with `CARD_GALLERY=1`, and
/// `tools/card_gallery.py` joins the pictures into the gallery's sheets.
@MainActor
final class MacCardGalleryTests: XCTestCase {
    override func setUp() async throws {
        _ = NSApplication.shared
        RelativeClock.now = { Date(timeIntervalSince1970: 1_790_762_400) }
    }

    // spec: card-reading/gallery/captures-in-three-clients
    func test_cardGallery() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["CARD_GALLERY"] == "1" else { throw XCTSkip("writes the gallery: CARD_GALLERY=1") }
        let outputs = try XCTUnwrap(environment["TEST_UNDECLARED_OUTPUTS_DIR"])
        let root = URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
        let size = CGSize(width: 900, height: 720)
        for code in ["en", "es"] {
            let url = root.appendingPathComponent("fixtures/views/card-catalog/card-catalog-mac-\(code).json")
            let entries = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [[String: Any]])
            for (index, entry) in entries.enumerated() {
                let name = try XCTUnwrap(entry["name"] as? String)
                let data = try JSONSerialization.data(withJSONObject: try XCTUnwrap(entry["view"]))
                let document = try ContractCodec.decode(ViewDocument.self, from: data)
                var state = MacPresentationFeature.State()
                state.detailDocument = document
                state.selection = .viewKey(document.key)
                state.selectedViewKey = document.key
                let store = Store(initialState: state) { MacPresentationFeature() }
                let view = MacServiceDetail(presentation: store)
                    .environment(\.locale, Locale(identifier: code == "es" ? "es_ES" : "en_US"))
                for (theme, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
                    let hosting = NSHostingView(rootView: view.background(Color(nsColor: .windowBackgroundColor)))
                    let window = snapshotWindow(size: size)
                    defer { window.close() }
                    window.appearance = NSAppearance(named: appearance)
                    window.contentView = hosting
                    hosting.frame = CGRect(origin: .zero, size: size)
                    hosting.layoutSubtreeIfNeeded()
                    _ = verifySnapshot(
                        of: hosting as NSView,
                        as: .image(size: size),
                        named: String(format: "%@-%@-%02d-%@", code, theme, index, name),
                        record: .all,
                        snapshotDirectory: "\(outputs)/card-gallery/mac",
                        testName: "card"
                    )
                }
            }
        }
    }
}
