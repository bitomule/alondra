// implements: card-reading
import AlondraContract
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import XCTest

@MainActor
final class TestCardSnapshotTests: XCTestCase {
    private static let answers = ["Works", "Doesn't work", "Say what you saw…"]
    private var window: UIWindow!

    override func tearDown() async throws { window?.isHidden = true }

    private struct Waiting: View {
        let store: StoreOf<TriageFeature>
        @Namespace private var zoom

        var body: some View {
            ScreenFrame(height: 852, growsWithText: false) { TriageView(store: store, zoom: zoom) }
        }
    }

    private func waiting(_ card: ViewDocument) throws -> some View {
        Waiting(store: try ScreenStores.triage(queue: ["i-1"], cards: [card], home: try Fixtures.home(queue: ["i-1"])))
    }

    private func opened(_ card: ViewDocument, height: CGFloat = 852) -> some View {
        ScreenFrame(height: height) { CardDetailView(store: ScreenStores.cardDetail(card)) }
    }

    func test_aTestCardWaiting() throws {
        let view = try waiting(try Fixtures.document("card-test-steps"))
        assertScreen([.light], inWindow: true) { view }
    }

    func test_aTestCardOpened() throws {
        let card = try Fixtures.document("card-test-steps")
        assertScreen([.light], inWindow: true) { opened(card) }
    }

    // spec: card-reading/test-card/the-iphone-answers-a-test-from-the-closed-card-and-from-the-opened-one
    func test_theClosedAndTheOpenedCardAreBothAnswered() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let card = try Fixtures.document("card-test-steps")
        let view = try waiting(card)
        let closed = try await reader.read(height: 852) { view }
        let detail = try await reader.read { opened(card, height: 4000) }
        for (name, said) in [("closed", closed), ("opened", detail)] {
            for expected in Self.answers {
                XCTAssert(said.contains { $0.contains(expected) }, "the \(name) card does not say «\(expected)»: \(said)")
            }
        }
        XCTAssert(closed.contains { $0.contains("3 steps") }, "\(closed)")
    }

    // spec: card-reading/test-card/the-closed-card-says-why-and-how-many-steps-there-are
    func test_theClosedCardDrawsALongWhyWhole() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let why = String(repeating: "The export changed a lot. ", count: 8) + "It is whole up to these final words"
        let card = try Fixtures.card("card-test-steps") { $0["why"] = why }
        let view = try waiting(card)
        let drawn = try await reader.drawn(width: 393, height: 852) { view }
        XCTAssert(drawn.contains("these final words"), drawn)
    }

    // spec: card-reading/test-card/each-step-is-a-line-of-its-own
    // spec: card-reading/test-card/nothing-on-the-opened-card-is-said-twice
    func test_theOpenedCardSaysEachStepOnItsOwnAndEachThingOnce() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let card = try Fixtures.document("card-test-steps")
        let said = try await reader.read { opened(card, height: 4000) }
        let steps = ["Open Lumen and choose a photo from last year", "Tap Export and then Save", "In Photos, open the copy and swipe up"]
        for once in ["Does the exported photo keep its date?", "If the date is lost", "Your iPhone, app Lumen 2.1",
                     "the copy has the date of the original", "it has the date of today"] + steps {
            XCTAssertEqual(said.joined(separator: "\n").components(separatedBy: once).count - 1, 1, "«\(once)»: \(said)")
        }
        for step in steps {
            XCTAssert(said.contains { element in element.contains(step) && steps.filter(element.contains).count == 1 }, "\(said)")
        }
    }

    // spec: card-reading/test-card/at-the-end-of-the-opened-card-the-buttons-cover-nothing
    func test_atTheEndOfTheOpenedCardTheButtonsCoverNothing() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let card = try Self.longest()
        for size in [DynamicTypeSize.large, .accessibility5] {
            window?.isHidden = true
            window = try reader.open(height: 852) {
                NavigationStack { CardDetailView(store: ScreenStores.cardDetail(card)) }.environment(\.dynamicTypeSize, size)
            }
            _ = try await reader.read(window)
            let scroll = try XCTUnwrap(Self.scrollView(in: window), "nothing scrolls")
            try await scrollToEnd(scroll, reader: reader)
            let elements = ScreenReader.elements(in: window)
            let last = try XCTUnwrap(elements.first { $0.accessibilityLabel?.contains("the last words of the last case") == true },
                                     "at \(size) the last case is not drawn")
            let bar = elements.filter { element in Self.answers.contains { element.accessibilityLabel == $0 } }.map(\.accessibilityFrame.minY)
            let top = try XCTUnwrap(bar.min(), "at \(size) there is no button")
            XCTAssertLessThanOrEqual(last.accessibilityFrame.maxY, top, "at \(size) the bar covers the last case")
        }
    }

    /// Ten steps of 300 characters each, as long as a test may be.
    private static func longest() throws -> ViewDocument {
        try Fixtures.document("card-test-steps") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            let steps = (1...10).map { "\($0). " + String(String(repeating: "Open the next screen. ", count: 20).prefix(300)) }
            for index in sections.indices {
                let text: String? = switch sections[index]["id"] as? String {
                case "test_steps": steps.joined(separator: "\n")
                case "test_answers": "- **Works**: it opens\n- **Doesn't work**: it stays, and these are the last words of the last case"
                default: nil
                }
                guard let text else { continue }
                var items = try XCTUnwrap(sections[index]["items"] as? [[String: Any]])
                items[0]["text"] = text
                sections[index]["items"] = items
            }
            object["sections"] = sections
        }
    }

    private static func scrollView(in view: UIView) -> UIScrollView? {
        if let scroll = view as? UIScrollView, scroll.bounds.height > 500 { return scroll }
        return view.subviews.lazy.compactMap { scrollView(in: $0) }.first
    }

    /// The height of a part not built yet is a guess, so the end moves until the last part is built.
    private func scrollToEnd(_ scroll: UIScrollView, reader: ScreenReader) async throws {
        for _ in 0..<50 {
            let end = scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom
            if abs(scroll.contentOffset.y - end) < 1 { break }
            scroll.contentOffset.y = end
            _ = try await reader.read(window)
        }
    }
}
