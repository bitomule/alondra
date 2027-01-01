// implements: phone-connection/ahead
import AlondraContract
import AlondraFeed
@testable import AlondraFeatures
import AppKit
import SwiftUI
import XCTest

final class ScreensAheadTests: XCTestCase {
    private struct List: View {
        let rows: [ScreenInSight]
        let ahead: ScreensAhead

        var body: some View {
            ScrollView {
                LazyVStack {
                    ForEach(rows, id: \.key.rawValue) { row in
                        Color.blue.frame(height: 60).leads(to: row)
                    }
                }
            }
            .asksAhead(as: "list")
            .environment(\.screensAhead, ahead)
            .frame(width: 300, height: 400)
        }
    }

    // spec: phone-connection/ahead/what-is-in-sight-is-there-when-it-is-tapped
    @MainActor func testTheCardsOfTheQueueShowTheirContentWithoutWaitingForTheMac() async throws {
        let cards = try Fixtures.document("home-ios").firstCards
        XCTAssertEqual(cards.count, 3)
        try await tapOneInSight(cards.map { ScreenInSight(key: ViewKey(rawValue: $0.key), mark: "") })
    }

    // spec: phone-connection/ahead/what-is-in-sight-is-there-when-it-is-tapped
    @MainActor func testTheTasksOfTheListShowTheirContentWithoutWaitingForTheMac() async throws {
        let board = TasksBoard(document: try Samples.document("tasks-populated"))
        let requests = board.active.requests
        var seen: Set<ViewKey> = []
        let rows = requests.flatMap(\.tasks).compactMap(\.screenAhead).filter { seen.insert($0.key).inserted }
        XCTAssertGreaterThanOrEqual(rows.count, 3)
        XCTAssertTrue(rows.allSatisfy { $0.key.rawValue.hasPrefix("task:") }, "\(rows.map(\.key))")
        try await tapOneInSight(Array(rows.prefix(3)))
    }

    // spec: phone-connection/ahead/what-is-in-sight-is-there-when-it-is-tapped
    @MainActor func testTheSpecsOfAnOpenTaskShowTheirContentWithoutWaitingForTheMac() async throws {
        let detail = TaskDetail(document: try Samples.document("task-detail", editing: { object in
            var sections = object["sections"] as? [[String: Any]] ?? []
            sections.append(["id": "specs", "title": "Specs", "collapsed": false, "items": [
                ["type": "actions", "actions": [[
                    "id": "", "label": "See the specs", "style": "plain", "presentation": "button", "input": ["kind": "none"],
                    "attachments": false, "enabled": true, "link": ["kind": "view", "key": "task_specs:t-1"],
                ]]],
            ]])
            object["sections"] = sections
        }))
        let rows = detail.waiting.elements.compactMap(\.screenAhead) + [try XCTUnwrap(detail.specsAhead)]
        XCTAssertEqual(rows.last?.key.rawValue, "task_specs:t-1")
        try await tapOneInSight(rows)
    }

    @MainActor func testARowOutOfSightIsNotAskedFor() async throws {
        let mac = AnsweringMac()
        let session = try await session(on: mac)
        let rows = (1...40).map { ScreenInSight(key: .task("t\($0)"), mark: "") }
        let window = show(rows, in: session)
        defer { window.close() }
        try await wait { await mac.reads.contains("task:t3") }
        let reads = await mac.reads
        XCTAssertFalse(reads.contains("task:t40"))
        await session.stop()
    }

    @MainActor private func tapOneInSight(_ rows: [ScreenInSight], file: StaticString = #filePath, line: UInt = #line) async throws {
        let mac = AnsweringMac()
        let session = try await session(on: mac)
        let window = show(rows, in: session)
        defer { window.close() }
        try await wait { await mac.answered.isSuperset(of: rows.map(\.key.rawValue)) }
        let tapped = try XCTUnwrap(rows.last)
        await mac.stopAnswering()

        var documents = ViewsClient.live(session: session, sender: ViewActionSender(transport: mac), monitor: ConnectionMonitor { _ in .macNotAnswering })
            .observe(tapped.key).makeAsyncIterator()
        guard case .document(let document)? = try await documents.next() else {
            return XCTFail("nothing was shown", file: file, line: line)
        }
        XCTAssertEqual(document.key, tapped.key.rawValue, file: file, line: line)
        let reads = await mac.reads
        XCTAssertEqual(reads.count { $0 == tapped.key.rawValue }, 1, file: file, line: line)
        await session.stop()
    }

    /// It already showed the list: the first answer settles which data the Mac holds, and restarts
    /// whatever was loading.
    @MainActor private func session(on mac: AnsweringMac) async throws -> FeedSession {
        let session = FeedSession(transport: mac, client: .ios, lang: "en", mayAskAhead: { true })
        _ = try await session.load("tasks")
        return session
    }

    @MainActor private func show(_ rows: [ScreenInSight], in session: FeedSession) -> NSWindow {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 300, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: List(rows: rows, ahead: ScreensAhead { await session.show($0, in: $1) }))
        window.orderFront(nil)
        window.contentView?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        return window
    }

    @MainActor private func wait(until condition: () async -> Bool) async throws {
        for _ in 0..<300 {
            if await condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("the rows in sight were not asked for")
    }
}

private actor AnsweringMac: ViewTransport {
    private(set) var reads: [String] = []
    private(set) var answered: Set<String> = []
    private var silent = false

    func stopAnswering() { silent = true }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        reads.append(key)
        if silent { try await Task.sleep(for: .seconds(3600)) }
        defer { answered.insert(key) }
        return try ContractCodec.decode(ViewFetch.self, from: Data("""
        {"protocol":1,"view":"task","key":"\(key)","client":"ios","version":"v1","cursor":"c","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],
        "orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        try await Task.sleep(for: .seconds(3600))
        throw CancellationError()
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse { throw FeedError.unknownCommand }
}
