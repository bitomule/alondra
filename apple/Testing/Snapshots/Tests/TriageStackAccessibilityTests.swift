// implements: card-reading
import AlondraContract
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import UIKit
import XCTest

/// VoiceOver reads only the front card of Waiting for You: the cards peeking behind it are shapes,
/// with no buttons, reply field or text to land on.
@MainActor
final class TriageStackAccessibilityTests: XCTestCase {
    private struct Host: View {
        let store: StoreOf<TriageFeature>
        @Namespace private var zoom
        var body: some View { TriageView(store: store, zoom: zoom) }
    }

    private var reader: ScreenReader?

    override func setUp() async throws { reader = try ScreenReader() }
    override func tearDown() async throws { reader?.stop() }

    func test_onlyTheFrontCardOfAStackIsAccessible() async throws {
        let queue = [Fixtures.questionID, Fixtures.informationID, Fixtures.deliveryID]
        let store = try ScreenStores.triage(queue: queue, cards: try queue.map(Fixtures.card))

        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 393, height: 852)
        window.rootViewController = UIHostingController(rootView: Host(store: store))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await Task.sleep(for: .seconds(1))

        let elements = ScreenReader.elements(in: window)
        let identifiers = elements.compactMap { $0.value(forKey: "accessibilityIdentifier") as? String }
        let skips = identifiers.filter { $0.hasPrefix("triage.later.") }
        let sends = identifiers.filter { $0.hasPrefix("triage.send.") }
        print("[stack-proof] views=\(views(in: window)) elements=\(elements.count) skips=\(skips) sends=\(sends)")
        XCTAssertEqual(skips, ["triage.later.\(Fixtures.questionID)"], "only the front card offers Leave for Later")
        XCTAssertEqual(sends.count, 1, "only the front card has a reply field")
    }

    private func views(in view: UIView) -> Int {
        1 + view.subviews.map(views).reduce(0, +)
    }
}
