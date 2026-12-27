import AlondraContract
@testable import AlondraFeed
import AlondraTransport
import Foundation
import XCTest

/// The Mac says what changed in one answer, so a view it did not name is never read again, and one
/// it named is read once however many screens show it.
final class ReconnectReadsTests: XCTestCase {
    private typealias Documents = AsyncThrowingStream<ViewFetch, any Error>.Iterator

    private func observe(_ key: String, in session: FeedSession) -> Documents {
        ViewObservation.stream(session: session, key: ViewKey(rawValue: key)).makeAsyncIterator()
    }

    private func wait(for version: String, in documents: inout Documents) async throws {
        while let fetch = try await documents.next() {
            if case .document(let document) = fetch, document.version == version { return }
        }
        XCTFail("the observation ended before \(version)")
    }

    // spec: app-resend/reads/reconnecting-reads-no-view-that-stayed-the-same [unit]
    func testReconnectingReadsNoViewTheMacDoesNotNameAsChanged() async throws {
        let mac = CountingMac(["home": "h1", "card:a": "a1"])
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        var queue = observe("home", in: session), badge = observe("home", in: session), card = observe("card:a", in: session)
        try await wait(for: "h1", in: &queue)
        try await wait(for: "h1", in: &badge)
        try await wait(for: "a1", in: &card)
        await mac.holding()
        await mac.forgetReads()

        await session.reconnect()
        await mac.heldAfterAnsweringAtOnce()

        let whenNothingChanged = await mac.reads
        XCTAssertEqual(whenNothingChanged, [], "nothing changed on the Mac while the phone was away")
        let questions = await mac.questionsAnsweredAtOnce
        XCTAssertEqual(questions, 1, "coming back is one question")
        await mac.change("home", to: "h2")
        try await wait(for: "h2", in: &queue)
        try await wait(for: "h2", in: &badge)
        let afterAChange = await mac.reads
        XCTAssertEqual(afterAChange, ["home"])
        await session.stop()
    }

    // spec: app-resend/reads/a-changed-view-is-read-once-however-many-screens-show-it [unit]
    func testAChangedViewIsReadOnceForEveryScreenThatShowsIt() async throws {
        let mac = CountingMac(["home": "h0", "card:a": "a1"])
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        var queue = observe("home", in: session), badge = observe("home", in: session), card = observe("card:a", in: session)
        try await wait(for: "h0", in: &queue)
        try await wait(for: "h0", in: &badge)
        try await wait(for: "a1", in: &card)
        await mac.forgetReads()

        for change in 1 ... 20 {
            await mac.change("home", to: "h\(change)")
            try await wait(for: "h\(change)", in: &queue)
            try await wait(for: "h\(change)", in: &badge)
        }

        let reads = await mac.reads
        XCTAssertEqual(reads, Array(repeating: "home", count: 20))
        await session.stop()
    }

    // spec: app-resend/reads/a-mac-that-went-back-to-an-older-version-is-read-again-as-that-version-writes [unit]
    func testAMacThatWentBackToAnOlderVersionIsReadAgainAsThatVersionWrites() async throws {
        for older in [CountingMac.Older.offersNothing, .refusesAnnouncements] {
            let mac = CountingMac(["home": "h1", "card:a": "a1"])
            let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
            var queue = observe("home", in: session), card = observe("card:a", in: session)
            try await wait(for: "h1", in: &queue)
            try await wait(for: "a1", in: &card)
            let before = await mac.announced
            XCTAssertEqual(before, ["provider_accounts"])

            await mac.goBack(to: older)
            await session.reconnect()

            try await wait(for: "older-h1", in: &queue)
            try await wait(for: "older-a1", in: &card)
            await mac.heldAfterAnsweringAtOnce()
            let after = await mac.announced
            XCTAssertEqual(after, [], "\(older)")
            await session.stop()
        }
    }

    func testAMacThatRefusesEveryPollIsNotAskedInALoop() async throws {
        let mac = CountingMac(["home": "h1"])
        let session = FeedSession(transport: mac, client: .ios, lang: "en", restartCoalescing: .zero)
        var queue = observe("home", in: session)
        try await wait(for: "h1", in: &queue)
        await mac.holding()
        await mac.refuseEveryPoll()
        await session.reconnect()

        await mac.refused(2)
        for _ in 0 ..< 200 { await Task.yield() }

        let polls = await mac.refusals
        XCTAssertLessThanOrEqual(polls, 3, "once with what the app announces, and at most twice more while it settles")
        await session.stop()
    }
}

