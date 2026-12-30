// implements: delivery-card/captures
// implements: design-choices/a-question-with-several-designs-reads-well-in-every-app
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraMacWorkspace
import AppKit
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import XCTest

/// The specs of a plan in the Mac window: wide, where the steps and the mockup of a scenario sit side
/// by side, and narrow; the plan, a change, a delivery, a decision and every state a screen of specs
/// can be in, each in light and dark and in English and Spanish.
@MainActor
final class MacSpecSheetSnapshotTests: XCTestCase {
    private static let files = StoredFiles { _ in SpecSheetFixtures.mockupPNG }

    override func setUp() async throws {
        _ = NSApplication.shared
        if let url = URL(string: SpecSheetFixtures.imageURL), let attachment = StoredImage.attachment(url) {
            _ = try await Self.files.fetch(attachment)
        }
        _ = await MermaidRenderCache.shared.rendering(.init(source: SpecSheetFixtures.diagram, size: 14))
    }

    private func assertSpecs<Content: View>(
        width: CGFloat = 900, height: CGFloat, file: StaticString = #filePath, testName: String = #function, line: UInt = #line,
        @ViewBuilder _ content: (Bool) -> Content
    ) {
        let size = CGSize(width: width, height: height)
        for spanish in [false, true] {
            for (name, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
                let view = content(spanish)
                    .padding(24)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .background(Color(nsColor: .windowBackgroundColor))
                    .environment(\.locale, spanish ? Locale(identifier: "es_ES") : Locale(identifier: "en_US"))
                    .environment(\.storedFiles, Self.files)
                    .environment(\.sheetHandlers, SheetHandlers(onComment: { _ in }, commented: ["billing.partial/together"]))
                let hosting = NSHostingView(rootView: view)
                let window = snapshotWindow(size: size)
                defer { window.close() }
                window.appearance = NSAppearance(named: appearance)
                window.contentView = hosting
                hosting.frame = CGRect(origin: .zero, size: size)
                hosting.layoutSubtreeIfNeeded()
                XCTAssertTrue(settle(hosting), "The \(name) capture never stopped changing", file: file, line: line)
                assertAppSnapshot(of: hosting as NSView, as: .image(perceptualPrecision: 0.98, size: size),
                                  named: spanish ? "\(name)_es" : name, file: file, testName: testName, line: line)
            }
        }
    }

    func test_planInAWideWindow() {
        assertSpecs(height: 1500) { SpecSheetView(sheet: SpecSheetFixtures.plan(spanish: $0)) }
    }

    func test_planInANarrowWindow() {
        assertSpecs(width: 440, height: 2300) { SpecSheetView(sheet: SpecSheetFixtures.plan(spanish: $0)) }
    }

    func test_amendment() {
        assertSpecs(height: 1200) { SpecSheetView(sheet: SpecSheetFixtures.amendment(spanish: $0)) }
    }

    func test_delivery() {
        assertSpecs(height: 1700) { SpecSheetView(sheet: SpecSheetFixtures.delivery(spanish: $0)) }
    }

    func test_deliveryWithEvidenceNotAvailable() {
        assertSpecs(height: 1500) { SpecSheetView(sheet: SpecSheetFixtures.delivery(spanish: $0, evidenceAvailable: false)) }
    }

    func test_deliveryFolded() {
        assertSpecs(height: 3000) { SpecSheetView(sheet: SpecSheetFixtures.deliveryFolded(spanish: $0)) }
    }

    func test_validatingNow() {
        assertSpecs(height: 360) { SpecSheetView(sheet: SpecSheetFixtures.validating(spanish: $0)) }
    }

    func test_decision() {
        assertSpecs(height: 520) { DecisionSheetView(sheet: SpecSheetFixtures.decision(spanish: $0)) }
    }

    func test_fortyScenarios() {
        assertSpecs(height: 1300) { SpecSheetView(sheet: SpecSheetFixtures.forty(spanish: $0)) }
    }

