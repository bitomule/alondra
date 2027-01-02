// implements: phone-connection/ahead
import AlondraContract
@testable import AlondraFeed
import AlondraNetworkReachability
import AlondraTestSupport
import AlondraTransport
import Foundation
import Testing

@Suite(.temporaryFiles)
struct ScreensAheadTests {
    enum Spared: CaseIterable, Sendable { case mobileData, hotspot, lowDataMode, lowPowerMode, background }

    private let mac = RowsMac()

    /// A session that already showed a list: its first answer settles which data the Mac holds, and
    /// restarts whatever was loading.
    private func session(saved: SavedScreens? = nil, mayAskAhead: @escaping @Sendable () -> Bool = { true }) async throws -> FeedSession {
        let session = FeedSession(transport: mac, client: .ios, lang: "en", saved: saved, mayAskAhead: mayAskAhead, restartCoalescing: .zero)
        _ = try await session.load("tasks")
        await mac.forgetReads()
        return session
    }

    private func rows(_ numbers: ClosedRange<Int>, mark: String = "m") -> [ScreenInSight] {
        numbers.map { ScreenInSight(key: .task("t\($0)"), mark: mark) }
    }

    /// Every request made in advance, and those that follow from it, ended.
    private func settle(_ session: FeedSession) async {
        while let asking = await session.askingAhead.values.first { await asking.value }
    }

    // spec: phone-connection/ahead/nothing-is-asked-for-in-advance-outside-an-open-app-on-wifi
    @Test(arguments: Spared.allCases)
    func nothingIsAskedForInAdvanceOutsideAnOpenAppOnWifi(_ spared: Spared) async throws {
        let use = switch spared {
        case .mobileData: NetworkUse(interface: "cellular", isExpensive: true)
        case .hotspot: NetworkUse(interface: "wifi", isExpensive: true)
        case .lowDataMode: NetworkUse(interface: "wifi", isConstrained: true)
        case .lowPowerMode, .background: NetworkUse(interface: "wifi")
        }
        let session = try await session { use.allowsAskingAhead(lowPower: spared == .lowPowerMode) }
        if spared == .background { await session.rest() }

        await session.show(rows(1...3), in: "tasks")
        await settle(session)

        #expect(await mac.reads == [])
        await session.stop()
    }

    @Test func onWifiWithTheAppInFrontTheRowsInSightAreAskedFor() async throws {
        let session = try await session { NetworkUse(interface: "wifi").allowsAskingAhead(lowPower: false) }
        await session.show(rows(1...3), in: "tasks")
        await settle(session)
        #expect(await mac.reads.sorted() == ["task:t1", "task:t2", "task:t3"])
        await session.stop()
    }

    // spec: phone-connection/ahead/what-the-user-opens-goes-before-what-is-asked-for-in-advance
    @Test func whatTheUserOpensGoesBeforeWhatWasNotSentYet() async throws {
        let session = try await session()
        await mac.hold()
        await session.show(rows(1...10), in: "tasks")
        await mac.waitForReads(2)

        let opening = Task { try await session.open("task:opened") }
        await mac.waitForReads(3)
        let first = await mac.reads
        #expect(Set(first.prefix(2)) == ["task:t1", "task:t2"])
        #expect(first.last == "task:opened")
        await mac.answer("task:t1")
        while await session.askingAhead["task:t1"] != nil { await Task.yield() }
        #expect(await Set(session.askingAhead.keys) == ["task:t2"], "nothing else leaves while the user waits")

        await mac.answerAll()
        _ = try await opening.value
        await settle(session)
        #expect(await mac.reads.count == 11)
        #expect(await mac.mostAtOnce(except: "task:opened") == 2)
        await session.stop()
    }

    // spec: phone-connection/ahead/a-row-already-asked-for-is-not-asked-for-again-while-it-stays-the-same
    @Test func aRowThatComesBackIsAskedForAgainOnlyWhenTheMacSaidItChanged() async throws {
        let session = try await session()
        await session.show(rows(1...1), in: "tasks")
        await settle(session)
        await session.show([], in: "tasks")
        await session.show(rows(1...1), in: "tasks")
        await settle(session)
        #expect(await mac.reads == ["task:t1"])

        let opened = try await session.open("task:t1")
        await session.close(opened.lease)
        await session.show(rows(1...1), in: "tasks")
        await settle(session)
        #expect(await mac.reads == ["task:t1"], "opening it changes nothing either")

        await session.show(rows(1...1, mark: "changed"), in: "tasks")
        await settle(session)
        #expect(await mac.reads == ["task:t1", "task:t1"])
        await session.stop()
    }

