// implements: spec-map-apps
import AppKit
import SwiftUI
import XCTest

/// A view in a window of its own. Whoever reads it or types on it waits until it stops changing.
@MainActor
func readingWindow<Content: View>(_ size: CGSize, spanish: Bool = false, dark: Bool = false, @ViewBuilder _ content: () -> Content) -> NSWindow {
    let hosting = NSHostingView(rootView: content()
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Color(nsColor: .windowBackgroundColor))
        .environment(\.locale, Locale(identifier: spanish ? "es_ES" : "en_US")))
    let window = snapshotWindow(size: size, styleMask: [.titled])
    window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
    window.contentView = hosting
    hosting.frame = CGRect(origin: .zero, size: size)
    window.orderFrontRegardless()
    window.makeKey()
    return window
}

/// What the view says in a window of that size. With `whole` no text on it may end in «…».
@MainActor
func read<Content: View>(
    _ size: CGSize, spanish: Bool = false, whole: Bool = false, file: StaticString = #filePath, line: UInt = #line, @ViewBuilder _ content: () -> Content
) throws -> [String] {
    let texts = whole ? DrawnTexts() : nil
    let window = readingWindow(size, spanish: spanish) { content().watched(by: texts) }
    defer { window.close() }
    let view = try XCTUnwrap(window.contentView, file: file, line: line)
    let words = said(view, line: line)
    texts?.assertWhole("in \(words)", turning: { _ = settle(view, stableTurns: 1, limit: 2) }, file: file, line: line)
    return words
}

/// What it says of every element, as an assistive client reads it. SwiftUI builds that tree only
/// while the app thinks one is reading.
@MainActor
func said(_ view: NSView, line: UInt = #line) -> [String] {
    let said = reading(view, line: line) { walk(view) { words(of: $0) } }
    XCTAssertFalse(said.isEmpty, "nothing is said", line: line)
    return said
}

/// What the rows of every list of the view say, top to bottom. A list is a table of AppKit whose rows
/// are not children of the view that holds it.
@MainActor
func saidInLists(of view: NSView, line: UInt = #line) -> [String] {
    func tables(_ view: NSView) -> [NSTableView] { (view as? NSTableView).map { [$0] } ?? view.subviews.flatMap(tables) }
    func row(_ view: NSView) -> [String] {
        let said = walk(view) { words(of: $0) }
        return said.isEmpty ? view.subviews.flatMap(row) : said
    }
    return reading(view, line: line) {
        tables(view).flatMap { table in
            (0..<table.numberOfRows).compactMap { table.rowView(atRow: $0, makeIfNecessary: true) }.flatMap(row)
        }
    }
}

@MainActor
private func words(of element: AnyObject) -> String? {
    let own = names(of: element).reduce(into: [String]()) { said, text in if !said.contains(text) { said.append(text) } }
    return own.isEmpty ? nil : own.joined(separator: ", ")
}

@MainActor
private func names(of element: AnyObject) -> [String] {
    let value: Any? = element.accessibilityValue?() ?? nil
    return [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil, value as? String].compactMap { $0 }.filter { !$0.isEmpty }
}

/// What `take` makes of the view and of everything under it, top to bottom.
@MainActor
private func walk<Found>(_ element: AnyObject, _ depth: Int = 0, _ take: (AnyObject) -> Found?) -> [Found] {
    guard depth < 80 else { return [] }
    let children = (element.accessibilityChildren?() ?? nil) ?? []
    return [take(element)].compactMap { $0 } + children.flatMap { walk($0 as AnyObject, depth + 1, take) }
}

@MainActor
private func reading<Result>(_ view: NSView, line: UInt, _ read: () throws -> Result) rethrows -> Result {
    assistiveClient(reading: true)
    defer { assistiveClient(reading: false) }
    XCTAssertTrue(settle(view), "the window never stopped changing", line: line)
    return try read()
}

@MainActor
private func assistiveClient(reading: Bool) {
    _ = NSApp.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: reading as NSNumber, with: "AXEnhancedUserInterface")
}

