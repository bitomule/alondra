import AlondraContract
@testable import AlondraFeed
import AlondraTestSupport
import AlondraTransport
import Foundation
import Synchronization
import Testing

@Suite(.temporaryFiles, .timeLimit(.minutes(1)))
struct SavedScreensTests {
    private let mac = KeepingMac()

    private func app(on directory: URL, lang: String = "en", at time: Date = Date(timeIntervalSince1970: 100)) -> OpenApp {
        let saved = SavedScreens(directory: directory, lang: lang)
        return OpenApp(session: FeedSession(transport: mac, client: .ios, lang: lang, saved: saved, asksOfferFirst: true,
                                            restartCoalescing: .zero, now: { time }), saved: saved)
    }

    // spec: phone-connection/launch/the-50-last-cards-and-tasks-are-kept
    @Test func theFiftyOpenedLastAreKeptAndTheOneBeforeAsksTheMac() async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let keys = (1...51).map { $0.isMultiple(of: 2) ? "task:t\($0)" : "card:c\($0)" }
        let first = app(on: directory)
        _ = try await first.screen("home")
        _ = try await first.screen("tasks")
        for key in keys { _ = try await first.screen(key) }
        await first.close()

        await mac.goAway()
        let again = app(on: directory)
        for key in keys.dropFirst() + ["home", "tasks"] {
            #expect(try await again.screen(key)?.title == "\(key) v1")
        }
        await #expect(throws: URLError.self) { try await again.screen(keys[0]) }
        await again.close()
    }

    // spec: phone-connection/launch/the-50-last-cards-and-tasks-are-kept
    @Test func openingASavedOneAgainMakesItTheLast() async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let first = app(on: directory)
        for key in (1...50).map({ "card:c\($0)" }) + ["card:c1", "card:c51"] { _ = try await first.screen(key) }
        await first.close()

        await mac.goAway()
        let again = app(on: directory)
        #expect(try await again.screen("card:c1") != nil)
        await #expect(throws: URLError.self) { try await again.screen("card:c2") }
        await again.close()
    }

    // spec: phone-connection/launch/the-app-opens-with-its-saved-screens
    @Test func theTimeOfASavedScreenIsTheLastTheMacConfirmedIt() async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let first = app(on: directory, at: Date(timeIntervalSince1970: 100))
        _ = try await first.screen("home")
        await first.close()

        let second = app(on: directory, at: Date(timeIntervalSince1970: 200))
        var home = ViewObservation.stream(session: second.session, key: .home).makeAsyncIterator()
        guard case .document(let saved) = try await home.next() else { Issue.record("nothing saved"); return }
        #expect(saved.savedAt == Date(timeIntervalSince1970: 100))
        guard case .document(let confirmed) = try await home.next() else { Issue.record("never confirmed"); return }
        #expect(confirmed.version == saved.version)
        #expect(confirmed.savedAt == nil)
        await second.close()
        #expect(await mac.sent == ["home"], "the Mac only said it had not changed")

        await mac.goAway()
        let third = app(on: directory, at: Date(timeIntervalSince1970: 300))
        #expect(try await third.screen("home")?.savedAt == Date(timeIntervalSince1970: 200))
        await third.close()
    }

    // spec: app-resend/reads/coming-back-to-a-screen-that-stayed-the-same-reads-nothing
    @Test func comingBackToAScreenShowsItAsItWasWithoutAskingForIt() async throws {
        let app = app(on: try TestFiles.directory().appending(path: "mac"))
        var queue = ViewObservation.stream(session: app.session, key: .home).makeAsyncIterator()
        _ = try await queue.next()
        var looks: [Bool] = []
        for _ in 1 ... 10 {
            let opened = try await app.session.open("task:a")
            looks.append(opened.document?.savedAt != nil)
            await app.session.close(opened.lease)
        }
        await app.close()
        let reads = await mac.reads
        #expect(reads == ["home", "task:a"])
        #expect(looks == Array(repeating: false, count: 10))
    }

    // spec: app-resend/reads/coming-back-to-a-screen-that-stayed-the-same-reads-nothing
    @Test func aMacAppComingBackToAScreenAsksForItOnce() async throws {
        let session = FeedSession(transport: mac, client: .mac, lang: "en", restartCoalescing: .zero)
        var queue = ViewObservation.stream(session: session, key: .home).makeAsyncIterator()
        _ = try await queue.next()
        for _ in 1 ... 10 { await session.close(try await session.open("task:a").lease) }
        await session.stop()
        let reads = await mac.reads
        #expect(reads == ["home", "task:a"])
    }

    /// Without the Mac, coming back shows what is held as saved, as opening the app does.
    @Test func comingBackWithTheMacAwayMarksTheScreenAsSavedUntilItAnswers() async throws {
        let (misses, missed) = AsyncStream<Void>.makeStream()
        let saved = SavedScreens(directory: try TestFiles.directory().appending(path: "mac"), lang: "en")
        let session = FeedSession(transport: mac, client: .ios, lang: "en", saved: saved,
                                  retryDelay: { _ in missed.yield(); try await Task.sleep(for: .seconds(600)) },
                                  restartCoalescing: .zero, now: { Date(timeIntervalSince1970: 100) })
        var queue = ViewObservation.stream(session: session, key: .home).makeAsyncIterator()
        _ = try await queue.next()
        await session.close(try await session.open("task:a").lease)
        await mac.goAway()
        await session.reconnect()
        for await _ in misses { break }

        let back = try await session.open("task:a")
        #expect(back.document?.savedAt == Date(timeIntervalSince1970: 100))
        await session.stop()
        await saved.finish()
    }

    // spec: phone-connection/launch/what-is-saved-stays-on-the-phone-and-protected
    @Test func whatIsSavedIsProtectedOutOfBackupsAndWithoutTheAttachment() async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let written = Mutex<[(file: String, options: Data.WritingOptions)]>([])
        let saved = SavedScreens(directory: directory, lang: "en") { data, file, options in
            written.withLock { $0.append((file.lastPathComponent, options)) }
            try data.write(to: file, options: options)
        }
        let session = FeedSession(transport: mac, client: .ios, lang: "en", saved: saved, asksOfferFirst: true)
        let card = try #require(try await OpenApp(session: session, saved: saved).screen("card:with-attachment"))
        let attachment = try #require(card.sections.flatMap(\.items).lazy.compactMap { item -> AlondraContract.Attachment? in
            if case .card(let card) = item { card.attachments.first } else { nil }
        }.first)
        #expect(try await session.fetchAttachment(attachment) == KeepingMac.attachmentBytes)
        await session.stop()
        await saved.finish()

        let files = try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
        #expect(files.count == 2, "the card and the index")
        for file in files {
            #expect(try Data(contentsOf: file).range(of: KeepingMac.attachmentBytes) == nil)
        }
        let all = written.withLock { $0 }
        #expect(Set(all.map(\.file)) == Set(files.map(\.lastPathComponent)))
        #expect(all.allSatisfy { $0.options.contains(.completeFileProtectionUntilFirstUserAuthentication) })
        #expect(try directory.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
    }

    enum Unreadable: CaseIterable, Sendable { case anotherForm, brokenIndex, brokenScreen, anotherLanguage }

    // spec: phone-connection/launch/saved-screens-this-version-cannot-read-are-as-if-there-were-none
    @Test(arguments: Unreadable.allCases)
    func whatCannotBeReadIsAskedToTheMacWithoutAnError(_ why: Unreadable) async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let first = app(on: directory)
        _ = try await first.screen("home")
        await first.close()
        let index = directory.appending(path: "index.json")
        switch why {
        case .anotherForm:
            var form = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: index)) as? [String: Any])
            form["form"] = SavedScreens.form + 1
            try JSONSerialization.data(withJSONObject: form).write(to: index)
        case .brokenIndex: try Data("not json".utf8).write(to: index)
        case .brokenScreen:
            for file in try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) where file.lastPathComponent != "index.json" {
                try Data("{}".utf8).write(to: file)
            }
        case .anotherLanguage: break
        }
        await mac.forgetReads()

        let again = app(on: directory, lang: why == .anotherLanguage ? "es" : "en")
        let home = try #require(try await again.screen("home"))
        #expect(home.savedAt == nil)
        #expect(home.title == "home v1")
        #expect(await mac.reads == ["home"])
        await again.close()
    }

    @Test func aScreenTheMacNoLongerHasIsNotShownAgain() async throws {
        let directory = try TestFiles.directory().appending(path: "mac")
        let first = app(on: directory)
        _ = try await first.screen("card:gone")
        await mac.drop("card:gone")
        _ = try? await first.session.load("card:gone")
        await first.close()

        await mac.goAway()
        let again = app(on: directory)
        await #expect(throws: URLError.self) { try await again.screen("card:gone") }
        await again.close()
    }

    // spec: phone-connection/launch/the-50-last-cards-and-tasks-are-kept
    @Test func aCardThatCameInsideTheQueueIsKeptOnceOpened() async throws {
        let directory = try TestFiles.directory()
        let first = app(on: directory)
        await mac.put(["card:front", "card:unopened"], in: "home")
        let queue = try await first.session.open("home")
        _ = try await first.screen("card:front")
        #expect(await mac.reads == ["home"], "the card came with the queue")
        await first.session.close(queue.lease)
        await first.close()

        await mac.put([], in: "home", version: "v2")
        let next = app(on: directory)
        _ = try await next.session.load("home", known: nil)
        let moved = try await next.session.open("home")
        #expect(moved.document?.firstCards.isEmpty == true)
        await next.session.close(moved.lease)
        await next.close()

        await mac.goAway()
        let offline = app(on: directory)
        #expect(try await offline.screen("card:front")?.savedAt == Date(timeIntervalSince1970: 100))
        await #expect(throws: URLError.self) { try await offline.screen("card:unopened") }
        await offline.close()
    }

    /// The Mac answers the poll naming one view as changed and then never manages to send it.
    @Test func aScreenThatCannotBeReadDoesNotKeepTheOthersMarkedAsSaved() async throws {
        let directory = try TestFiles.directory()
        let first = app(on: directory)
        _ = try await first.screen("home")
        _ = try await first.screen("card:broken")
        await first.close()

        await mac.breakDown("card:broken")
        let next = app(on: directory, at: Date(timeIntervalSince1970: 200))
        let events = await next.session.events()
        let card = try await next.session.open("card:broken")
        let home = try await next.session.open("home")
        #expect(home.document?.savedAt != nil)
        var confirmed: [String: String]?
        for await event in events {
            if case .current(let confirmation) = event { confirmed = confirmation.versions; break }
        }
        #expect(confirmed == ["home": "v1"])
        #expect(await next.session.heldDocument("home")?.savedAt == nil)
        #expect(await next.session.heldDocument("card:broken")?.savedAt != nil)
        await next.session.close(card.lease)
        await next.session.close(home.lease)
        await next.close()
    }

    @Test func aFolderThatCannotBeDeletedDoesNotKeepTheOthers() throws {
        let root = try TestFiles.directory()
        let names = (0 ..< 12).map { "mac-\($0)" }
        for name in names {
            let folder = root.appending(path: name)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data("{}".utf8).write(to: folder.appending(path: "index.json"))
        }
        let listed = try FileManager.default.contentsOfDirectory(atPath: root.path)
        let locked = try #require(listed.first), kept = try #require(listed.last)
        func allow(_ permissions: Int) throws {
            try FileManager.default.setAttributes([.posixPermissions: permissions], ofItemAtPath: root.appending(path: locked).path)
        }
        try allow(0o500)
        defer { try? allow(0o700) }

        #expect(throws: (any Error).self) { try SavedScreens.keepOnly([kept], in: root) }
        #expect(try Set(FileManager.default.contentsOfDirectory(atPath: root.path)) == [locked, kept])
    }
}

