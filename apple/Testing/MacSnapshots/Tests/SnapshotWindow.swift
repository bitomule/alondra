// implements: spec-map-apps
import AppKit
import XCTest

/// A window placed beyond every screen, so the real pointer can never hover a control in a capture.
/// AppKit pulls a titled window back on screen when it is created and when it is shown; this one
/// is put back after it is created and stays there when shown.
private final class OffScreenSnapshotWindow: NSWindow {
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect { frameRect }
}

/// The window's colour space is pinned: left alone, a capture is drawn in the profile of the Mac's
/// main display, so the same screen came out a few levels different on a Mac with an external
/// monitor than on its built-in display, and the baselines never matched both.
@MainActor
func snapshotWindow(size: CGSize, styleMask: NSWindow.StyleMask = [.borderless]) -> NSWindow {
    let screens = NSScreen.screens.map(\.frame).reduce(CGRect.null) { $0.union($1) }
    let origin = CGPoint(x: (screens.isNull ? 0 : screens.maxX) + 10_000, y: 0)
    let window = OffScreenSnapshotWindow(contentRect: CGRect(origin: origin, size: size), styleMask: styleMask, backing: .buffered, defer: false)
    window.setFrameOrigin(origin)
    window.isReleasedWhenClosed = false
    window.colorSpace = .displayP3
    return window
}

/// Native controls (a menu picker's arrows) redraw in the turns of the run loop after the window
/// is set up, so a capture taken at once can differ in a few pixels from one taken a moment later,
/// and how many turns it takes depends on how busy the Mac is. The run loop turns until the view
/// draws the same pixels several times in a row, so the capture is the settled drawing.
/// Each drawing is let go before the next one: a tall view takes tens of MB, and a suite that kept
/// them all until the end of its test reached 6 GB.
@MainActor
func settle(_ view: NSView, stableTurns: Int = 5, limit: Int = 500) -> Bool {
    func pixels() -> Data? {
        autoreleasepool {
            view.layoutSubtreeIfNeeded()
            guard let representation = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return nil }
            view.cacheDisplay(in: view.bounds, to: representation)
            return representation.bitmapData.map { Data(bytes: $0, count: representation.bytesPerRow * representation.pixelsHigh) }
        }
    }
    var previous = pixels()
    var stable = 0
    for _ in 0..<limit {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        let current = pixels()
        stable = current == previous ? stable + 1 : 0
        previous = current
        if stable >= stableTurns { return true }
    }
    return false
}

@MainActor
final class SnapshotWindowTests: XCTestCase {
    func testTheWindowStaysOffEveryScreenSoThePointerCannotHoverIt() {
        for styleMask: NSWindow.StyleMask in [[.borderless], [.titled]] {
            let window = snapshotWindow(size: CGSize(width: 480, height: 420), styleMask: styleMask)
            defer { window.close() }
            window.orderFront(nil)
            for screen in NSScreen.screens {
                XCTAssertFalse(window.frame.intersects(screen.frame), "\(window.frame) overlaps the screen \(screen.frame)")
            }
            XCTAssertFalse(window.frame.contains(NSEvent.mouseLocation))
        }
    }
}
