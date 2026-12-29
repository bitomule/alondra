import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import UIKit
import XCTest

/// Huge cards in a real window: what is drawn is read from the pixels, and what was built from the
/// texts the window holds.
@MainActor
final class HugeContentTests: XCTestCase {
    private static let sentence = "The release waits for the archive, the notes and the last check of the cards. "
    private static func words(_ bytes: Int) -> String {
        String(String(repeating: sentence, count: bytes / sentence.utf8.count + 1).prefix(bytes))
    }

    private var window: UIWindow!
    private var reader: ScreenReader?

    override func tearDown() async throws {
        reader?.stop()
        reader = nil
        window?.isHidden = true
        window?.rootViewController = nil
        window = nil
    }

    // spec: card-reading/huge-content/long-code-shows-its-start-and-a-button-that-names-its-size [unit]
    func test_aCardWithLongCodeHasAButtonThatNamesItsSizeAndOpensItWhole() throws {
        for (lines, characters, button) in [
            (100, 40, nil), (101, 40, "Show all 101 lines"), (8_000, 40, "Show all 8000 lines"),
            (40, 1_000, nil), (40, 6_000, "Show all 40 lines"),
        ] as [(Int, Int, String?)] {
            let code = (0..<lines).map { _ in String(repeating: "m", count: characters) }.joined(separator: "\n")
            try open(card("```\n\(code)\n```", commentable: false))
            XCTAssertNotNil(try element { $0 == "Copy" }, "the card with \(lines) lines of \(characters) is not drawn")
            guard let button else {
                XCTAssertNil(try element(turns: 1) { $0.hasPrefix("Show all") }, "\(lines) lines of \(characters) are shown whole")
                continue
            }
            try press(button)
            XCTAssertNotNil(try element { $0.contains("\(lines) lines") && !$0.hasPrefix("Show") }, "\(button) did not open the reader")
        }
    }

    // spec: card-reading/huge-content/the-reader-draws-the-whole-block-of-code [unit]
    func test_theReaderDrawsTheEndOfTheCode() throws {
        for (lines, characters) in [(8_000, 40), (40, 6_000)] {
            let code = (0..<lines).map { _ in String(repeating: "m", count: characters) }.joined(separator: "\n")
            try open(CodeReader(source: code, language: "swift", lineCount: lines))
            let scroll = try waitForScroll(taller: 100)
            scrollToEnd(scroll, horizontally: true)
            XCTAssertGreaterThan(ink(in: CGRect(x: scroll.bounds.width - 16 - 24, y: bottom(scroll) - 16 - 24, width: 24, height: 24)), 10,
                                 "the last character of \(lines) lines of \(characters) is not drawn")
            try press("Copy")
            XCTAssertEqual(UIPasteboard.general.string, code)
        }
    }

    // spec: card-reading/huge-content/code-over-50-kb-is-drawn-in-one-colour [unit]
    func test_theStartOfCodeOver50KBIsDrawnInOneColour() async throws {
        let line = "let row = \"notes\" // 1\n"
        let code = String(repeating: line, count: 50_000 / line.utf8.count + 1)
        let start = try XCTUnwrap(LongCode(code).preview)
        _ = await CodeHighlighter.colour(try XCTUnwrap(CodeColourKey(code: start, fence: "swift", dark: false)))
        for (bytes, coloured) in [(50_000, true), (50_001, false)] {
            try open(card("```swift\n\(code.prefix(bytes - 1));\n```", commentable: false))
            XCTAssertNotNil(try element { $0.hasPrefix("Show all") }, "the card with \(bytes) bytes is not drawn")
            let drawn = pixels(in: CGRect(x: 40, y: 350, width: 300, height: 250))
            XCTAssertGreaterThan(drawn.count { $0.max()! < 128 }, 500, "the code of \(bytes) bytes is not drawn")
            XCTAssertEqual(drawn.count { $0.max()! - $0.min()! > 90 } > 100, coloured, "the colours of \(bytes) bytes")
        }
    }

    // spec: card-reading/huge-content/a-paragraph-of-300-kb-is-drawn-whole-and-stays-one-passage [unit]
    func test_aHugeParagraphIsDrawnFromStartToEnd() throws {
        try open(card(Self.words(300_000), commentable: true))
        let scroll = try waitForScroll(taller: 10_000)
        let band = CGRect(x: 20, y: 250, width: 353, height: 200)
        for part in [0.02, 0.5, 0.9] {
            scroll.contentOffset.y = scroll.contentSize.height * part
            settle()
            XCTAssertGreaterThan(ink(in: band), 1_000, "nothing is drawn at \(part) of the paragraph")
        }
        scrollToEnd(scroll)
        XCTAssertGreaterThan(ink(in: band), 1_000, "the end of the paragraph is not drawn")
    }

