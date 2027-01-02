import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSDesk
import AlondraiOSUI
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// The desk in a window as large as the inner display of an iPhone Duo, in each way of holding it. The
/// pictures and the frames come from one window that stays in place: the desk lays its panes out by
/// where they are in the window, so it cannot be drawn off the screen as the other screens are.
@MainActor
final class DeskLookSnapshotTests: XCTestCase {
    private enum Hold: String, CaseIterable {
        case open, book, laptop

        var size: CGSize { self == .laptop ? CGSize(width: 669, height: 951) : CGSize(width: 951, height: 649) }

        var crease: Crease? {
            switch self {
            case .open: nil
            case .book: Crease(frame: CGRect(x: 455.5, y: 0, width: 40, height: 649))
            case .laptop: Crease(frame: CGRect(x: 0, y: 455.5, width: 669, height: 40))
            }
        }

        /// Like a laptop, the keyboard takes the page below the fold and the fold with it.
        var keyboardTop: CGFloat { self == .laptop ? 455.5 : 393 }
    }

    private enum Content: CaseIterable {
        case card, shortCard, task, newRequest, nothingWaiting

        var title: String {
            switch self {
            case .card: "Choose the welcome copy"
            case .shortCard: "Ship it today?"
            case .task: "Build a feature"
            case .newRequest, .nothingWaiting: "New"
            }
        }

        var text: String? {
            switch self {
            case .card: "The new empty state is ready"
            case .shortCard: "The release needs it"
            case .task, .newRequest, .nothingWaiting: nil
            }
        }

        var buttons: [String] {
            switch self {
            case .card: ["Ship the concise copy", "Keep the warmer copy", "Send"]
            case .shortCard: ["First", "Second", "Send"]
            case .task, .newRequest, .nothingWaiting: []
            }
        }

        var replyField: String? {
            switch self {
            case .card: "Reply to Restore the native review experience"
            case .shortCard: "Reply to Build a feature"
            case .task, .newRequest, .nothingWaiting: nil
            }
        }
    }

    private var reader: ScreenReader!

    override func setUp() async throws {
        RelativeClock.now = { screenReferenceDate }
        UIView.setAnimationsEnabled(false)
        reader = try ScreenReader()
    }

    override func tearDown() async throws {
        reader?.stop()
        UIView.setAnimationsEnabled(true)
    }

    // spec: iphone-duo/look/both-halves-are-in-use-and-the-crease-is-clear
    func test_bothHalvesAreInUseAndTheCreaseIsClear() async throws {
        for hold in Hold.allCases {
            for content in Content.allCases {
                let window = try await show(content, held: hold)
                defer { window.isHidden = true }
                let place = "\(content), \(hold)"
                let headings = {
                    [
                        try self.heading("Waiting for You", in: window),
                        try self.heading("Tasks", in: window),
                        try self.frame(content.title, in: window) { $0.accessibilityLabel == content.title && !$0.accessibilityTraits.contains(.button) },
                    ]
                }
                let picture = try await self.picture(of: window, drawing: headings)
                let parts = try headings(), waiting = parts[0], tasks = parts[1], title = parts[2]
                var answers = try content.buttons.map { try button($0, in: window) }
                if let placeholder = content.replyField { answers.append(try field(placeholder, in: window)) }

                for (name, part) in [("what waits", waiting), ("the tasks", tasks), ("what is open", title)] {
                    XCTAssertGreaterThan(picture.sharpestEdge(in: part), Self.drawnEdge, "\(name) is not drawn: \(place)")
                }
                XCTAssertLessThan(waiting.maxY, tasks.minY, "what waits goes above the tasks: \(place)")

                guard let crease = hold.crease else {
                    for part in [title] + answers {
                        XCTAssertLessThanOrEqual(max(waiting.maxX, tasks.maxX), part.minX, "the list goes on the left: \(place)")
                    }
                    if content == .card { await record(window, "\(hold)") }
                    continue
                }
                let (first, second) = crease.pages(in: hold.size)
                if crease.runsDown {
                    for part in [waiting, tasks] { XCTAssertTrue(first.contains(part), "the list leaves its page, \(part): \(place)") }
                    for part in [title] + answers { XCTAssertTrue(second.contains(part), "what is open leaves its page, \(part): \(place)") }
                } else {
                    var texts = [title]
                    if let text = content.text { texts.append(try field(text, in: window)) }
                    for part in texts { XCTAssertTrue(first.contains(part), "the text goes above the crease, \(part): \(place)") }
                    for part in [waiting, tasks] + answers {
                        XCTAssertTrue(second.contains(part), "the answers and the list go below the crease, \(part): \(place)")
                    }
                }
                XCTAssertLessThan(picture.sharpestEdge(in: try clearBand(of: crease, in: window)), Self.backgroundEdge, "something is drawn on the crease: \(place)")
                if content == .card { await record(window, "\(hold)") }
            }
        }
    }

