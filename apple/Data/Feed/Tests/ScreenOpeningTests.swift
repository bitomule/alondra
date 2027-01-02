import AlondraContract
import AlondraTestSupport
import AlondraTransport
@testable import AlondraFeed
import Foundation
import Synchronization
import Testing

@Suite(.temporaryFiles)
struct ScreenOpeningTests {
    private let time = ManualTime()
    private let opened = Opened()
    private let card = ViewKey.card("i-secret")
    private var openings: ScreenOpenings { openings(of: nil) }

    private func openings(of app: AppOpening?) -> ScreenOpenings {
        ScreenOpenings(now: time.now, app: app) { [opened] in opened.append($0) }
    }

    private func session(_ openings: ScreenOpenings, offering capabilities: [String] = []) -> FeedSession {
        let operations = MonitoredOperations(TimedMac(time: time, capabilities: capabilities),
                                             monitor: ConnectionMonitor { _ in .macNotAnswering }, route: { .irohRelay })
        let api = AlondraAPIClient(serviceURL: URL(string: "https://mac.example.com")!, deviceID: "phone-1", operations: operations)
        return FeedSession(transport: api, client: .ios, lang: "en", openings: openings)
    }

    // spec: phone-connection/measurements/a-screen-that-opens-leaves-the-time-of-each-part
    @Test func aScreenAskedToTheMacLeavesTheTimeOfEachPart() async throws {
        let openings = openings
        let session = session(openings)
        openings.tapped(card)
        time.pass(.milliseconds(5))
        _ = try await session.open(card.rawValue)
        time.pass(.milliseconds(7))
        openings.drawn(card)
        openings.drawn(card)
        await session.stop()

        let only = try #require(opened.all.first)
        #expect(opened.all.count == 1)
        #expect(only.duration == .milliseconds(5 + 280 + 7))
        #expect(only.source == .mac)
        #expect(only.route == .irohRelay)
        #expect(only.parts == [.findMac: .milliseconds(10), .dial: .milliseconds(20), .hello: .milliseconds(30),
                               .firstByte: .milliseconds(40), .download: .milliseconds(80), .open: .milliseconds(100),
                               .decode: .zero, .draw: .milliseconds(7)])
    }

    // spec: phone-connection/measurements/a-screen-that-opens-leaves-the-time-of-each-part
    @Test func aScreenWithSavedContentLeavesItsReadAndItsDrawingEvenIfTheMacAnswersMeanwhile() async throws {
        let openings = openings
        let session = session(openings)
        openings.tapped(card)
        time.pass(.milliseconds(2))
        let start = openings.now()
        time.pass(.milliseconds(9))
        openings.readSaved(card, since: start)
        _ = try await session.open(card.rawValue)
        time.pass(.milliseconds(4))
        openings.drawn(card)
        await session.stop()

        #expect(opened.all == [ScreenObservation(screen: "card", source: .saved, route: nil, duration: .milliseconds(2 + 9 + 280 + 4),
                                                 parts: [.savedRead: .milliseconds(9), .draw: .milliseconds(280 + 4)])])
    }

    // spec: phone-connection/measurements/a-screen-that-opens-leaves-the-time-of-each-part
    @Test func theMeasurementOfAScreenHoldsNoTextOfItAndNoNameOfTheMac() async throws {
        let openings = openings
        let session = session(openings)
        openings.tapped(card)
        _ = try await session.open(card.rawValue)
        openings.drawn(card)
        await session.stop()
        let file = try TestFiles.directory().appending(path: "connection-measurements.jsonl")
        let measurement = ConnectionMeasurement(try #require(opened.all.first), at: Date(timeIntervalSince1970: 1_760_000_000),
            mac: ConnectionMeasurement.macReference("Ana's MacBook"), network: .init(interface: "cellular", radio: "NR"))
        await ConnectionMeasurements(file: file, writesLog: false).record(measurement)

        let line = try String(contentsOf: file, encoding: .utf8)
        let object = try #require(try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        #expect(Set(object.keys) == ["at", "mac", "operation", "method", "kind", "route", "ms", "network", "radio", "outcome",
                                     "screen", "source", "parts"])
        #expect(object["screen"] as? String == "card")
        #expect(object["ms"] as? Int == 280)
        #expect((object["parts"] as? [String: Int])?["first_byte"] == 40)
        for secret in ["secret", "Ana", "MacBook"] { #expect(!line.contains(secret)) }
        #expect(await ConnectionMeasurements(file: file, writesLog: false).all() == [measurement])
    }

    @Test func aViewTheAppAlreadyHeldIsNotSaidToComeFromTheMac() async throws {
        let openings = openings
        let session = session(openings)
        _ = try await session.open(card.rawValue)
        openings.tapped(card)
        var documents = ViewObservation.stream(session: session, key: card).makeAsyncIterator()
        _ = try await documents.next()
        time.pass(.milliseconds(3))
        openings.drawn(card)
        await session.stop()

        #expect(opened.all == [ScreenObservation(screen: "card", source: .memory, route: nil, duration: .milliseconds(3),
                                                 parts: [.draw: .milliseconds(3)])])
    }

    @Test func aReadUnderWayBeforeTheTapCountsOnlyFromTheTap() throws {
        let openings = openings
        let trace = RequestTrace(now: time.now)
        let start = time.now()
        time.pass(.milliseconds(40))
        trace.add(.dial, from: start, to: time.now())
        let sent = time.now()
        time.pass(.milliseconds(10))
        openings.tapped(card)
        time.pass(.milliseconds(25))
        trace.add(.firstByte, from: sent, to: time.now())
        openings.read(card.rawValue, trace, brought: true, current: true, redraws: true)
        openings.drawn(card)

        #expect(try #require(opened.all.first).parts == [.firstByte: .milliseconds(25), .draw: .zero])
    }

    @Test func theAnswerThatOnlyTaughtWhatTheMacOffersIsNotTheContent() async throws {
        let openings = openings
        let session = session(openings, offering: ["model_selection"])
        openings.tapped(card)
        _ = try await session.open(card.rawValue)
        openings.drawn(card)
        await session.stop()

        let only = try #require(opened.all.first)
        #expect(only.duration == .milliseconds(280 * 2))
        #expect(only.parts[.firstByte] == .milliseconds(40 * 2))
        #expect(only.parts[.draw] == .zero)
    }

    @Test func aScreenLeftBeforeItsContentArrivedLeavesNothing() {
        let openings = openings
        openings.tapped(card)
        openings.tapped(.tasks)
        openings.drawn(card)
        #expect(opened.all.isEmpty)
    }

    @Test func aSecondReadTheScreenWaitsForIsNotCountedAsDrawing() async throws {
        let openings = openings
        let session = session(openings)
        openings.tapped(card)
        _ = try await session.open(card.rawValue)
        _ = try await session.load(card.rawValue)
        time.pass(.milliseconds(7))
        openings.drawn(card)
        await session.stop()

        let only = try #require(opened.all.first)
        #expect(only.duration == .milliseconds(280 * 2 + 7))
        #expect(only.parts[.firstByte] == .milliseconds(40 * 2))
        #expect(only.parts[.draw] == .milliseconds(7))
    }

    @Test func aScreenThePersonStoppedLookingAtBeforeItsContentLeavesNothing() {
        let openings = openings
        openings.tapped(card)
        openings.left()
        time.pass(.seconds(600))
        openings.drawn(card)
        #expect(opened.all.isEmpty)
    }

    // spec: phone-connection/measurements/opening-the-app-leaves-the-time-until-the-mac-s-first-screen
    @Test func openingTheAppLeavesTheTimeUntilWhatTheMacSentIsDrawnAndNotWhatWasSaved() async throws {
        let app = AppOpening(now: time.now)
        let openings = openings(of: app)
        let session = session(openings)
        app.opened()
        let start = time.now()
        time.pass(.milliseconds(6))
        app.readPairings(since: start)
        let dialed = time.now()
        time.pass(.milliseconds(5))
        openings.connecting([RequestTrace.Span(part: .dial, start: dialed, end: time.now())])
        openings.tapped(card)
        openings.readSaved(card, since: time.now())
        openings.drawn(card)
        _ = try await session.open(card.rawValue)
        time.pass(.milliseconds(7))
        openings.drawn(card)
        openings.drawn(card)
        await session.stop()

        #expect(opened.all.map(\.source) == [.saved, .mac])
        #expect(opened.all.last == ScreenObservation(start: .app, screen: "card", source: .mac, route: .irohRelay,
            duration: .milliseconds(6 + 5 + 280 + 7),
            parts: [.pairings: .milliseconds(6), .dial: .milliseconds(5), .firstByte: .milliseconds(40), .download: .milliseconds(80),
                    .open: .milliseconds(100), .decode: .zero, .draw: .milliseconds(7)]))
    }

    // spec: phone-connection/measurements/opening-the-app-leaves-the-time-until-the-mac-s-first-screen
    @Test func comingBackToAScreenThatDidNotChangeEndsWhenTheMacSaysSo() async throws {
        let app = AppOpening(now: time.now)
        let openings = openings(of: app)
        let session = session(openings)
        openings.tapped(card)
        _ = try await session.open(card.rawValue)
        openings.drawn(card)
        openings.appLeft()
        time.pass(.seconds(600))

        app.opened()
        _ = try await session.load(card.rawValue)
        _ = try await session.load(card.rawValue)
        await session.stop()

        let back = opened.all.filter { $0.start == .app }
        #expect(back.map(\.duration) == [.milliseconds(280)])
        #expect(back.first?.parts[.draw] == nil)
    }

    @Test func anAppThatLeftBeforeTheMacAnsweredLeavesNoOpening() async throws {
        let app = AppOpening(now: time.now)
        let openings = openings(of: app)
        let session = session(openings)
        app.opened()
        openings.tapped(card)
        app.left()
        _ = try await session.open(card.rawValue)
        openings.drawn(card)
        await session.stop()
        #expect(opened.all.allSatisfy { $0.start == .tap })
    }

    // spec: phone-connection/measurements/the-measurements-shared-before-are-still-read
    @Test func aFileFromBeforeThePartsKeepsItsRequestsAndTheirTotalTime() async throws {
        let file = try TestFiles.directory().appending(path: "connection-measurements.jsonl")
        let lines = [80, 120, 400].map {
            #"{"at":"2026-10-15T10:00:00Z","kind":"views","mac":"a1b2c3","method":"GET","ms":\#($0),"network":"cellular","operation":"perform","outcome":"ok","radio":"NR","route":"irohRelay","screen":"home"}"#
        }
        try Data(lines.joined(separator: "\n").appending("\n").utf8).write(to: file)
        let store = ConnectionMeasurements(file: file, writesLog: false)
        let opened = ScreenObservation(screen: "home", source: .memory, route: nil, duration: .milliseconds(3), parts: [:])
        await store.record(ConnectionMeasurement(opened, at: Date(timeIntervalSince1970: 1_760_000_000), mac: "a1b2c3",
                                                 network: .init(interface: "cellular", radio: "NR")))

        #expect(await store.all().prefix(3).map(\.ms) == [80, 120, 400])
        #expect(await store.all().prefix(3).allSatisfy { $0.parts == nil && $0.source == nil })
        #expect(await store.summary() == [ConnectionMeasurementSummary(route: .irohRelay, network: "cellular", count: 3,
                                                                       failures: 0, medianMs: 120, p90Ms: 400)])
    }
}

