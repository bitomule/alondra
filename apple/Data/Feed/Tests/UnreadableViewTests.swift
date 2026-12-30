import AlondraContract
@testable import AlondraFeed
import AlondraTransport
import Foundation
import XCTest

final class UnreadableViewTests: XCTestCase {
    private static let unreadable = ViewKey(rawValue: "card:github.com/ana/shop#~2")

    /// 30 Dec: a card the app refused to ask for was tried again on every answer of the Mac. Each try
    /// restarted the poll and cut the read of what had changed, so the phone asked for the same card
    /// five times a second and never showed the new one.
    func testAViewThatCannotBeReadNeverKeepsTheOthersFromBeingBroughtUpToDate() async throws {
        let mac = SlowMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        let home = try await session.open(ViewKey.home.rawValue)
        XCTAssertEqual(home.document?.version, "v1")
        await mac.change()
        let retries = Task {
            for await _ in await session.reconnections() {
                do { for try await _ in ViewObservation.stream(session: session, key: Self.unreadable) {} } catch {}
            }
        }
        while await session.reconnectionListeners == 0 { await Task.yield() }
        let events = await session.events()
        try await mac.waitForAHeldPoll()

        let shown = await session.heldDocument("home")?.version
        let asked = await mac.asked
        XCTAssertEqual(shown, "v2")
        XCTAssertEqual(asked, ["view", "changes", "view", "changes"], "one answer names what changed, one read brings it, and the poll holds")
        retries.cancel()
        await session.stop()
        withExtendedLifetime(events) {}
    }

    func testListeningAgainKeepsThePollInProgress() async throws {
        let mac = SlowMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        let first = await session.events()
        _ = try await session.open(ViewKey.home.rawValue)
        try await mac.waitForAHeldPoll()
        let generation = await session.generation
        let second = await session.events()
        let after = await session.generation
        XCTAssertEqual(after, generation)
        await session.stop()
        withExtendedLifetime((first, second)) {}
    }

    func testAKeyTheAppCannotAskForIsTheAppsFaultAndNotTheMacs() async throws {
        let mac = SlowMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en")
        do {
            for try await _ in ViewObservation.stream(session: session, key: Self.unreadable) { XCTFail("nothing to show") }
            XCTFail("the stream must throw")
        } catch {
            XCTAssertEqual(error as? ViewsClientError, .unreadable)
        }
        let asked = await mac.asked
        XCTAssertEqual(asked, [])
        await session.stop()
    }

    func testAnAnswerTheAppCannotDecodeIsTheAppsFaultAndNotTheMacs() async throws {
        let session = FeedSession(transport: SlowMac(answer: "{}"), client: .mac, lang: "en")
        do {
            for try await _ in ViewObservation.stream(session: session, key: .home) { XCTFail("nothing to show") }
            XCTFail("the stream must throw")
        } catch {
            XCTAssertEqual(error as? ViewsClientError, .unreadable)
        }
        await session.stop()
    }

    func testTheCardOfAPullRequestWithAnEarlierRecordOpensOnThePhoneAndOnTheMac() async throws {
        let key = "card:github.com/ana/shop#12~2"
        for client in [ViewClient.ios, .mac] {
            let session = FeedSession(transport: SlowMac(), client: client, lang: "en")
            let opened = try await session.open(key)
            XCTAssertEqual(opened.document?.key, key)
            await session.stop()
        }
    }
}

/// Answers a poll at once while a view it names is out of date, and holds it otherwise. What
/// changed takes a moment to be read, as over a real network.
private actor SlowMac: ViewTransport {
    private(set) var asked: [String] = []
    private var version = "v1"
    private let answer: String?
    private var holding = false
    private var waiter: CheckedContinuation<Void, Never>?

    init(answer: String? = nil) { self.answer = answer }

    func change() { version = "v2" }

    func waitForAHeldPoll() async throws {
        if holding { return }
        await withCheckedContinuation { waiter = $0 }
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        asked.append("view")
        if version == "v2" { try await Task.sleep(for: .milliseconds(200)) }
        let json = answer ?? """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"\(client.rawValue)","version":"\(version)","cursor":"\(version)","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],
        "orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        asked.append("changes")
        let stale = views.filter { $0.version != version }.map { "\"\($0.key)\"" }
        if stale.isEmpty || asked.count > 40 {
            holding = true
            waiter?.resume()
            waiter = nil
            try await Task.sleep(for: .seconds(60))
        }
        let json = """
        {"protocol":1,"cursor":"\(version)","data_epoch":"e","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"stale":[\(stale.joined(separator: ","))],"reset":false,"superseded":false}
        """
        return try ContractCodec.decode(ViewFeed.self, from: Data(json.utf8))
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }
}
