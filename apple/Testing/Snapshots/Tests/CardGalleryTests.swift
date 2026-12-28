// implements: card-reading
// implements: spec-summaries/captures
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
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
                        ScreenFrame(height: 1000) { CardDetailView(store: ScreenStores.cardDetail(document)) }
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

    /// A plan, its specs and a result that open with a summary, in Spanish.
    func test_summariesGallery() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["CARD_GALLERY"] == "1" else { throw XCTSkip("writes the gallery: CARD_GALLERY=1") }
        let outputs = try XCTUnwrap(environment["TEST_UNDECLARED_OUTPUTS_DIR"])
        for (index, (name, document)) in try Fixtures.summaries("ios").enumerated() {
            await drawDiagrams(of: document)
            let content = try summaryScreen(document)
            for variant in [SnapshotVariant.light, .dark] {
                _ = verifySnapshot(
                    of: screen(variant, language: .spanish) { ScreenFrame(height: 1100) { content } },
                    as: .windowImage(traits: UITraitCollection(traitsFrom: [
                        UITraitCollection(userInterfaceStyle: variant.style), UITraitCollection(displayScale: 2),
                    ])),
                    named: String(format: "es-%@-%02d-%@", variant.suffix, index, name),
                    record: .all,
                    snapshotDirectory: "\(outputs)/visual-summaries/ios",
                    testName: "card"
                )
            }
        }
    }

    private func summaryScreen(_ document: ViewDocument) throws -> AnyView {
        guard let map = SpecMapFeature.State(document: document, client: .ios), document.key.hasPrefix("task_specs:") else {
            return AnyView(CardDetailView(store: ScreenStores.cardDetail(document)))
        }
        return AnyView(SpecMapScreen(store: Store(initialState: map) { SpecMapFeature() }) { _ in })
    }
}

/// Lays out the diagrams of a card before it is captured: until then the app shows their code.
@MainActor
func drawDiagrams(of document: ViewDocument) async {
    let size = UIFontMetrics(forTextStyle: .subheadline)
        .scaledValue(for: 14, compatibleWith: UITraitCollection(preferredContentSizeCategory: .large)).rounded()
    for source in Fixtures.diagrams(of: document) { _ = await MermaidRenderCache.shared.rendering(.init(source: source, size: size)) }
}