    // spec: iphone-duo/look/the-reply-sits-right-over-the-keyboard
    func test_theReplySitsRightOverTheKeyboard() async throws {
        let reply = "Ship the concise copy today and keep the warmer one for the second launch of the app"
        for hold in Hold.allCases {
            let window = try await show(.card, held: hold, reply: reply)
            defer { window.isHidden = true }
            try await raiseKeyboard(to: hold.keyboardTop, in: window)
            let room = CGRect(x: 0, y: 0, width: hold.size.width, height: hold.keyboardTop)

            let written = try field(reply, in: window), send = try button("Send", in: window)
            let whole = written.union(send)
            XCTAssertTrue(room.contains(whole), "the keyboard covers the reply field, \(whole): \(hold)")
            XCTAssertLessThanOrEqual(room.maxY - whole.maxY, 24, "the reply field is not right above the keyboard, \(whole): \(hold)")
            let drawn = try reader.words(drawnIn: written.insetBy(dx: -8, dy: -8), of: window)
            XCTAssertTrue(drawn.contains(ScreenReader.words(reply)), "the reply is cut, «\(drawn)»: \(hold)")

            if hold != .laptop {
                let list = { [try self.heading("Waiting for You", in: window), try self.button("Choose the welcome copy", in: window)] }
                let picture = try await self.picture(of: window, drawing: list)
                for part in try list() {
                    XCTAssertTrue(room.contains(part) && part.maxX <= whole.minX, "the list does not stay beside the card, \(part): \(hold)")
                    XCTAssertGreaterThan(picture.sharpestEdge(in: part), Self.drawnEdge, "the list is not drawn: \(hold)")
                }
            }
            await record(window, "\(hold)")
        }
    }

    // spec: iphone-duo/look/a-notice-covers-no-answer
    func test_aNoticeCoversNoAnswer() async throws {
        for hold in Hold.allCases {
            let window = try await show(.card, held: hold, notice: WorkspaceNotice(event: .actionCompleted("Action completed")))
            defer { window.isHidden = true }
            let room = try openRoom(in: window)
            let list = try listPane(in: window).intersection(room)
            let notice = try frame("Action completed", in: window) { ScreenReader.spoken($0).contains("Action completed") }
            XCTAssertTrue(list.contains(notice), "the notice, \(notice), leaves the list, \(list): \(hold)")
            XCTAssertLessThan(list.maxY - notice.maxY, 40, "the notice, \(notice), is not at the foot of the list, \(list): \(hold)")

            var answers = try Content.card.buttons.map { try button($0, in: window) }
            answers.append(try field("Reply to Restore the native review experience", in: window))
            for answer in answers {
                XCTAssertTrue(room.contains(answer), "an answer is out of view, \(answer): \(hold)")
                XCTAssertFalse(answer.intersects(notice.insetBy(dx: -18, dy: -12)), "the notice, \(notice), covers an answer, \(answer): \(hold)")
            }
            await record(window, "\(hold)", pixelPrecision: glassTextPixelPrecision)
        }
    }

    /// The largest step between two neighbouring pixels: the background and the
    /// shadows move by up to a dozen levels, the faintest line of the design by 18, and
    /// the edge of a letter, a button or a border by many more.
    private static let backgroundEdge = 16, drawnEdge = 60

    // MARK: The desk on screen

    private func show(_ content: Content, held hold: Hold, reply: String = "", notice: WorkspaceNotice? = nil) async throws -> UIWindow {
        let initial = try state(content, held: hold, reply: reply, notice: notice)
        let store: StoreOf<AppFeature> = Store(initialState: initial) { EmptyReducer() }
        let window = try reader.open(width: hold.size.width, height: hold.size.height) {
            DeskView(store: store, room: Room(origin: .zero, size: hold.size, crease: hold.crease))
                .environment(\.calendar, SnapshotLanguage.english.calendar)
                .environment(\.referenceDate, screenReferenceDate)
        }
        window.overrideUserInterfaceStyle = .light
        _ = try await reader.read(window)
        return window
    }