    // spec: phone-connection/ahead/a-row-already-asked-for-is-not-asked-for-again-while-it-stays-the-same
    @Test func theRowsOpenedOneAfterAnotherAreNotAskedForAgain() async throws {
        let session = try await session()
        await session.show(rows(1...9), in: "tasks")
        await settle(session)
        for row in rows(1...9) { await session.close(try await session.open(row.key.rawValue).lease) }
        await session.show(rows(1...9), in: "tasks")
        await settle(session)
        #expect(await mac.reads.count == 9)
        await session.stop()
    }

    // spec: phone-connection/ahead/what-was-asked-for-in-advance-takes-the-place-of-nothing-the-user-opened
    @Test func whatWasAskedForInAdvanceTakesThePlaceOfNothingTheUserOpened() async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let opened = (1...50).map { "card:c\($0)" }
        let saved = SavedScreens(directory: directory, lang: "en")
        let session = try await session(saved: saved)
        for key in opened { await session.close(try await session.open(key).lease) }
        await session.show(rows(1...20), in: "tasks")
        await settle(session)
        #expect(await mac.reads.count == 70)
        await session.stop()
        await saved.finish()

        await mac.goAway()
        let savedAgain = SavedScreens(directory: directory, lang: "en")
        let again = FeedSession(transport: mac, client: .ios, lang: "en", saved: savedAgain)
        for key in opened { #expect(try await again.open(key).document?.key == key) }
        await #expect(throws: URLError.self) { try await again.open("task:t1") }
        await again.stop()
        await savedAgain.finish()
    }

    @Test func whatTheMacDidNotBringIsAskedForAgainOnlyOnceTheConnectionIsRetried() async throws {
        let session = try await session()
        await mac.goAway()
        await session.show(rows(1...1), in: "tasks")
        await settle(session)
        await session.show(rows(1...1), in: "tasks")
        await settle(session)
        #expect(await mac.reads == ["task:t1"])
        await session.stop()
    }

    @Test func aScreenAskedForInAdvanceIsShownAsSavedWhileTheMacDoesNotAnswer() async throws {
        let session = try await session()
        await session.show(rows(1...1), in: "tasks")
        await settle(session)
        await session.catchUp()
        #expect(try await session.open("task:t1").document?.savedAt != nil)
        await session.stop()
    }
}

private actor RowsMac: ViewTransport {
    private(set) var reads: [String] = []
    private var waiting: [String: CheckedContinuation<Void, Never>] = [:]
    private var inProgress: Set<String> = []
    private var together: [Set<String>] = []
    private var holds = false
    private var away = false
    private var waitingForReads: (count: Int, continuation: CheckedContinuation<Void, Never>)?

    func forgetReads() { reads = []; together = [] }
    func hold() { holds = true }
    func goAway() { away = true }
    func answer(_ key: String) { waiting.removeValue(forKey: key)?.resume() }

    func answerAll() {
        holds = false
        for key in waiting.keys { answer(key) }
    }

    func waitForReads(_ count: Int) async {
        if reads.count >= count { return }
        await withCheckedContinuation { waitingForReads = (count, $0) }
    }

    func mostAtOnce(except key: String) -> Int { together.map { $0.subtracting([key]).count }.max() ?? 0 }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        reads.append(key)
        inProgress.insert(key)
        together.append(inProgress)
        defer { inProgress.remove(key) }
        if let waiting = waitingForReads, reads.count >= waiting.count {
            waitingForReads = nil
            waiting.continuation.resume()
        }
        if holds { await withCheckedContinuation { waiting[key] = $0 } }
        if away { throw URLError(.notConnectedToInternet) }
        return try ContractCodec.decode(ViewFetch.self, from: Data("""
        {"protocol":1,"view":"task","key":"\(key)","client":"ios","version":"v1","cursor":"c","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],
        "orchestrator":{"text":"idle","tone":"neutral"}},"sections":[]}
        """.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        throw CancellationError()
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse { throw FeedError.unknownCommand }
}
