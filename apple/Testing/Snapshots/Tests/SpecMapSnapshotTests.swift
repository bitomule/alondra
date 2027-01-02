// implements: spec-map-apps
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// The specs of a task on the iPhone, one capture per screen: English, light and the default text
/// size. What it says in Spanish is read in `SpecMapScreenTests`.
@MainActor
final class SpecMapSnapshotTests: XCTestCase {
    override func setUp() async throws {
        ScreenStores.pinTime()
        for url in SpecMapMac.mockups {
            if let attachment = URL(string: url).flatMap(StoredImage.attachment) { _ = try await SpecMapScreens.files.fetch(attachment) }
        }
        await draw(try SpecMapMac.diagrams())
    }

    private func draw(_ diagrams: Set<String>) async {
        let size = UIFontMetrics(forTextStyle: .subheadline)
            .scaledValue(for: 14, compatibleWith: UITraitCollection(preferredContentSizeCategory: .large)).rounded()
        for diagram in diagrams { _ = await MermaidRenderCache.shared.rendering(.init(source: diagram, size: size)) }
    }

    private func assertSpecs<Content: View>(height: CGFloat = 852, testName: String = #function, line: UInt = #line, @ViewBuilder _ content: () -> Content) {
        assertScreen([.light], inWindow: true, testName: testName, line: line) {
            ScreenFrame(height: height) { content().environment(\.storedFiles, SpecMapScreens.files) }
        }
    }

    private func assertCard(_ mac: SpecMapMac, height: CGFloat = 852, testName: String = #function, line: UInt = #line) throws {
        let store = try SpecMapScreens.card(mac)
        assertSpecs(height: height, testName: testName, line: line) { CardDetailView(store: store) }
    }

    private func assertNode(_ id: String, _ mac: SpecMapMac, height: CGFloat = 852, testName: String = #function, line: UInt = #line) throws {
        let screen = try SpecMapScreens.node(id, mac)
        assertSpecs(height: height, testName: testName, line: line) { screen }
    }

    func test_planWithTheSummaryOfItsSpecs() throws { try assertCard(SpecMapMac(), height: 1400) }
    func test_planWithRequestsNotSent() throws { try assertCard(SpecMapMac(requests: SpecMapMac.three)) }
    func test_planWhoseMapIsNotRead() throws {
        let mac = try SpecMapMac(requests: SpecMapMac.three)
        mac.hideMap(true)
        try assertCard(mac, height: 1400)
    }
    func test_summary() throws {
        let screen = try SpecMapScreens.summary(SpecMapMac())
        assertSpecs(height: 1400) { screen }
    }
    func test_component() throws { try assertNode("component:billing", SpecMapMac()) }
    func test_componentWithItsDiagramAsAList() throws {
        let screen = try SpecMapScreens.node("component:billing", SpecMapMac())
        assertSpecs { screen.environment(\.opensDiagramsAsLists, true) }
    }
    func test_spec() throws { try assertNode(SpecMapMac.partial, SpecMapMac()) }
    func test_changedSpecWithItsDiff() throws { try assertNode(SpecMapMac.refunds, SpecMapMac()) }
    func test_newScenario() throws { try assertNode(SpecMapMac.part, SpecMapMac(illustrated: true), height: 2000) }
    func test_changedScenario() throws { try assertNode(SpecMapMac.full, SpecMapMac()) }
    func test_barOverTheNodeWithARequest() throws { try assertNode(SpecMapMac.partial, SpecMapMac(requests: SpecMapMac.three)) }
    func test_delivery() throws { try assertCard(SpecMapMac(.delivery, taking: .done), height: 1100) }
    func test_scenarioOfADelivery() throws { try assertNode(SpecMapMac.atOnce, SpecMapMac(.delivery, taking: .done)) }

    func test_listOfRequests() throws {
        let store = try SpecMapScreens.specs(SpecMapMac(requests: SpecMapMac.three))
        assertScreen([.light], inWindow: true) { ChangeRequestsList(store: store).frame(height: 852) }
    }