    private func state(_ content: Content, held hold: Hold, reply: String, notice: WorkspaceNotice?) throws -> AppFeature.State {
        let question = try Fixtures.card(Fixtures.questionID), short = try Fixtures.document("card-group")
        let delivery = try Fixtures.card(Fixtures.deliveryID)
        let documents = content == .nothingWaiting ? [] : [question, short, delivery]
        let tasks = try content == .nothingWaiting ? Samples.document("tasks-empty") : tasksAtRest()
        let cards = documents.map { ScreenStores.cardState($0) }
        var state = AppFeature.State()
        state.arrangement = DeskArrangement.fitting(hold.size, crease: hold.crease)
        state.notice = notice
        state.triage.screen = .showing(try Fixtures.home(queue: cards.map(\.id)), key: .home)
        state.triage.orderedIDs = cards.map(\.id)
        state.triage.cards = IdentifiedArray(uniqueElements: cards)
        state.triage.listsQueue = true
        state.tasks.screen = .showing(tasks, key: .tasks)
        state.newRequest.screen = .showing(try Fixtures.document("new-request-ios"), key: .newRequest())
        switch content {
        case .card: state.inboxPath.append(.cardDetail(opened(question, reply: reply)))
        case .shortCard: state.inboxPath.append(.cardDetail(opened(short, reply: reply)))
        case .task:
            let document = try Samples.document("task-detail-working")
            var task = TaskDetailFeature.State(key: ViewKey(rawValue: document.key))
            task.screen = .showing(document, key: ViewKey(rawValue: document.key))
            state.tab = .tasks
            state.tasksPath.append(.taskDetail(task))
        case .newRequest: state.tab = .newRequest
        case .nothingWaiting: break
        }
        return state
    }

    private func opened(_ document: ViewDocument, reply: String) -> CardDetailFeature.State {
        let key = ViewKey(rawValue: document.key)
        var card = CardDetailFeature.State(key: key)
        card.screen = .showing(document, key: key)
        card.reply = reply
        return card
    }

