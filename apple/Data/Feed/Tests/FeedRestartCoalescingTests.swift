import AlondraContract
@testable import AlondraFeed
import AlondraTransport
import Foundation
import XCTest

final class FeedRestartCoalescingTests: XCTestCase {
    /// 7 Nov, iPhone on mobile data: 83 of 133 long polls were cancelled, 66 of them within a second
    /// of leaving, because each view that opened restarted the poll to add its key.
    func testViewsOpeningOneAfterAnotherSendOnePollForAll() async throws {
        let transport = CountingMac()
        let session = FeedSession(transport: transport, client: .ios, lang: "en", restartCoalescing: .milliseconds(200))
        let events = await session.events()
        _ = try await session.open(ViewKey.home.rawValue)
        _ = try await session.open(ViewKey.schedules.rawValue)
        _ = try await session.open(ViewKey.tasks.rawValue)
        try await transport.waitForPoll()
        try await Task.sleep(for: .milliseconds(400))
        let polls = await transport.polls
        XCTAssertEqual(polls.count, 1, "three opens inside the window start one poll")
        XCTAssertEqual(Set(polls[0]), ["home", "schedules", "tasks"])
        await session.stop()
        withExtendedLifetime(events) {}
    }

    func testClosingAViewKeepsThePollHolding() async throws {
        let transport = CountingMac()
        let session = FeedSession(transport: transport, client: .ios, lang: "en", restartCoalescing: .milliseconds(100))
        let events = await session.events()
        _ = try await session.open(ViewKey.home.rawValue)
        let tasks = try await session.open(ViewKey.tasks.rawValue)
        try await transport.waitForPoll()
        await session.close(tasks.lease)
        try await Task.sleep(for: .milliseconds(400))
        let polls = await transport.polls
        XCTAssertEqual(polls.count, 1, "closing a view does not cut and reopen the poll")
        await session.stop()
        withExtendedLifetime(events) {}
    }

    func testOpeningAViewDoesNotCheckTheActionJournalAgain() async throws {
        let transport = CountingMac()
        let reconciliations = Counter()
        let session = FeedSession(transport: transport, client: .ios, lang: "en", restartCoalescing: .milliseconds(50),
                                  reconcileActions: { _, _ in await reconciliations.increment() })
        let events = await session.events()
        _ = try await session.open(ViewKey.home.rawValue)
        try await Task.sleep(for: .milliseconds(300))
        _ = try await session.open(ViewKey.tasks.rawValue)
        try await Task.sleep(for: .milliseconds(300))
        await session.drainRecovery()
        let polls = await transport.polls
        let count = await reconciliations.value
        XCTAssertEqual(polls.count, 2, "the second view restarted the poll")
        XCTAssertEqual(count, 1, "the journal is reconciled once per connection, not once per view")
        await session.stop()
        withExtendedLifetime(events) {}
    }
}

private actor Counter {
    private(set) var value = 0
    func increment() { value += 1 }
}

private actor CountingMac: ViewTransport {
    private(set) var polls: [[String]] = []
    private var waiter: CheckedContinuation<Void, Never>?

    func waitForPoll() async throws {
        if !polls.isEmpty { return }
        await withCheckedContinuation { waiter = $0 }
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"ios","version":"v","cursor":"c","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],
        "orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        polls.append(views.map(\.key))
        waiter?.resume()
        waiter = nil
        try await Task.sleep(for: .seconds(60))
        throw CancellationError()
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }
}
