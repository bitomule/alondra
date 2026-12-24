// implements: app-resend
import AlondraContract
@testable import AlondraFeed
import AlondraTransport
import Foundation
import XCTest

final class ViewObservationTests: XCTestCase {
    private func nextVersion(_ stream: inout AsyncThrowingStream<ViewFetch, any Error>.Iterator) async throws -> String? {
        if case .document(let document) = try await stream.next() { document.version } else { nil }
    }

    private func session(_ transport: ScriptedTransport) -> FeedSession {
        FeedSession(transport: transport, client: .ios, lang: "en")
    }

    func testYieldsTheFirstDocumentThenANewerOneEachTimeTheKeyChanges() async throws {
        let transport = ScriptedTransport(versions: ["tasks": "v1"])
        let session = session(transport)
        var documents = ViewObservation.stream(session: session, key: ViewKey(rawValue: "tasks")).makeAsyncIterator()

        let version = try await nextVersion(&documents)

        XCTAssertEqual(version, "v1")
        await transport.serve("tasks", version: "v2")
        await transport.changed(["tasks"])
        let refreshed = try await nextVersion(&documents)
        XCTAssertEqual(refreshed, "v2")
        await session.stop()
    }

    func testChangesToOtherKeysAndUnchangedRefreshesYieldNothing() async throws {
        let transport = ScriptedTransport(versions: ["tasks": "v1", "schedules": "f1"])
        let session = session(transport)
        _ = try await session.open("schedules")
        var documents = ViewObservation.stream(session: session, key: ViewKey(rawValue: "tasks")).makeAsyncIterator()
        let version = try await nextVersion(&documents)
        XCTAssertEqual(version, "v1")

        await transport.changed(["schedules"])
        await transport.changed(["tasks"])
        await transport.serve("tasks", version: "v3")
        await transport.changed(["tasks"])

        let refreshed = try await nextVersion(&documents)
        XCTAssertEqual(
            refreshed, "v3",
            "the stale for schedules and the stale that found tasks unchanged must not produce a document"
        )
        await session.stop()
    }

    func testAKeyTheDaemonDoesNotServeEndsTheStreamAsMissing() async throws {
        let transport = ScriptedTransport(versions: [:])
        let session = session(transport)
        do {
            for try await _ in ViewObservation.stream(session: session, key: ViewKey(rawValue: "tasks")) {
                XCTFail("nothing to show")
            }
            XCTFail("the stream must throw")
        } catch {
            XCTAssertEqual(error as? ViewsClientError, .missingView)
        }
        await session.stop()
    }

    func testAKeyThatDisappearsLaterEndsTheStreamAsMissing() async throws {
        let transport = ScriptedTransport(versions: ["tasks": "v1"])
        let session = session(transport)
        var documents = ViewObservation.stream(session: session, key: ViewKey(rawValue: "tasks")).makeAsyncIterator()
        let version = try await nextVersion(&documents)
        XCTAssertEqual(version, "v1")

        await transport.serve("tasks", version: nil)
        await transport.changed(["tasks"])
        do {
            _ = try await nextVersion(&documents)
            XCTFail("the stream must throw")
        } catch {
            XCTAssertEqual(error as? ViewsClientError, .missingView)
        }
        await session.stop()
    }

    /// The Mac says a view it cannot draw has changed in every answer that names it, so naming it
    /// again would make each poll return at once.
    func testAnOpenCardTheMacNoLongerHasLeavesThePoll() async throws {
        let transport = GoneCardTransport()
        let session = FeedSession(transport: transport, client: .ios, lang: "en", restartCoalescing: .zero)
        _ = try await session.open("home")
        _ = try await session.open("card:gone")
        var polls = transport.polls.makeAsyncIterator()
        let snapshots = await session.snapshots()

        let before = await polls.next()
        XCTAssertEqual(before, ["card:gone", "home"])
        await transport.removeCard()
        let after = await polls.next()
        XCTAssertEqual(after, ["home"])

        withExtendedLifetime(snapshots) {}
        await session.stop()
    }

