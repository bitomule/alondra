// implements: delivery-card/captures
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// The specs of a plan on the phone: the plan, a change to approved specs, a delivery, a decision and
/// every state a screen of specs can be in.
@MainActor
final class SpecSheetSnapshotTests: XCTestCase {
    private static let files = StoredFiles { _ in SpecSheetFixtures.mockupPNG }

    override func setUp() async throws {
        if let url = URL(string: SpecSheetFixtures.imageURL), let attachment = StoredImage.attachment(url) {
            _ = try await Self.files.fetch(attachment)
        }
        let size = UIFontMetrics(forTextStyle: .subheadline)
            .scaledValue(for: 14, compatibleWith: UITraitCollection(preferredContentSizeCategory: .large)).rounded()
        _ = await MermaidRenderCache.shared.rendering(.init(source: SpecSheetFixtures.diagram, size: size))
    }

    private func assertSpecs<Content: View>(
        file: StaticString = #filePath, testName: String = #function, line: UInt = #line, @ViewBuilder _ content: () -> Content
    ) {
        assertComponent(file: file, testName: testName, line: line) {
            content()
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .background(Palette.night)
                .environment(\.storedFiles, Self.files)
                .environment(\.sheetHandlers, SheetHandlers(onComment: { _ in }, commented: ["billing.partial/together"]))
        }
    }

