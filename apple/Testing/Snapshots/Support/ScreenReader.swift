// implements: spec-map-apps
import Darwin
import SwiftUI
import UIKit
import Vision
import XCTest

/// Reads a screen as VoiceOver does. SwiftUI builds its accessibility tree only while an assistive
/// client asks for it; automation mode is how KIF and AccessibilitySnapshot get it in a test.
@MainActor
final class ScreenReader {
    private let library: UnsafeMutableRawPointer
    private let wasEnabled: Int32

    init() throws {
        let path = (ProcessInfo.processInfo.environment["IPHONE_SIMULATOR_ROOT"] ?? "") + "/usr/lib/libAccessibility.dylib"
        library = try XCTUnwrap(dlopen(path, RTLD_LOCAL))
        wasEnabled = unsafeBitCast(dlsym(library, "_AXSAutomationEnabled"), to: (@convention(c) () -> Int32).self)()
        set(1)
    }

    func stop() { set(wasEnabled) }

    private func set(_ enabled: Int32) {
        unsafeBitCast(dlsym(library, "_AXSSetAutomationEnabled"), to: (@convention(c) (Int32) -> Void).self)(enabled)
    }

    /// What it says of every element of the view, top to bottom, once it stops changing. The screen is
    /// as tall as `height`, so nothing is left out for being below the fold. Whatever is labelled by
    /// one of `opening` is activated first, as a person does to open a folded part. With `whole` no
    /// text on it may end in «…».
    func read<Content: View>(
        width: CGFloat = 393, height: CGFloat = 4000, language: SnapshotLanguage = .english, opening: [String] = [], whole: Bool = false,
        file: StaticString = #filePath, line: UInt = #line, @ViewBuilder _ content: () -> Content
    ) async throws -> [String] {
        let texts = whole ? DrawnTexts() : nil
        let window = try open(width: width, height: height, language: language) { content().watched(by: texts) }
        defer { window.isHidden = true }
        var said = try await read(window)
        for label in opening {
            let element = try XCTUnwrap(Self.elements(in: window).first { Self.spoken($0).contains(label) }, "nothing says «\(label)»: \(said)")
            XCTAssertTrue(element.accessibilityActivate(), "«\(label)» cannot be opened")
            said = try await read(window)
        }
        texts?.assertWhole("in \(said)", file: file, line: line)
        return said
    }

    /// The words drawn on a screen of that size, read from its picture: a label holds the whole text
    /// even when the drawing cuts it.
    func drawn<Content: View>(width: CGFloat, height: CGFloat, @ViewBuilder _ content: () -> Content) async throws -> String {
        let window = try open(width: width, height: height, language: .english, content)
        defer { window.isHidden = true }
        _ = try await read(window)
        return try words(drawnIn: window.bounds, of: window)
    }

    func words(drawnIn area: CGRect, of window: UIWindow) throws -> String {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        let picture = UIGraphicsImageRenderer(bounds: area, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        request.usesCPUOnly = true
        try VNImageRequestHandler(cgImage: try XCTUnwrap(picture.cgImage)).perform([request])
        return Self.words((request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " "))
    }

    /// The tallest window the simulator draws: three pixels a point, in a texture of 8192.
    static let tallestDrawn: CGFloat = 2700

    /// The window as it is drawn.
    func picture(of window: UIWindow, line: UInt = #line) throws -> DrawnPicture {
        XCTAssertLessThanOrEqual(window.bounds.height, Self.tallestDrawn, "a window this tall is drawn blank", line: line)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        return try DrawnPicture(XCTUnwrap(image.cgImage))
    }

    static func words(_ text: String) -> String {
        text.lowercased().split { !$0.isLetter && !$0.isNumber }.joined(separator: " ")
    }

    /// The view in a window of its own, for a test that touches it between two readings and then hides it.
    func open<Content: View>(width: CGFloat = 393, height: CGFloat = 4000, language: SnapshotLanguage = .english, @ViewBuilder _ content: () -> Content) throws -> UIWindow {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: width, height: height)
        window.rootViewController = UIHostingController(rootView: content().environment(\.locale, language.locale).transaction { $0.disablesAnimations = true })
        window.makeKeyAndVisible()
        return window
    }

    /// What it says once it stops changing.
    func read(_ window: UIWindow) async throws -> [String] {
        var said: [String] = [], stable = 0
        for _ in 0..<200 where stable < 4 {
            try await Task.sleep(for: .milliseconds(50))
            let now = Self.elements(in: window).map(Self.spoken).filter { !$0.isEmpty }
            stable = now == said && !now.isEmpty ? stable + 1 : 0
            said = now
        }
        XCTAssertGreaterThanOrEqual(stable, 4, "the screen never stopped changing")
        return said
    }

    static func spoken(_ element: NSObject) -> String {
        [element.accessibilityLabel, element.accessibilityValue].compactMap(\.self).filter { !$0.isEmpty }.joined(separator: ", ")
    }

    func element(_ label: String, in window: UIWindow, line: UInt = #line) throws -> NSObject {
        try XCTUnwrap(Self.elements(in: window).first { $0.accessibilityLabel == label }, "nothing says «\(label)»", line: line)
    }

    func press(_ label: String, in window: UIWindow, line: UInt = #line) async throws -> [String] {
        XCTAssertTrue(try element(label, in: window, line: line).accessibilityActivate(), "«\(label)» cannot be pressed", line: line)
        return try await read(window)
    }

    static func elements(in object: NSObject) -> [NSObject] {
        if object.isAccessibilityElement { return [object] }
        let children: [NSObject]
        if let list = object as? UICollectionView {
            children = list.subviews.filter { !$0.isHidden }.sorted { $0.frame.minY < $1.frame.minY }
        } else if let elements = object.accessibilityElements as? [NSObject] {
            children = elements
        } else if object.accessibilityElementCount() > 0, object.accessibilityElementCount() != NSNotFound {
            children = (0 ..< object.accessibilityElementCount()).compactMap { object.accessibilityElement(at: $0) as? NSObject }
        } else if let view = object as? UIView {
            children = view.subviews
        } else {
            children = []
        }
        return children.flatMap(elements)
    }
}

/// The screen says each of `expected`, in that order, whatever it says between them.
func assertSays(_ said: [String], _ expected: [String], file: StaticString = #filePath, line: UInt = #line) {
    var rest = said[...]
    for text in expected {
        guard let index = rest.firstIndex(where: { $0.contains(text) }) else {
            return XCTFail("does not say «\(text)» there: \(said)", file: file, line: line)
        }
        rest = rest[(index + 1)...]
    }
}

func assertNeverSays(_ said: [String], _ unexpected: [String], file: StaticString = #filePath, line: UInt = #line) {
    for text in unexpected { XCTAssertFalse(said.contains { $0.contains(text) }, "says «\(text)»: \(said)", file: file, line: line) }
}