/// Offers a capability in every answer, as the Mac does, answers a poll at once when a view it names
/// is out of date, and holds it until the next change otherwise.
private actor CountingMac: ViewTransport {
    enum Older { case offersNothing, refusesAnnouncements }

    private(set) var reads: [String] = []
    /// What the last request the Mac did not refuse announced.
    private(set) var announced: [String] = []
    /// Refused questions that wanted an answer at once, as every one does until the Mac answers a
    /// reconnection: one that opening a view had already sent wants to be held, and is left out.
    private(set) var refusals = 0
    private var older: Older?
    private var refusesPolls = false
    private var waitingForRefusals: (count: Int, continuation: CheckedContinuation<Void, Never>)?
    private var versions: [String: String]
    private var held: [UUID: AsyncStream<Void>.Continuation] = [:]
    private(set) var questionsAnsweredAtOnce = 0
    private var answeredAtOnce: Bool { questionsAnsweredAtOnce > 0 }
    private var waitingForHold: CheckedContinuation<Void, Never>?
    private var waitingForAnyHold: CheckedContinuation<Void, Never>?

    init(_ versions: [String: String]) { self.versions = versions }

    func forgetReads() {
        reads = []
        questionsAnsweredAtOnce = 0
    }

    func goBack(to version: Older) {
        older = version
        questionsAnsweredAtOnce = 0
        versions = versions.mapValues { "older-\($0)" }
    }

    func refuseEveryPoll() { refusesPolls = true }

    func refused(_ count: Int) async {
        if refusals >= count { return }
        await withCheckedContinuation { waitingForRefusals = (count, $0) }
    }

    func change(_ key: String, to version: String) {
        versions[key] = version
        for poll in held.values { poll.finish() }
        held = [:]
    }

    func holding() async {
        if !held.isEmpty { return }
        await withCheckedContinuation { waitingForAnyHold = $0 }
    }

    /// Returns once the poll that is answered at once was, and the next one holds.
    func heldAfterAnsweringAtOnce() async {
        if answeredAtOnce, !held.isEmpty { return }
        await withCheckedContinuation { waitingForHold = $0 }
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        try await fetchView(key: key, client: client, lang: lang, known: known, capabilities: [])
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?, capabilities: [String]) async throws -> ViewFetch {
        reads.append(key)
        try hear(capabilities)
        guard let version = versions[key] else { throw FeedError.missingView }
        if known == version { return .unchanged(cursor: "c") }
        let json = """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"ios","version":"\(version)","cursor":"c","data_epoch":"e",
        \(Self.status),"sections":[]\(service)}
        """
        return try ContractCodec.decode(ViewFetch.self, from: Data(json.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        try await fetchChanges(client: client, lang: lang, wait: wait, cursor: cursor, views: views, capabilities: [])
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion],
                      capabilities: [String]) async throws -> ViewFeed {
        if refusesPolls { try refuse(answeredAtOnce: wait == 0) }
        try hear(capabilities)
        if wait == 0 { questionsAnsweredAtOnce += 1 }
        if wait > 0, stale(views).isEmpty { try await hold() }
        let names = stale(views).map { "\"\($0)\"" }.joined(separator: ",")
        let json = """
        {"protocol":1,"cursor":"c","data_epoch":"e",\(Self.status),"stale":[\(names)],"reset":false,"superseded":false\(service)}
        """
        return try ContractCodec.decode(ViewFeed.self, from: Data(json.utf8))
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        throw FeedError.unknownCommand
    }

    private func hear(_ capabilities: [String]) throws {
        if older == .refusesAnnouncements, !capabilities.isEmpty { try refuse(answeredAtOnce: true) }
        announced = capabilities
    }

    private func refuse(answeredAtOnce: Bool) throws {
        if answeredAtOnce { refusals += 1 }
        if let waiting = waitingForRefusals, refusals >= waiting.count {
            waitingForRefusals = nil
            waiting.continuation.resume()
        }
        throw APIError.server(status: 400, kind: "invalid_input", detail: nil, reasons: [])
    }

    private func stale(_ views: [OpenViewVersion]) -> [String] {
        views.filter { $0.version != versions[$0.key] }.map(\.key)
    }

    private func hold() async throws {
        let id = UUID()
        let (change, continuation) = AsyncStream<Void>.makeStream()
        held[id] = continuation
        waitingForAnyHold?.resume(); waitingForAnyHold = nil
        if answeredAtOnce { waitingForHold?.resume(); waitingForHold = nil }
        for await _ in change {}
        held[id] = nil
        try Task.checkCancellation()
    }

    private static let status = """
    "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}}
    """
    private var service: String {
        older == nil ? #","service":{"version":"test","views_protocol":{"min":1,"max":1},"capabilities":["provider_accounts"]}"# : ""
    }
}