    func test_aRefusedRequestWithItsReason() async throws {
        let mac = try SpecMapMac()
        mac.refuse("At most 100 requested changes wait at once: send them first")
        let store = try SpecMapScreens.specs(mac)
        store.send(.actionTapped(try XCTUnwrap(store.map.action("ask")), node: SpecMapMac.atOnce))
        store.send(.draftChanged("Also cover a refund cancelled halfway"))
        await store.send(.draftSaved).finish()
        let draft = try XCTUnwrap(store.draft)
        assertScreen([.light], inWindow: true) { ChangeDraftSheet(store: store, draft: draft).frame(height: 500) }
    }

    func test_planWithoutSpecs() throws {
        let store = SpecMapScreens.plain(try Fixtures.document("card-delivery-plan"))
        assertSpecs { CardDetailView(store: store) }
    }

    // spec: spec-map-apps/captures/captures-judged
    func test_everyScreenReadsWhatTheDaemonWroteInBothLanguages() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        await draw(try SpecMapMac.diagrams(invented: true))
        for language in [SnapshotLanguage.english, .spanish] {
            let spanish = language == .spanish
            for scene in SpecMapGallery.scenes {
                let content = try gallery(scene, spanish: spanish), texts = DrawnTexts()
                let mockups = try scene.mockups(spanish: spanish)
                let window = try reader.open(height: mockups.isEmpty ? 4000 : ScreenReader.tallestDrawn, language: language) {
                    Group { if scene.showsList { content } else { NavigationStack { content } } }
                        .environment(\.storedFiles, SpecMapScreens.files).environment(\.opensDiagramsAsLists, scene.opensDiagramsAsLists).watched(by: texts)
                }
                defer { window.isHidden = true }
                let said = try await reader.read(window)
                try scene.assertReads(said, spanish: spanish)
                texts.assertWhole("in \(scene.name): \(said)")
                for part in mockups {
                    let frame = try reader.element(part.alt, in: window).accessibilityFrame
                    XCTAssertGreaterThan(try reader.picture(of: window).vivid(within: frame), 1000, "«\(part.title)» is not drawn")
                }
            }
        }
    }

    /// Writes the pictures of the pull request and checks nothing: `tools/card_gallery.py` joins them into sheets.
    func test_gallery() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["CARD_GALLERY"] == "1" else { throw XCTSkip("writes the gallery: CARD_GALLERY=1") }
        let outputs = try XCTUnwrap(environment["TEST_UNDECLARED_OUTPUTS_DIR"])
        await draw(try SpecMapMac.diagrams(invented: true))
        for language in [SnapshotLanguage.english, .spanish] {
            let spanish = language == .spanish
            for (index, scene) in SpecMapGallery.scenes.enumerated() {
                let content = try gallery(scene, spanish: spanish)
                for variant in [SnapshotVariant.light, .dark] {
                    let picture = screen(variant, language: language) {
                        ScreenFrame(height: scene.phoneHeight) { content.environment(\.storedFiles, SpecMapScreens.files).environment(\.opensDiagramsAsLists, scene.opensDiagramsAsLists) }
                    }
                    let traits = UITraitCollection(traitsFrom: [UITraitCollection(userInterfaceStyle: variant.style), UITraitCollection(displayScale: 2)])
                    _ = verifySnapshot(
                        of: picture, as: .windowImage(traits: traits),
                        named: String(format: "%@-%@-%02d-%@", String(language.rawValue.prefix(2)), variant.suffix, index, scene.name),
                        record: .all, snapshotDirectory: "\(outputs)/spec-map-apps/ios", testName: "card"
                    )
                }
            }
        }
    }

    private func gallery(_ scene: SpecMapGallery.Scene, spanish: Bool) throws -> AnyView {
        guard scene.view != nil else { return AnyView(CardDetailView(store: SpecMapScreens.plain(try SpecMapGallery.planWithoutSpecs(spanish: spanish)))) }
        let mac = try SpecMapGallery.mac(scene, spanish: spanish)
        if scene.showsList { return AnyView(ChangeRequestsList(store: try SpecMapScreens.specs(mac))) }
        if let node = scene.node { return AnyView(try SpecMapScreens.node(node, mac)) }
        if scene.opensMap { return AnyView(try SpecMapScreens.summary(mac)) }
        return AnyView(CardDetailView(store: try SpecMapScreens.card(mac)))
    }
}