    /// The glyph of a task at work pulses forever, so a picture with one is never the same twice.
    private func tasksAtRest() throws -> ViewDocument {
        try Fixtures.document("tasks-ios") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            let active = try XCTUnwrap(sections.firstIndex { $0["id"] as? String == "active" })
            let blocks = try XCTUnwrap(sections[active]["items"] as? [[String: Any]]).filter { $0["title"] as? String != "Working" }
            sections[active]["items"] = blocks
            sections[active]["count"] = blocks.reduce(0) { $0 + (($1["children"] as? [Any])?.count ?? 0) }
            object["sections"] = sections
        }
    }

    /// The page loses the room a keyboard takes and the bars stay under it, as with the real one.
    private func raiseKeyboard(to top: CGFloat, in window: UIWindow) async throws {
        let covered = try openRoom(in: window).maxY - top
        try page(of: window).additionalSafeAreaInsets.bottom += covered
        let keyboard = UIView(frame: CGRect(x: 0, y: top, width: window.bounds.width, height: window.bounds.height - top))
        keyboard.backgroundColor = .systemGray4
        window.addSubview(keyboard)
        _ = try await reader.read(window)
        XCTAssertEqual(try openRoom(in: window).maxY, top, accuracy: 1, "the page did not make room for the keyboard")
    }

    /// The window once it stops changing with `parts` drawn: on a busy machine a text can still be
    /// fading in when two drawings in a row are the same. The caller checks that they are drawn.
    private func picture(of window: UIWindow, drawing parts: () throws -> [CGRect]) async throws -> Picture {
        let deadline = ContinuousClock.now.advanced(by: .seconds(5))
        while true {
            let picture = try Picture(await steadyImage(of: window, bounds: window.bounds, quiet: .milliseconds(300)))
            if try parts().allSatisfy({ picture.sharpestEdge(in: $0) > Self.drawnEdge }) || ContinuousClock.now > deadline { return picture }
        }
    }

    /// The simulator has the screen of an iPhone 17 Pro and draws no glass past its edge, so the desk
    /// is drawn shrunk until it fits there. Only the drawing shrinks: the panes stay where they were laid out.
    private func record(_ window: UIWindow, _ name: String, pixelPrecision: Float = 1, testName: String = #function, line: UInt = #line) async {
        let size = window.bounds.size, screen = window.screen.bounds.size
        let fit = min(1, screen.width / size.width, screen.height / size.height), moved = (fit - 1) / 2
        window.layer.sublayerTransform = CATransform3DConcat(
            CATransform3DMakeScale(fit, fit, 1), CATransform3DMakeTranslation(size.width * moved, size.height * moved, 0))
        defer { window.layer.sublayerTransform = CATransform3DIdentity }
        // The far edges of the shrunk window fall between two pixels of the screen, and how those are
        // blended changes from one run to the next: the last two points are left out.
        let drawn = CGRect(x: 0, y: 0, width: (size.width - 2) * fit - 0.01, height: (size.height - 2) * fit - 0.01)
        let image = await steadyImage(of: window, bounds: drawn, scale: 1 / fit)
        assertAppSnapshot(of: image, as: Snapshotting<UIImage, UIImage>.image(precision: pixelPrecision, perceptualPrecision: 0.98).asRecorded,
                          named: "\(name)-light", testName: testName, line: line)
    }

    // MARK: Where things are

    private func frame(_ name: String, in window: UIWindow, line: UInt = #line, where matches: (NSObject) -> Bool) throws -> CGRect {
        let elements = ScreenReader.elements(in: window)
        let found = elements.first(where: matches), said = elements.map { ScreenReader.spoken($0) }
        return try XCTUnwrap(found, "nothing says «\(name)»: \(said)", line: line).accessibilityFrame
    }

    private func heading(_ title: String, in window: UIWindow, line: UInt = #line) throws -> CGRect {
        try frame(title, in: window, line: line) { $0.accessibilityTraits.contains(.header) && $0.accessibilityLabel?.hasPrefix(title) == true }
    }

    private func button(_ label: String, in window: UIWindow, line: UInt = #line) throws -> CGRect {
        try frame(label, in: window, line: line) { $0.accessibilityTraits.contains(.button) && $0.accessibilityLabel?.contains(label) == true }
    }

    private func field(_ text: String, in window: UIWindow, line: UInt = #line) throws -> CGRect {
        try frame(text, in: window, line: line) { !$0.accessibilityTraits.contains(.button) && ScreenReader.spoken($0).contains(text) }
    }

    private func page(of window: UIWindow) throws -> UIViewController {
        try XCTUnwrap(navigationControllers(in: window).first?.topViewController, "the desk has no page")
    }

    /// The part of the window the bars leave to the page.
    private func openRoom(in window: UIWindow) throws -> CGRect {
        let view = try XCTUnwrap(page(of: window).view)
        return view.convert(view.bounds.inset(by: view.safeAreaInsets), to: window)
    }

    private func listPane(in window: UIWindow) throws -> CGRect {
        func scrolls(_ view: UIView) -> [UIScrollView] { ((view as? UIScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrolls) }
        let waiting = try heading("Waiting for You", in: window)
        let around = scrolls(window).map { $0.convert($0.bounds, to: window) }.filter { $0.contains(waiting) }
        return try XCTUnwrap(around.min { $0.width * $0.height < $1.width * $1.height }, "the list does not scroll")
    }

    /// The crease down to the bar at the foot of the window, which the system lays out by itself. The
    /// outermost points are left out: what a page draws up to its edge is still off the crease.
    private func clearBand(of crease: Crease, in window: UIWindow) throws -> CGRect {
        let inside = crease.runsDown ? crease.frame.insetBy(dx: 2, dy: 0) : crease.frame.insetBy(dx: 0, dy: 2)
        return inside.intersection(CGRect(x: 0, y: 0, width: window.bounds.width, height: try openRoom(in: window).maxY))
    }
}

/// The colours of a picture with one pixel a point.
private struct Picture {
    private let width: Int
    private let height: Int
    private let bytes: [UInt8]

    init(_ image: UIImage) throws {
        let drawn = try XCTUnwrap(image.cgImage)
        let size = CGRect(x: 0, y: 0, width: drawn.width, height: drawn.height)
        var bytes = [UInt8](repeating: 255, count: drawn.width * drawn.height * 4)
        bytes.withUnsafeMutableBytes { buffer in
            CGContext(data: buffer.baseAddress, width: drawn.width, height: drawn.height, bitsPerComponent: 8, bytesPerRow: drawn.width * 4,
                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)?.draw(drawn, in: size)
        }
        width = drawn.width
        height = drawn.height
        self.bytes = bytes
    }

    func sharpestEdge(in area: CGRect) -> Int {
        let area = area.integral.intersection(CGRect(x: 0, y: 0, width: width - 1, height: height - 1))
        guard !area.isEmpty else { return 0 }
        var sharpest = 0
        for y in Int(area.minY)..<Int(area.maxY) {
            for x in Int(area.minX)..<Int(area.maxX) {
                let pixel = (y * width + x) * 4
                for channel in pixel..<(pixel + 3) {
                    let colour = Int(bytes[channel])
                    sharpest = max(sharpest, abs(colour - Int(bytes[channel + 4])), abs(colour - Int(bytes[channel + width * 4])))
                }
            }
        }
        return sharpest
    }
}
