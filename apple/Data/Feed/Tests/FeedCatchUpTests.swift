import AlondraContract
@testable import AlondraFeed
import AlondraTransport
import Foundation
import XCTest

/// Once the connection is back, what the Mac has is asked for at once and said to be current only
/// after every open view was brought up to date.
final class FeedCatchUpTests: XCTestCase {
    // spec: phone-connection/saved-data/mark-goes-when-current
    func testTheFirstQuestionAfterConnectingIsAnsweredAtOnceAndCurrentComesAfterTheQueue() async throws {
        let mac = ChangingMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero,
                                  now: { Date(timeIntervalSince1970: 100) })
        var events = await session.events().makeAsyncIterator()
        _ = try await session.open(ViewKey.home.rawValue)
        try await mac.polled(1)
        await mac.settleACard()
        await session.catchUp()

        var drawn: String?
        while let event = await events.next() {
            if case .snapshot(let snapshot) = event { drawn = snapshot.documents["home"]?.version ?? drawn }
            guard case .current(let confirmation) = event else { continue }
            XCTAssertEqual(drawn, "v2", "the queue without the settled card is out before it is called current")
            XCTAssertEqual(confirmation, FeedConfirmation(at: Date(timeIntervalSince1970: 100), versions: ["home": "v2"]))
            break
        }
        try await mac.polled(3)
        let waits = await mac.waits
        XCTAssertEqual(waits, [50, 0, 50], "asked at once on connecting, then holding again")
        await session.stop()
    }

    // spec: phone-connection/saved-data/mark-goes-with-nothing-new
    func testWithNothingNewTheFirstAnswerSaysItIsCurrent() async throws {
        let mac = ChangingMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        var events = await session.events().makeAsyncIterator()
        _ = try await session.open(ViewKey.home.rawValue)
        try await mac.polled(1)
        await session.reconnect()
        while let event = await events.next() {
            guard case .current(let confirmation) = event else { continue }
            XCTAssertEqual(confirmation.versions, ["home": "v1"])
            break
        }
        let waits = await mac.waits
        XCTAssertEqual(Array(waits.prefix(2)), [50, 0])
        await session.stop()
    }

    // spec: phone-connection/saved-data/background-is-not-connected
    func testInTheBackgroundNothingIsAskedAndTheReturnAsksAtOnce() async throws {
        let mac = ChangingMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        var events = await session.events().makeAsyncIterator()
        _ = try await session.open(ViewKey.home.rawValue)
        try await mac.polled(1)

        await session.rest()
        let cut = await mac.cut
        XCTAssertEqual(cut, 1, "the question that was waiting ended before the app finished leaving")
        await session.reconnect()
        await session.catchUp()
        try await Task.sleep(for: .milliseconds(50))
        let inBackground = await mac.waits
        XCTAssertEqual(inBackground, [50])
        let held = await session.heldDocument("home")
        XCTAssertEqual(held?.version, "v1", "the screen keeps what it had")

        await mac.settleACard()
        await session.wake()
        while let event = await events.next() {
            guard case .current(let confirmation) = event else { continue }
            XCTAssertEqual(confirmation.versions, ["home": "v2"])
            break
        }
        let waits = await mac.waits
        XCTAssertEqual(Array(waits.prefix(2)), [50, 0])
        await session.stop()
    }
}

/// Holds a poll that may wait, and answers one that may not with what changed.
private actor ChangingMac: ViewTransport {
    private(set) var waits: [UInt] = []
    private(set) var cut = 0
    private var version = "v1"
    private var pollers: [(count: Int, continuation: CheckedContinuation<Void, Never>)] = []

    func settleACard() { version = "v2" }

    func polled(_ count: Int) async throws {
        guard waits.count < count else { return }
        await withCheckedContinuation { pollers.append((count, $0)) }
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"ios","version":"\(version)","cursor":"\(version)","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],
        "orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        waits.append(wait)
        for poller in pollers where poller.count <= waits.count { poller.continuation.resume() }
        pollers.removeAll { $0.count <= waits.count }
        if wait > 0 {
            do { try await Task.sleep(for: .seconds(60)) } catch { cut += 1; throw error }
        }
        let stale = views.filter { $0.version != version }.map { "\"\($0.key)\"" }.joined(separator: ",")
        let json = """
        {"protocol":1,"cursor":"\(version)","data_epoch":"e","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"stale":[\(stale)],"reset":false,"superseded":false}
        """
        return try ContractCodec.decode(ViewFeed.self, from: Data(json.utf8))
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }
}