    func testReleasesTheKeyWhenTheConsumerStops() async throws {
        let transport = ScriptedTransport(versions: ["tasks": "v1"])
        let session = session(transport)
        var snapshots = await session.snapshots().makeAsyncIterator()
        do {
            var documents = ViewObservation.stream(session: session, key: ViewKey(rawValue: "tasks")).makeAsyncIterator()
            let version = try await nextVersion(&documents)
            XCTAssertEqual(version, "v1")
        }
        while let snapshot = await snapshots.next() {
            if snapshot.documents["tasks"] == nil { break }
        }
        let open = await session.openViewKeys
        XCTAssertEqual(open, [])
        await session.stop()
    }
}

/// The daemon as a script: what it serves per key, and when it says something changed. Nothing waits
/// on a clock; a long poll returns when the test calls `changed`.
private actor ScriptedTransport: ViewTransport {
    private var versions: [String: String?]
    private let changes = Changes()

    init(versions: [String: String]) {
        self.versions = versions.mapValues { Optional($0) }
    }

    func serve(_ key: String, version: String?) { versions[key] = .some(version) }
    func changed(_ keys: [String]) async { await changes.push(keys) }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        guard let served = versions[key], let version = served else { throw FeedError.missingView }
        if known == version { return .unchanged(cursor: "c") }
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"ios","version":"\(version)",
        "cursor":"c","data_epoch":"epoch","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        guard let stale = await changes.next() else { throw CancellationError() }
        let json = """
        {"protocol":1,"cursor":"c","data_epoch":"epoch","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},
        "stale":\(String(decoding: try JSONEncoder().encode(stale), as: UTF8.self)),"reset":false,"superseded":false}
        """
        return try ContractCodec.decode(ViewFeed.self, from: Data(json.utf8))
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }
}

/// A queue the long poll waits on; cancelling the wait ends it, so a stopped feed never hangs.
private actor Changes {
    private var pending: [[String]] = []
    private var waiting: [(id: UUID, continuation: CheckedContinuation<[String]?, Never>)] = []

    func push(_ keys: [String]) {
        if waiting.isEmpty {
            pending.append(keys)
        } else {
            waiting.removeFirst().continuation.resume(returning: keys)
        }
    }

    func next() async -> [String]? {
        if !pending.isEmpty { return pending.removeFirst() }
        let id = UUID()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                if Task.isCancelled { continuation.resume(returning: nil) } else { waiting.append((id, continuation)) }
            }
        } onCancel: {
            Task { await self.cancelWaiting(id) }
        }
    }

    private func cancelWaiting(_ id: UUID) {
        guard let index = waiting.firstIndex(where: { $0.id == id }) else { return }
        waiting.remove(at: index).continuation.resume(returning: nil)
    }
}

/// Answers a poll at once when it names a card that is gone, and holds it otherwise, as the Mac does.
private actor GoneCardTransport: ViewTransport {
    nonisolated let polls: AsyncStream<[String]>
    private nonisolated let polled: AsyncStream<[String]>.Continuation
    private nonisolated let removal: AsyncStream<Void>
    private nonisolated let removed: AsyncStream<Void>.Continuation
    private var hasCard = true

    init() {
        (polls, polled) = AsyncStream<[String]>.makeStream()
        (removal, removed) = AsyncStream<Void>.makeStream()
    }

    func removeCard() {
        hasCard = false
        removed.yield()
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        guard key == "home" || hasCard else {
            throw APIError.server(status: 404, kind: "not_found", detail: nil, reasons: [])
        }
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"ios","version":"v1",
        "cursor":"c","data_epoch":"epoch","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        let named = views.map(\.key).sorted()
        polled.yield(named)
        if hasCard || !named.contains("card:gone") {
            for await _ in removal { break }
            try Task.checkCancellation()
        }
        let json = """
        {"protocol":1,"cursor":"c","data_epoch":"epoch","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},
        "stale":["card:gone"],"reset":false,"superseded":false}
        """
        return try ContractCodec.decode(ViewFeed.self, from: Data(json.utf8))
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }
}