private struct OpenApp {
    let session: FeedSession
    let saved: SavedScreens

    func screen(_ key: String) async throws -> ViewDocument? {
        let opened = try await session.open(key)
        await session.close(opened.lease)
        return opened.document
    }

    /// What was asked to be saved is on disk, as when the connection ends.
    func close() async {
        await session.stop()
        await saved.finish()
    }
}

/// A Mac with every view anyone asks for, at version 1.
private actor KeepingMac: ViewTransport {
    static let attachmentBytes = Data("the bytes of the attachment".utf8)

    private(set) var reads: [String] = []
    /// The reads answered with the content, and not with that it had not changed.
    private(set) var sent: [String] = []
    private var away = false
    private var dropped: Set<String> = []
    private var broken: Set<String> = []
    private var inside: [String: [String]] = [:]
    private var versions: [String: String] = [:]

    func breakDown(_ key: String) { broken.insert(key) }
    func put(_ cards: [String], in key: String, version: String = "v1") {
        inside[key] = cards
        versions[key] = version
    }

    func goAway() { away = true }
    func drop(_ key: String) { dropped.insert(key) }
    func forgetReads() { reads = [] }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        if away { throw URLError(.notConnectedToInternet) }
        reads.append(key)
        if dropped.contains(key) { throw FeedError.missingView }
        if broken.contains(key) { throw URLError(.cannotParseResponse) }
        if known == versions[key] ?? "v1" { return .unchanged(cursor: "c") }
        sent.append(key)
        if key == "card:with-attachment" { return .document(try Self.cardWithAttachment(key: key)) }
        let cards = (inside[key] ?? []).map { Self.view($0, version: "v1") }.joined(separator: ",")
        return try ContractCodec.decode(ViewFetch.self, from: Data(Self.view(key, version: versions[key] ?? "v1", cards: cards).utf8))
    }

    private static func view(_ key: String, version: String, cards: String = "") -> String {
        """
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"ios","version":"\(version)","cursor":"c","data_epoch":"e",
        "title":"\(key) \(version)",\(status),"sections":[],"first_cards":[\(cards)]}
        """
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        if away { throw URLError(.notConnectedToInternet) }
        if wait > 0 {
            for await _ in AsyncStream<Void>(unfolding: { try? await Task.sleep(for: .seconds(600)); return nil }) {}
            try Task.checkCancellation()
        }
        let stale = views.map(\.key).filter(broken.contains).map { "\"\($0)\"" }.joined(separator: ",")
        return try ContractCodec.decode(ViewFeed.self, from: Data("""
        {"protocol":1,"cursor":"c","data_epoch":"e",\(Self.status),"stale":[\(stale)],"reset":false,"superseded":false}
        """.utf8))
    }

    func fetchAttachment(_ attachment: AlondraContract.Attachment) async throws -> Data { Self.attachmentBytes }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse { throw FeedError.unknownCommand }

    private static let status = """
    "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}}
    """

    private static func cardWithAttachment(key: String) throws -> ViewDocument {
        let environment = ProcessInfo.processInfo.environment
        let file = URL(fileURLWithPath: environment["TEST_SRCDIR"]!).appending(path: environment["TEST_WORKSPACE"] ?? "_main")
            .appending(path: "fixtures/views/cards/card-pr-captures.json")
        var object = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as! [String: Any]
        object["key"] = key
        object["data_epoch"] = "e"
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: object))
    }
}