    func test_noSpecs() throws {
        let notice = try [SpecSheetFixtures.notice("This plan changes no spec.", tone: .neutral), SpecSheetFixtures.notice("Este plan no cambia ninguna spec.", tone: .neutral)]
        assertSpecs(height: 120) { ViewItemRenderer(item: .notice(notice[$0 ? 1 : 0])) }
    }

    func test_unreadableSpec() throws {
        let notice = try [
            SpecSheetFixtures.notice("Its specs cannot be read: specs/billing/partial.feature:4: unknown tag @idd", tone: .warning),
            SpecSheetFixtures.notice("Sus specs no se pueden leer: specs/billing/partial.feature:4: etiqueta desconocida @idd", tone: .warning),
        ]
        assertSpecs(height: 140) { ViewItemRenderer(item: .notice(notice[$0 ? 1 : 0])) }
    }

    func test_loading() {
        assertSpecs(height: 420) { _ in SheetLoadingView() }
    }

    func test_failedToLoadWithRetry() {
        assertSpecs(height: 220) { SheetFailureView(message: $0 ? "No se pudo cargar desde tu Mac. Inténtalo de nuevo." : "Couldn’t load this from your Mac. Try again.") {} }
    }

    func test_savingAndNotConfirmed() {
        assertSpecs(height: 1500) {
            SpecSheetView(sheet: SpecSheetFixtures.plan(spanish: $0))
                .environment(\.sheetSaving, ["task_specs:t-1:scenario:c1": .saving, "task_specs:t-1:scenario:c2": .overdue])
        }
    }

    func test_pictureViewer() {
        assertSpecs(width: 800, height: 600) { spanish in
            SheetPictureViewer(part: SpecSheetFixtures.plan(spanish: spanish).parts[1], picture: SpecSheetFixtures.picture, files: Self.files)
        }
    }


    private static let stepsEditorHeight: CGFloat = 1200

    func test_stepsEditor() {
        assertSpecs(width: 600, height: Self.stepsEditorHeight) { _ in StepsEditorHost(text: SpecSheetFixtures.steps) }
    }