/// Presses the control labelled by `label`, as an assistive client does.
@MainActor
func unfold(_ label: String, in view: NSView, line: UInt = #line) {
    reading(view, line: line) {
        func find(_ element: AnyObject, _ depth: Int) -> AnyObject? {
            let named: [String] = [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil].compactMap { $0 }
            if named.contains(where: { $0.hasPrefix(label) }), element.accessibilityPerformPress?() == true { return element }
            guard depth < 80 else { return nil }
            for child in (element.accessibilityChildren?() ?? nil) ?? [] {
                if let found = find(child as AnyObject, depth + 1) { return found }
            }
            return nil
        }
        XCTAssertNotNil(find(view, 0), "nothing to press is labelled «\(label)»", line: line)
        XCTAssertTrue(settle(view), "the window never stopped changing", line: line)
    }
}

/// A button as an assistive client finds it.
struct ReadButton {
    var words: String
    var isEnabled: Bool
}

@MainActor
func buttons(in view: NSView, line: UInt = #line) -> [ReadButton] {
    reading(view, line: line) {
        walk(view) { element -> ReadButton? in
            guard element.accessibilityRole?() == .button, let words = words(of: element) else { return nil }
            return ReadButton(words: words, isEnabled: element.isAccessibilityEnabled?() ?? false)
        }
    }
}

/// Presses the first button with those words, as an assistive client does.
@MainActor
func pressButton(_ words: String, in view: NSView, line: UInt = #line) throws {
    try reading(view, line: line) {
        let found = walk(view) { element -> AnyObject? in
            element.accessibilityRole?() == .button && [element.accessibilityLabel?() ?? nil, element.accessibilityTitle?() ?? nil].contains(words) ? element : nil
        }
        let button = try XCTUnwrap(found.first, "there is no button «\(words)»", line: line)
        XCTAssertEqual(button.accessibilityPerformPress?(), true, line: line)
    }
}

/// Where the first element that says exactly those words is on the screen. With `partly`, where there
/// is none, the first that says them among others.
@MainActor
func spokenFrame(_ words: String, partly: Bool = false, in view: NSView, line: UInt = #line) throws -> CGRect {
    try reading(view, line: line) {
        @MainActor func frames(_ says: (String) -> Bool) -> [CGRect] {
            walk(view) { element -> CGRect? in names(of: element).contains(where: says) ? element.accessibilityFrame?() : nil }
        }
        let found = frames { $0 == words }.first ?? (partly ? frames { $0.contains(words) }.first : nil)
        return try XCTUnwrap(found, "nothing says «\(words)»", line: line)
    }
}

/// Where the element that says those words, alone or among others, is in the view, in points from its
/// top left corner.
@MainActor
func drawnFrame(_ words: String, in view: NSView, line: UInt = #line) throws -> CGRect {
    let window = try XCTUnwrap(view.window, line: line)
    let frame = view.convert(window.convertFromScreen(try spokenFrame(words, partly: true, in: view, line: line)), from: nil)
    return view.isFlipped ? frame : CGRect(x: frame.minX, y: view.bounds.height - frame.maxY, width: frame.width, height: frame.height)
}

/// The view as it is drawn.
@MainActor
func picture(of view: NSView, line: UInt = #line) throws -> DrawnPicture {
    XCTAssertTrue(settle(view), "the window never stopped changing", line: line)
    let drawing = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds), line: line)
    view.cacheDisplay(in: view.bounds, to: drawing)
    return try DrawnPicture(XCTUnwrap(drawing.cgImage, line: line), pixelsPerPoint: CGFloat(drawing.pixelsWide) / view.bounds.width)
}

func assertSays(_ said: [String], _ expected: [String], file: StaticString = #filePath, line: UInt = #line) {
    var rest = said[...]
    for text in expected {
        guard let index = rest.firstIndex(where: { $0.contains(text) }) else { return XCTFail("does not say «\(text)» there: \(said)", file: file, line: line) }
        rest = rest[(index + 1)...]
    }
}

func assertNeverSays(_ said: [String], _ unexpected: [String], file: StaticString = #filePath, line: UInt = #line) {
    for text in unexpected { XCTAssertFalse(said.contains { $0.contains(text) }, "says «\(text)»: \(said)", file: file, line: line) }
}