private final class ManualTime: Sendable {
    private let instant = Mutex(ContinuousClock.now)
    var now: @Sendable () -> ContinuousClock.Instant { { self.instant.withLock { $0 } } }
    func pass(_ duration: Duration) { instant.withLock { $0 = $0.advanced(by: duration) } }
}

private final class Opened: Sendable {
    private let items = Mutex<[ScreenObservation]>([])
    var all: [ScreenObservation] { items.withLock { $0 } }
    func append(_ observation: ScreenObservation) { items.withLock { $0.append(observation) } }
}

/// Answers every view after spending a known time, 280 ms in all, on each part the transport reports.
private struct TimedMac: OperationAPI {
    let time: ManualTime
    let capabilities: [String]

    func perform(_ request: APIRequest) async throws -> APIResponse {
        guard request.path.hasPrefix("/views/") else { throw CancellationError() }
        let spent: [(ScreenPart, Int)] = [(.findMac, 10), (.dial, 20), (.hello, 30), (.firstByte, 40), (.download, 80), (.open, 100)]
        for (part, milliseconds) in spent {
            let start = time.now()
            time.pass(.milliseconds(milliseconds))
            RequestTrace.current?.add(part, from: start, to: time.now())
        }
        let names = capabilities.map { "\"\($0)\"" }.joined(separator: ",")
        return .completed(status: 200, body: Data("""
        {"protocol":1,"view":"card","key":"card:i-secret","client":"ios","version":"v1","title":"A secret title",
        "cursor":"c1","data_epoch":"epoch","status":{"version":"s","summary":"Ready","badge":0,
        "counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},"sections":[],
        "service":{"version":"test","views_protocol":{"min":1,"max":1},"capabilities":[\(names)]}}
        """.utf8))
    }
}
