import AlondraContract
@testable import AlondraFeed
import AlondraTransport
import Foundation
import Synchronization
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
        let api = AlondraAPIClient(serviceURL: URL(string: "https://mac.example.com")!, deviceID: "phone-1", operations: EmptyAnswers())
        let session = FeedSession(transport: api, client: .mac, lang: "en")
        do {
            for try await _ in ViewObservation.stream(session: session, key: .home) { XCTFail("nothing to show") }
            XCTFail("the stream must throw")
        } catch {
            XCTAssertEqual(error as? ViewsClientError, .unreadable)
        }
        await session.stop()
    }

    func testAViewIsPolledEvenIfTheOneOpeningBesideItCannotBeRead() async throws {
        let mac = GatedMac(gated: "tasks")
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        let events = await session.events()
        // The first answer settles which data the Mac holds, and restarts whatever was loading.
        _ = try await session.load("schedules")
        let beside = Task { try await session.open("tasks") }
        await mac.waitForTheGate()
        _ = try await session.open("home")
        await mac.release(throwing: FeedError.unreadable)
        _ = try? await beside.value
        let polled = await mac.nextHeldPoll()
        XCTAssertEqual(polled, ["home"])
        await session.stop()
        withExtendedLifetime(events) {}
    }

    func testClosingAViewWhileItIsReadKeepsTheOthersPolled() async throws {
        let mac = GatedMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        let events = await session.events()
        _ = try await session.open("home")
        let tasks = try await session.open("tasks")
        let before = await mac.nextHeldPoll(naming: ["home", "tasks"])
        XCTAssertEqual(before, ["home", "tasks"])
        await mac.change("tasks", gated: true)
        await mac.waitForTheGate()
        await session.close(tasks.lease)
        let after = await mac.nextHeldPoll(naming: ["home"])
        XCTAssertEqual(after, ["home"])
        await session.stop()
        withExtendedLifetime(events) {}
    }

    func testAChangeThisAppCannotReadIsToldAndTheOthersStayCurrent() async throws {
        let mac = GatedMac()
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        let events = await session.events()
        _ = try await session.open("home")
        let shown = Mutex<[String]>([])
        let screen = Task {
            for try await fetch in ViewObservation.stream(session: session, key: ViewKey(rawValue: "tasks")) {
                if case .document(let document) = fetch { shown.withLock { $0.append(document.version) } }
            }
        }
        _ = await mac.nextHeldPoll(naming: ["home", "tasks"])
        await mac.change("tasks", unreadable: true)
        let deadline = Task { try await Task.sleep(for: .seconds(5)); screen.cancel() }
        defer { deadline.cancel() }
        do {
            try await screen.value
            XCTFail("the screen must be told")
        } catch {
            XCTAssertEqual(error as? ViewsClientError, .unreadable)
        }
        let polled = await mac.nextHeldPoll(naming: ["home"])
        XCTAssertEqual(polled, ["home"], "the poll holds with the views this app can read")
        XCTAssertEqual(shown.withLock { $0 }, ["v1"])
        await session.stop()
        withExtendedLifetime(events) {}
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
    private var holding = false
    private var waiter: CheckedContinuation<Void, Never>?

    func change() { version = "v2" }

    func waitForAHeldPoll() async throws {
        if holding { return }
        await withCheckedContinuation { waiter = $0 }
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        asked.append("view")
        if version == "v2" { try await Task.sleep(for: .milliseconds(200)) }
        let json = """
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

private struct EmptyAnswers: OperationAPI {
    func perform(_ request: APIRequest) async throws -> APIResponse { .completed(status: 200, body: Data("{}".utf8)) }
}

/// Holds each poll until a view it names changes, and the read of one view until it is released.
private actor GatedMac: ViewTransport {
    private var gated: String?
    private var unreadable: Set<String> = []
    private var versions: [String: String] = [:]
    private var gate: CheckedContinuation<Void, any Error>?
    private var gateReached: CheckedContinuation<Void, Never>?
    private var held: [String]?
    private var poll: CheckedContinuation<Void, Never>?
    private var pollWaiter: (naming: [String]?, continuation: CheckedContinuation<[String], Never>)?

    init(gated: String? = nil) { self.gated = gated }

    func change(_ key: String, gated: Bool = false, unreadable: Bool = false) {
        versions[key] = "v2"
        if gated { self.gated = key }
        if unreadable { self.unreadable.insert(key) }
        endPoll()
    }

    func waitForTheGate() async {
        if gate == nil { await withCheckedContinuation { gateReached = $0 } }
    }

    func release(throwing error: any Error) {
        gate?.resume(throwing: error)
        gate = nil
    }

    func nextHeldPoll(naming keys: [String]? = nil) async -> [String] {
        if let held, keys == nil || held == keys { return held }
        let deadline = Task { try await Task.sleep(for: .seconds(5)); giveUp() }
        defer { deadline.cancel() }
        return await withCheckedContinuation { pollWaiter = (keys, $0) }
    }

    private func giveUp() {
        pollWaiter?.continuation.resume(returning: held ?? [])
        pollWaiter = nil
    }

    private func endPoll() {
        held = nil
        poll?.resume()
        poll = nil
    }

    private func cancelGate() { release(throwing: CancellationError()) }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        if gated == key {
            gated = nil
            try await withTaskCancellationHandler {
                try await withCheckedThrowingContinuation { continuation in
                    gate = continuation
                    gateReached?.resume()
                    gateReached = nil
                }
            } onCancel: { Task { await self.cancelGate() } }
        }
        if unreadable.contains(key) { throw FeedError.unreadable }
        let version = versions[key] ?? "v1"
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"\(client.rawValue)","version":"\(version)","cursor":"c","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],
        "orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        var stale = changed(views)
        if stale.isEmpty, !views.isEmpty {
            endPoll()
            await withTaskCancellationHandler {
                await withCheckedContinuation { continuation in
                    guard !Task.isCancelled else { return continuation.resume() }
                    poll = continuation
                    let keys = views.map(\.key).sorted()
                    held = keys
                    if let waiter = pollWaiter, waiter.naming == nil || waiter.naming == keys {
                        pollWaiter = nil
                        waiter.continuation.resume(returning: keys)
                    }
                }
            } onCancel: { Task { await self.endPoll(of: views) } }
            try Task.checkCancellation()
            stale = changed(views)
        }
        let json = """
        {"protocol":1,"cursor":"c","data_epoch":"e","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"stale":[\(stale.map { "\"\($0)\"" }.joined(separator: ","))],"reset":false,"superseded":false}
        """
        return try ContractCodec.decode(ViewFeed.self, from: Data(json.utf8))
    }

    private func endPoll(of views: [OpenViewVersion]) {
        if held == views.map(\.key).sorted() { endPoll() }
    }

    private func changed(_ views: [OpenViewVersion]) -> [String] {
        views.filter { $0.version != versions[$0.key] ?? "v1" }.map(\.key).sorted()
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }
}
