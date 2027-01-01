import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import Foundation
import XCTest

/// The Mac app draws again only what changed: a screen it comes back to, and the rows unfolded in a
/// list that moves, stay as they were.
@MainActor
final class MacReloadTests: XCTestCase {
    // spec: app-resend/reads/coming-back-to-a-screen-that-stayed-the-same-reads-nothing
    func testSelectingATaskAgainReadsNothingWhileItStaysTheSame() async throws {
        let mac = CountedMac()
        let session = FeedSession(transport: mac, client: .mac, lang: "en", restartCoalescing: .zero)
        let events = await session.events()
        let store = TestStore(initialState: MacPresentationFeature.State()) { MacPresentationFeature() } withDependencies: {
            $0.continuousClock = TestClock()
            $0.viewsClient = .live(session: session, sender: ViewActionSender(transport: mac),
                                   monitor: ConnectionMonitor { _ in .macNotAnswering })
        }
        store.exhaustivity = .off

        for _ in 1 ... 10 {
            for key in ["task:a", "task:b"] {
                await store.send(.select(.viewKey(key)))
                await store.receive(\.viewLoaded)
                XCTAssertEqual(store.state.detailDocument?.key, key)
            }
        }

        let reads = await mac.reads
        XCTAssertEqual(reads.filter { $0 == "task:a" }.count, 1)
        XCTAssertEqual(reads.filter { $0 == "task:b" }.count, 1)
        await session.stop()
        await store.skipInFlightEffects(strict: false)
        withExtendedLifetime(events) {}
    }

    // spec: app-resend/reads/unfolded-ended-work-stays-in-place-while-the-list-changes
    func testUnfoldedRowsStayInPlaceWhileTheListChangesAndAreNotSentAgain() async throws {
        let mac = EndedWork(count: 45)
        let store = try await unfolded(mac)
        let rows = store.state.sectionPages["finished"]?.rows.map(\.id)
        XCTAssertEqual(rows?.count, 40)
        XCTAssertEqual(mac.partsSent, 2)

        for version in ["2", "3"] {
            await store.send(.viewLoaded("tasks", .document(try mac.list(version: version, client: "mac"))))
            XCTAssertEqual(store.state.sectionPages["finished"]?.rows.map(\.id), rows, "the rows stay while the Mac is asked")
            await store.receive(\.sectionLoaded)
            XCTAssertEqual(store.state.sectionPages["finished"]?.rows.map(\.id), rows)
        }

        XCTAssertEqual(mac.partsSent, 2, "the Mac says they are the same instead of sending them")
        await store.skipInFlightEffects(strict: false)
    }

    func testWorkThatEndsMeanwhileMovesTheUnfoldedRowsAllAtOnce() async throws {
        let mac = EndedWork(count: 45)
        let store = try await unfolded(mac)
        let before = try XCTUnwrap(store.state.sectionPages["finished"]?.rows.map(\.id))

        mac.end("r-new")
        await store.send(.viewLoaded("tasks", .document(try mac.list(version: "2", client: "mac"))))
        XCTAssertEqual(store.state.sectionPages["finished"]?.rows.map(\.id), before)
        await store.receive(\.sectionLoaded)

        XCTAssertEqual(store.state.sectionPages["finished"]?.rows.map(\.id), ["r-new"] + before.dropLast())
        await store.skipInFlightEffects(strict: false)
    }

    private func unfolded(_ mac: EndedWork) async throws -> TestStoreOf<MacPresentationFeature> {
        var state = MacPresentationFeature.State()
        let list = try mac.list(version: "1", client: "mac")
        state.selection = .viewKey("tasks")
        state.selectedViewKey = "tasks"
        state.detailDocument = list
        let store = TestStore(initialState: state) { MacPresentationFeature() } withDependencies: {
            $0.continuousClock = TestClock()
            $0.viewsClient.load = { key, known in try mac.answer(key, known: known) }
            $0.viewsClient.openScreen = { _, _ in }
        }
        store.exhaustivity = .off
        await store.send(.sectionToggled(try XCTUnwrap(list.sections.first { $0.id == "finished" })))
        await store.receive(\.sectionLoaded)
        await store.send(.sectionMore("finished"))
        await store.receive(\.sectionLoaded)
        return store
    }
}

/// Serves any view at one version and holds every poll: nothing changes on this Mac.
private actor CountedMac: ViewTransport {
    private(set) var reads: [String] = []

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch {
        reads.append(key)
        return try ContractCodec.decode(ViewFetch.self, from: Data("""
        {"protocol":1,"view":"\(key)","key":"\(key)","client":"mac","version":"v1","cursor":"c","data_epoch":"e",
        "status":{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}},
        "sections":[]}
        """.utf8))
    }

    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        for await _ in AsyncStream<Void>(unfolding: { try? await Task.sleep(for: .seconds(600)); return nil }) {}
        throw CancellationError()
    }

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse { throw FeedError.unknownCommand }
}
