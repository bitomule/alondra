// implements: spec-summaries
import Foundation
import os
import SwiftUI
import XCTest

/// What SwiftUI did with every text of a view it drew. A label read from the accessibility tree holds
/// the whole text even when the drawing ends it in «…», so whether it was cut is asked of the layout.
@MainActor @Observable
final class DrawnTexts {
    /// A new pass gives every text another renderer, so each one is drawn again as it stands and a
    /// layout from before the screen settled does not count.
    fileprivate var pass = 0
    @ObservationIgnored fileprivate let record = Record()

    fileprivate struct Drawn: Hashable, Sendable {
        var isCut: Bool
        var place: String
    }

    fileprivate final class Record: Sendable {
        private let passes = OSAllocatedUnfairLock(initialState: [Int: Set<Drawn>]())

        func add(_ text: Drawn, in pass: Int) { passes.withLock { _ = $0[pass, default: []].insert(text) } }
        func drawn(in pass: Int) -> Set<Drawn> { passes.withLock { $0[pass] ?? [] } }
    }

    /// Fails when a text on the screen ends in «…», or when no text is drawn at all. `turning` is what
    /// the view needs to draw itself while the run loop turns.
    func assertWhole(_ screen: String = "", turning: () -> Void = {}, file: StaticString = #filePath, line: UInt = #line) {
        pass += 1
        var drawn: Set<Drawn> = [], stable = 0
        for _ in 0..<200 where stable < 5 {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            turning()
            let now = record.drawn(in: pass)
            stable = !now.isEmpty && now == drawn ? stable + 1 : 0
            drawn = now
        }
        XCTAssertFalse(drawn.isEmpty, "no text was drawn \(screen)", file: file, line: line)
        let cut = drawn.filter(\.isCut).map(\.place).sorted()
        XCTAssertEqual(cut, [], "cut with an ellipsis \(screen)", file: file, line: line)
    }
}

private struct RecordingRenderer: TextRenderer {
    let pass: Int
    let record: DrawnTexts.Record

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        let area = layout.reduce(CGRect.null) { $0.union($1.typographicBounds.rect) }
        let place = "\(layout.count) lines, \(Int(area.width)) × \(Int(area.height)) points"
        record.add(.init(isCut: layout.isTruncated, place: place), in: pass)
        for line in layout { context.draw(line) }
    }
}

private struct WatchedTexts: ViewModifier {
    let texts: DrawnTexts

    func body(content: Content) -> some View {
        content.textRenderer(RecordingRenderer(pass: texts.pass, record: texts.record))
    }
}

extension View {
    @ViewBuilder func watched(by texts: DrawnTexts?) -> some View {
        if let texts { modifier(WatchedTexts(texts: texts)) } else { self }
    }
}