    func test_plan() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.plan()) }
    }

    func test_amendment() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.amendment()) }
    }

    func test_delivery() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.delivery()) }
    }

    func test_deliveryWithEvidenceNotAvailable() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.delivery(evidenceAvailable: false)) }
    }

    func test_deliveryFolded() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.deliveryFolded()) }
    }

    func test_validatingNow() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.validating()) }
    }

    func test_decision() {
        assertSpecs { DecisionSheetView(sheet: SpecSheetFixtures.decision()) }
    }

    func test_fortyScenarios() {
        assertSpecs { SpecSheetView(sheet: SpecSheetFixtures.forty()) }
    }

    func test_noSpecs() throws {
        let notice = try SpecSheetFixtures.notice("This plan changes no spec.", tone: .neutral)
        assertSpecs { ViewItemRenderer(item: .notice(notice)) }
    }

    func test_unreadableSpec() throws {
        let notice = try SpecSheetFixtures.notice("Its specs cannot be read: specs/billing/partial.feature:4: unknown tag @idd", tone: .warning)
        assertSpecs { ViewItemRenderer(item: .notice(notice)) }
    }

    func test_loading() {
        assertSpecs { SheetLoadingView() }
    }

    func test_failedToLoadWithRetry() {
        assertSpecs { SheetFailureView(message: "Couldn’t load this from your Mac. Try again.") {} }
    }

    func test_savingAndNotConfirmed() {
        assertSpecs {
            SpecSheetView(sheet: SpecSheetFixtures.plan())
                .environment(\.sheetSaving, ["task_specs:t-1:scenario:c1": .saving, "task_specs:t-1:scenario:c2": .overdue])
        }
    }

    func test_pictureViewer() {
        assertSpecs {
            SheetPictureViewer(part: SpecSheetFixtures.plan().parts[1], picture: SpecSheetFixtures.picture, files: Self.files)
                .frame(height: 640)
        }
    }

    func test_stepsEditor() {
        assertSpecs { StepsEditorHost(text: SpecSheetFixtures.steps) }
    }

    func test_stepsThatAreNotStepsStayText() {
        assertSpecs { StepsEditorHost(text: "Some words that are not a step yet") }
    }

    func test_mermaidEditorWithItsPreview() {
        assertSpecs { MermaidEditorHost(code: SpecSheetFixtures.diagram) }
    }

    func test_formWithTheFieldTheMacRefused() throws {
        let form = try ContractCodec.decode(WireForm.self, from: Data(Self.form.utf8))
        var state = ActionFeature.State(dataEpoch: "e", client: .ios, lang: "en")
        state.action = form.submit
        state.fields = form.initialValues
        state.fieldError = ActionFeature.FieldError(field: "steps", message: "Line 2: a step starts with Given, When, Then, And or But")
        let store = Store(initialState: state) { ActionFeature() }
        assertSpecs { ActionInputView(store: store, form: form) }
    }

    /// The card of a final delivery whose pull request is open, with its eight captures of light and
    /// dark screens in Spanish and English already downloaded: each drawn whole, with its file name.
    func test_deliveryCaptures() throws {
        ScreenStores.pinTime()
        let document = try Fixtures.document("card-pr-captures")
        let files = try capturesDownloaded(document)
        let traits = UITraitCollection(traitsFrom: [UITraitCollection(userInterfaceStyle: .light), UITraitCollection(displayScale: 1)])
        let view = screen {
            ScreenFrame(height: 1400) { CardDetailView(store: ScreenStores.cardDetail(document)) }
                .environment(\.cardAttachmentFiles, files)
        }
        let strategy = Snapshotting<UIImage, UIImage>.image(precision: 1, perceptualPrecision: 0.98, scale: 1)
            .pullback { (view: AnyView) in MainActor.assumeIsolated { drawInKeyWindow(view, size: nil, traits: traits, placed: untilTheImagesDraw) } }
        assertAppSnapshot(of: view, as: strategy.asRecorded, named: "light")
    }

    /// The captures as the app keeps them once downloaded: one file per digest in a folder the test removes.
    private func capturesDownloaded(_ document: ViewDocument) throws -> CardAttachmentFiles {
        let source = try Fixtures.directory().deletingLastPathComponent().appendingPathComponent("delivery-captures")
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("delivery-captures-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let attachments = document.sections.flatMap(\.items).flatMap { item -> [Attachment] in
            if case .card(let card) = item { card.attachments } else { [] }
        }
        XCTAssertEqual(attachments.count, 8)
        for attachment in attachments {
            let digest = try XCTUnwrap(attachment.digest)
            try FileManager.default.copyItem(at: source.appendingPathComponent(attachment.name), to: folder.appendingPathComponent("\(digest).png"))
        }
        return CardAttachmentFiles(directory: folder, download: { _, _, _ in XCTFail("a capture already downloaded was asked again") }, isGone: { _ in false })
    }

    private static let submit = #"{"id":"spec_edit:t-1@7~sc-c1","label":"Save the scenario","style":"primary","role":"advance","presentation":"button","input":{"kind":"none"},"attachments":false,"enabled":true}"#
    private static let form = #"{"id":"task_specs-scenario","fields":[{"id":"title","label":"Title","kind":{"kind":"text"},"value":"Part of an order","required":true,"reload_on_change":false},{"id":"steps","label":"Steps","kind":{"kind":"steps","placeholder":"Given …"},"value":"Given a paid order of 30 EUR\nSomething odd\nThen 20 EUR are left","required":true,"reload_on_change":false}],"submit":"# + submit + #"}"#
}

private struct StepsEditorHost: View {
    @State var text: String
    var body: some View { StepsEditorView(text: $text, placeholder: "Given …") }
}

private struct MermaidEditorHost: View {
    @State var code: String
    var body: some View { MermaidEditorView(code: $code) }
}

/// Each image tile decodes its picture after it appears: the run loop turns until the screen draws
/// the same pixels for half a second, so the capture holds the pictures and not their spinners.
/// Each drawing is released before the next: a tall screen at the device's scale takes 40 MB.
@MainActor
private func untilTheImagesDraw() {
    guard let view = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).flatMap(\.windows)
        .first(where: \.isKeyWindow)?.rootViewController?.view else { return }
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.preferredRange = .standard
    let renderer = UIGraphicsImageRenderer(bounds: view.bounds, format: format)
    var previous: Data?
    var stable = 0
    for _ in 0..<500 where stable < 25 {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        let current = autoreleasepool {
            renderer.pngData { _ in view.drawHierarchy(in: view.bounds, afterScreenUpdates: true) }
        }
        stable = current == previous ? stable + 1 : 0
        previous = current
    }
}