    func test_stepsEditorCaptureIsTheSettledDrawing() async throws {
        let size = CGSize(width: 600, height: Self.stepsEditorHeight)
        let hosting = NSHostingView(rootView: StepsEditorHost(text: SpecSheetFixtures.steps)
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Color(nsColor: .windowBackgroundColor)))
        let window = snapshotWindow(size: size)
        defer { window.close() }
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        func pixels() throws -> Data {
            hosting.layoutSubtreeIfNeeded()
            let representation = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
            hosting.cacheDisplay(in: hosting.bounds, to: representation)
            return Data(bytes: try XCTUnwrap(representation.bitmapData), count: representation.bytesPerRow * representation.pixelsHigh)
        }
        XCTAssertTrue(settle(hosting))
        let captured = try pixels()
        try await Task.sleep(for: .seconds(1))
        XCTAssertTrue(captured == (try pixels()), "The capture changed after it was taken")
    }

    func test_mermaidEditorWithItsPreview() {
        assertSpecs(width: 600, height: 700) { _ in MermaidEditorHost(code: SpecSheetFixtures.diagram) }
    }

    func test_formWithTheFieldTheMacRefused() throws {
        let form = try ContractCodec.decode(WireForm.self, from: Data(Self.form.utf8))
        var state = ActionFeature.State(dataEpoch: "e", client: .mac, lang: "en")
        state.action = form.submit
        state.fields = form.initialValues
        state.fieldError = ActionFeature.FieldError(field: "steps", message: "Line 2: a step starts with Given, When, Then, And or But")
        let store = Store(initialState: state) { ActionFeature() }
        assertSpecs(width: 600, height: 700) { _ in ActionInputView(store: store, form: form) }
    }

    /// The card of a final delivery whose pull request is open, with its eight captures of light and
    /// dark screens in Spanish and English already downloaded: each drawn whole, with its file name.
    func test_deliveryCaptures() throws {
        let size = CGSize(width: 900, height: 1300)
        for spanish in [false, true] {
            let root = try Self.fixtures()
            let detail = try ContractCodec.decode(ViewDocument.self, from: Data(contentsOf: root.appendingPathComponent("cards/card-pr-captures\(spanish ? "-es" : "")-mac.json")))
            var state = MacPresentationFeature.State()
            state.sidebarDocument = try ContractCodec.decode(ViewDocument.self, from: Data(contentsOf: root.appendingPathComponent("cards/sidebar-mac\(spanish ? "-es" : "").json")))
            state.detailDocument = detail
            state.selection = .viewKey(detail.key)
            state.selectedViewKey = detail.key
            let files = try capturesDownloaded(detail, from: root.appendingPathComponent("delivery-captures"))
            for (name, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
                let store = Store(initialState: state) { MacPresentationFeature() }
                let view = MacServiceDetail(presentation: store)
                    .environment(\.cardAttachmentFiles, files)
                    .environment(\.locale, spanish ? Locale(identifier: "es_ES") : Locale(identifier: "en_US"))
                    .background(Color(nsColor: .windowBackgroundColor))
                let hosting = NSHostingView(rootView: view)
                let window = snapshotWindow(size: size)
                defer { window.close() }
                window.appearance = NSAppearance(named: appearance)
                window.contentView = hosting
                hosting.frame = CGRect(origin: .zero, size: size)
                hosting.layoutSubtreeIfNeeded()
                window.makeFirstResponder(nil)
                alignSnapshotViewportToTop(hosting)
                XCTAssertTrue(settle(hosting, stableTurns: 50), "The \(name) capture never stopped changing")
                assertAppSnapshot(of: hosting as NSView, as: .image(perceptualPrecision: 0.98, size: size), named: spanish ? "\(name)_es" : name)
            }
        }
    }

    /// A question with three designs of a screen, in Spanish. It writes pictures and checks nothing: it runs only with
    /// `CARD_GALLERY=1`, and `tools/card_gallery.py` joins them.
    func test_designsGallery() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["CARD_GALLERY"] == "1" else { throw XCTSkip("writes the gallery: CARD_GALLERY=1") }
        let outputs = try XCTUnwrap(environment["TEST_UNDECLARED_OUTPUTS_DIR"])
        let size = CGSize(width: 900, height: 1200)
        let document = try Fixtures.designs("mac")
        var state = MacPresentationFeature.State()
        state.detailDocument = document
        state.selection = .viewKey(document.key)
        state.selectedViewKey = document.key
        let files = try capturesDownloaded(document, from: Self.fixtures().appendingPathComponent("design-choices"), count: 3)
        for (name, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
            let hosting = NSHostingView(rootView: MacServiceDetail(presentation: Store(initialState: state) { MacPresentationFeature() })
                .environment(\.cardAttachmentFiles, files)
                .environment(\.locale, Locale(identifier: "es_ES"))
                .background(Color(nsColor: .windowBackgroundColor)))
            let window = snapshotWindow(size: size)
            defer { window.close() }
            window.appearance = NSAppearance(named: appearance)
            window.contentView = hosting
            hosting.frame = CGRect(origin: .zero, size: size)
            hosting.layoutSubtreeIfNeeded()
            window.makeFirstResponder(nil)
            alignSnapshotViewportToTop(hosting)
            XCTAssertTrue(settle(hosting, stableTurns: 50), "The \(name) capture never stopped changing")
            _ = verifySnapshot(
                of: hosting as NSView, as: .image(size: size), named: "es-\(name)-00-pregunta",
                record: .all, snapshotDirectory: "\(outputs)/design-choices/mac", testName: "card"
            )
        }
    }

    private static func fixtures() throws -> URL {
        let environment = ProcessInfo.processInfo.environment
        return URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main").appendingPathComponent("fixtures/views")
    }

    /// The captures as the app keeps them once downloaded: one file per digest in a folder the test removes.
    private func capturesDownloaded(_ document: ViewDocument, from source: URL, count: Int = 8) throws -> CardAttachmentFiles {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("delivery-captures-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let attachments = document.sections.flatMap(\.items).flatMap { item -> [Attachment] in
            if case .card(let card) = item { card.attachments } else { [] }
        }
        XCTAssertEqual(attachments.count, count)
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
