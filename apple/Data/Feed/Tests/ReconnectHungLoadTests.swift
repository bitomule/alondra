import AlondraContract
@testable import AlondraFeed
import Foundation
import XCTest

final class ReconnectHungLoadTests: XCTestCase {
    func testReconnectingSendsANewRequestForAViewWhoseRequestNeverEnded() async throws {
        let peer = FirstRequestHangsPeer()
        let session = FeedSession(transport: peer, client: .ios, lang: "en")
        var starts = await peer.starts.makeAsyncIterator()
        let hung = Task { try await session.load("tasks") }
        _ = await starts.next()

        await session.reconnect()
        let reopened = Task { try await session.load("tasks") }
        _ = await starts.next()

        let result = try await reopened.value
        guard case let .document(document) = result else { XCTFail("the reopened view got no document"); return }
        XCTAssertEqual(document.key, "tasks")
        let requests = await peer.requests
        XCTAssertGreaterThanOrEqual(requests, 2, "a request that never ended must not stand in for the one after reconnecting")
        hung.cancel()
        await session.stop()
    }

    func testReconnectingAnswersTheCallerWaitingOnTheRequestThatNeverEnded() async throws {
        let peer = FirstRequestHangsPeer()
        let session = FeedSession(transport: peer, client: .ios, lang: "en")
        var starts = await peer.starts.makeAsyncIterator()
        let waiting = Task { try await session.load("tasks") }
        _ = await starts.next()

        await session.reconnect()

        let result = try await waiting.value
        guard case .document = result else { XCTFail("the caller kept waiting for a request that never ended"); return }
        await session.stop()
    }
}

private actor FirstRequestHangsPeer: ViewTransport {
    nonisolated let starts: AsyncStream<String>
    private let continuation: AsyncStream<String>.Continuation
    private(set) var requests = 0

    init() { (starts, continuation) = AsyncStream.makeStream() }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        requests += 1
        continuation.yield(key)
        if requests == 1 {
            try await Task.sleep(for: .seconds(3600))
        }
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"\(client.rawValue)","version":"fresh",
        "cursor":"c","data_epoch":"e","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }
    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed { throw CancellationError() }
    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse { throw CancellationError() }
}