    // spec: card-reading/huge-content/opening-a-long-card-builds-only-what-is-near-the-screen [unit]
    func test_openingALongCardBuildsOnlyWhatIsNearTheScreen() throws {
        let paragraphs = (0..<1_000).map { "Paragraph \($0). " + Self.words(690) }.joined(separator: "\n\n")
        let table = "| Name | Value |\n| --- | --- |\n" + (0..<3_000).map { "| row \($0) | \(Self.words(80)) |" }.joined(separator: "\n")
        for (name, text, commentable) in [("paragraphs", paragraphs, false), ("paragraphs to comment on", paragraphs, true), ("rows", table, false), ("rows to comment on", table, true)] {
            try open(card(text, commentable: commentable))
            let scroll = try waitForScroll(taller: 10_000)
            XCTAssertLessThan(drawnTexts(window.layer), 100, "opening the card built too many \(name)")
            scrollToEnd(scroll)
            XCTAssertGreaterThan(ink(in: CGRect(x: 20, y: 250, width: 353, height: 200)), 500, "the last of the \(name) is not drawn")
        }
    }

    private func card(_ text: String, commentable: Bool) throws -> some View {
        let store = if commentable {
            ScreenStores.cardDetail(try Fixtures.planCard()) { $0.contentDigest = "d"; $0.content = text }
        } else {
            ScreenStores.cardDetail(try Fixtures.retargeted(id: "huge", kind: "know", need: "Huge", why: "Why", content: text))
        }
        return NavigationStack { CardDetailView(store: store) }
    }

    private func open(_ view: some View) throws {
        window?.isHidden = true
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 393, height: 852)
        window.overrideUserInterfaceStyle = .light
        window.rootViewController = UIHostingController(rootView: view)
        window.makeKeyAndVisible()
        settle()
    }

    private func turn() {
        window.layoutIfNeeded()
        CATransaction.flush()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.002))
    }

    private func settle() { for _ in 0..<30 { turn() } }

    private func waitForScroll(taller height: CGFloat) throws -> UIScrollView {
        for _ in 0..<5_000 {
            if let scroll = scrollView(in: window), scroll.contentSize.height > height { return scroll }
            turn()
        }
        return try XCTUnwrap(nil, "the content was never laid out")
    }

    private func scrollView(in view: UIView) -> UIScrollView? {
        if let scroll = view as? UIScrollView, scroll.bounds.height > 500 { return scroll }
        return view.subviews.lazy.compactMap { self.scrollView(in: $0) }.first
    }

    /// The height of a part not built yet is a guess, so the end moves until the last part is built.
    private func scrollToEnd(_ scroll: UIScrollView, horizontally: Bool = false) {
        for _ in 0..<50 {
            let inset = scroll.adjustedContentInset
            let end = CGPoint(
                x: horizontally ? scroll.contentSize.width - scroll.bounds.width + inset.right : scroll.contentOffset.x,
                y: scroll.contentSize.height - scroll.bounds.height + inset.bottom)
            if abs(scroll.contentOffset.y - end.y) < 1, abs(scroll.contentOffset.x - end.x) < 1 { return }
            scroll.contentOffset = end
            settle()
        }
    }

    private func element(turns: Int = 1_000, _ says: (String) -> Bool) throws -> NSObject? {
        if reader == nil { reader = try ScreenReader() }
        for _ in 0..<turns {
            if let found = ScreenReader.elements(in: window).first(where: { $0.accessibilityLabel.map(says) ?? false }) { return found }
            turn()
        }
        return nil
    }

    private func press(_ label: String) throws {
        let button = try XCTUnwrap(try element { $0 == label }, "there is no button “\(label)”")
        XCTAssertTrue(button.accessibilityActivate(), "“\(label)” cannot be pressed")
        settle()
    }

    private func bottom(_ scroll: UIScrollView) -> CGFloat {
        scroll.convert(scroll.bounds, to: window).maxY - scroll.adjustedContentInset.bottom
    }

    private func ink(in area: CGRect) -> Int { pixels(in: area).count { $0.reduce(0, +) < 384 } }

    /// The red, green and blue of each pixel.
    private func pixels(in area: CGRect) -> [[Int]] {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        guard let part = image.cgImage?.cropping(to: area) else { return [] }
        var bytes = [UInt8](repeating: 255, count: part.width * part.height * 4)
        let context = CGContext(data: &bytes, width: part.width, height: part.height, bitsPerComponent: 8, bytesPerRow: part.width * 4,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
        context?.draw(part, in: CGRect(x: 0, y: 0, width: part.width, height: part.height))
        return stride(from: 0, to: bytes.count, by: 4).map { [Int(bytes[$0]), Int(bytes[$0 + 1]), Int(bytes[$0 + 2])] }
    }

    private func drawnTexts(_ layer: CALayer) -> Int {
        (String(describing: type(of: layer)) == "CGDrawingLayer" ? 1 : 0) + (layer.sublayers ?? []).reduce(0) { $0 + drawnTexts($1) }
    }
}
