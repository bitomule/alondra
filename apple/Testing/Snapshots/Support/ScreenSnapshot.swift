import AlondraContract
import AlondraFeatures
import AlondraFeed
import AlondraiOSUI
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// Views the screens are drawn from: the daemon's fixtures and the populated samples beside them.
enum SampleViews {
    static func document(_ name: String) throws -> ViewDocument {
        let environment = ProcessInfo.processInfo.environment
        let root = URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
        for directory in ["apple/Testing/Samples", "fixtures/views/cards", "fixtures/views/metrics"] {
            let url = root.appendingPathComponent(directory).appendingPathComponent("\(name).json")
            if let data = try? Data(contentsOf: url) { return try ContractCodec.decode(ViewDocument.self, from: data) }
        }
        throw XCTSkip("no sample named \(name)")
    }
}

extension ViewsClient {
    /// A screen's own observation delivers the view it was drawn from and nothing else, so a
    /// snapshot never depends on a load finishing.
    static func serving(_ document: ViewDocument) -> @Sendable (ViewKey) -> AsyncThrowingStream<ViewFetch, any Error> {
        { _ in AsyncThrowingStream { $0.yield(.document(document)) } }
    }
}

/// A screen the way it is on an iPhone: inside a navigation bar, as tall as the screen is.
struct ScreenFrame<Content: View>: View {
    let height: CGFloat
    var referenceDate = snapshotReferenceDate
    @ViewBuilder let content: Content

    var body: some View {
        NavigationStack { content }
            .environment(\.referenceDate, referenceDate)
            .transaction { $0.disablesAnimations = true }
            .frame(height: height)
    }
}

extension ScreenFeature.State {
    /// A screen that already shows its view, as it does once the load has finished.
    static func showing(_ document: ViewDocument, key: ViewKey) -> Self {
        var state = Self(key: key)
        state.document = document
        state.phase = .loaded
        return state
    }
}

/// The sign-in screens' «Access from anywhere» glass button draws its label a few levels darker or
/// lighter from one test process to the next (`test_pairingComparisonAcceptsNativeLabelVariation…`
/// keeps a real one): this share of a screen's pixels may differ for it.
let nativeLabelPixelPrecision: Float = 0.9995

/// Text drawn over Liquid Glass, as in the notice above the queue, is anti-aliased a few levels
/// differently from one test process to the next; every glyph of the notice can differ and move
/// no pixel by more than a few percent of the screen (`RecordedComparisonTests` keeps a real one).
let glassTextPixelPrecision: Float = 0.98

/// The capture of a whole screen: one point a pixel keep a tall screen's baseline small. One image,
/// light and in English; `variants` and `language` are for a spec that judges another appearance or
/// language, and for a state only a Spanish fixture shows.
@MainActor
func assertScreen<Content: View>(
    _ variants: [SnapshotVariant] = [.light],
    language: SnapshotLanguage = .english,
    inWindow: Bool = false,
    pixelPrecision: Float = 1,
    file: StaticString = #filePath,
    testName: String = #function,
    line: UInt = #line,
    @ViewBuilder _ content: () -> Content
) {
    for variant in variants {
        let suffix = language == .english ? variant.suffix : "\(variant.suffix)_\(language.rawValue.prefix(2))"
        let traits = UITraitCollection(traitsFrom: [
            UITraitCollection(userInterfaceStyle: variant.style),
            UITraitCollection(displayScale: 1),
        ])
        let strategy: Snapshotting<AnyView, UIImage> = inWindow
            ? .windowImage(precision: pixelPrecision, perceptualPrecision: 0.98, traits: traits)
            : .image(precision: pixelPrecision, perceptualPrecision: 0.98, layout: .sizeThatFits, traits: traits)
        assertAppSnapshot(
            of: screen(language: language, content),
            as: strategy.asRecorded,
            named: suffix,
            file: file,
            testName: testName,
            line: line
        )
    }
}
