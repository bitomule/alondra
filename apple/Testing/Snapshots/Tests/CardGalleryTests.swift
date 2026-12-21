import AlondraContract
import AlondraiOSUI
import SnapshotTesting
import SwiftUI
import XCTest

/// Every Done, Problem and Permission card of the catalog the daemon keeps in
/// `fixtures/views/card-catalog`, read on an iPhone in light and dark, English and Spanish. It
/// writes pictures and checks nothing: it runs only with `CARD_GALLERY=1`, and
/// `tools/card_gallery.py` joins the pictures into the gallery's sheets.
@MainActor
final class CardGalleryTests: XCTestCase {
    override func setUp() async throws { ScreenStores.pinTime() }

    // spec: card-reading/gallery/captures-in-three-clients
    func test_cardGallery() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["CARD_GALLERY"] == "1" else { throw XCTSkip("writes the gallery: CARD_GALLERY=1") }
        let outputs = try XCTUnwrap(environment["TEST_UNDECLARED_OUTPUTS_DIR"])
        let root = URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
        for language in [SnapshotLanguage.english, .spanish] {
            let code = String(language.rawValue.prefix(2))
            let url = root.appendingPathComponent("fixtures/views/card-catalog/card-catalog-ios-\(code).json")
            let entries = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [[String: Any]])
            for (index, entry) in entries.enumerated() {
                let name = try XCTUnwrap(entry["name"] as? String)
                let data = try JSONSerialization.data(withJSONObject: try XCTUnwrap(entry["view"]))
                let document = try ContractCodec.decode(ViewDocument.self, from: data)
                for variant in [SnapshotVariant.light, .dark] {
                    let card = screen(variant, language: language) {
                        ScreenFrame(height: 852) { CardDetailView(store: ScreenStores.cardDetail(document)) }
                    }
                    _ = verifySnapshot(
                        of: card,
                        as: .windowImage(traits: UITraitCollection(traitsFrom: [
                            UITraitCollection(userInterfaceStyle: variant.style), UITraitCollection(displayScale: 2),
                        ])),
                        named: String(format: "%@-%@-%02d-%@", code, variant.suffix, index, name),
                        record: .all,
                        snapshotDirectory: "\(outputs)/card-gallery/ios",
                        testName: "card"
                    )
                }
            }
        }
    }
}
