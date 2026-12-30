import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

@MainActor
final class DeskTests: XCTestCase {
    private let book = Crease(frame: CGRect(x: 455.5, y: 0, width: 40, height: 616))
    private let laptop = Crease(frame: CGRect(x: 0, y: 455.5, width: 669, height: 40))

    func testTheRoomAndTheCreaseChooseTheArrangement() {
        let cases: [(CGSize, Crease?, DeskArrangement)] = [
            (CGSize(width: 466, height: 678), nil, .stack),
            (CGSize(width: 440, height: 956), nil, .stack),
            (CGSize(width: 956, height: 440), nil, .stack),
            (CGSize(width: 475, height: 669), nil, .stack),
            (CGSize(width: 951, height: 649), nil, .columns),
            (CGSize(width: 669, height: 951), nil, .columns),
            (CGSize(width: 951, height: 649), book, .book),
            (CGSize(width: 669, height: 951), laptop, .laptop),
            (CGSize(width: 951, height: 649), Crease(frame: CGRect(x: 951, y: 0, width: 40, height: 649)), .columns),
        ]
        for (room, crease, expected) in cases {
            XCTAssertEqual(DeskArrangement.fitting(room, crease: crease), expected, "\(room), \(String(describing: crease))")
        }
    }

    func testWhatIsOpenStaysOpenWithItsReplyThroughEveryPosture() async throws {
        let store = await makeStore(queue: [Fixtures.questionID, Fixtures.deliveryID])
        await store.send(.arranged(.columns))
        await store.send(.deskOpened(.card(Fixtures.deliveryID)))
        let id = try XCTUnwrap(store.state.inboxPath.ids.last)
        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.replyChanged("Half a rep")))))

        for posture in [DeskArrangement.book, .laptop, .columns] {
            await store.send(.arranged(posture))
            XCTAssertEqual(store.state.inboxPath.ids.last, id, "\(posture)")
        }
        await store.send(.arranged(.stack))
        XCTAssertTrue(store.state.inboxPath.isEmpty)
        XCTAssertEqual(store.state.triage.currentID, Fixtures.deliveryID)
        XCTAssertEqual(store.state.triage.cards[id: Fixtures.deliveryID]?.reply, "Half a rep")

        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.deliveryID))
        guard case .cardDetail(let card)? = store.state.inboxPath.last else { return XCTFail("the card is open") }
        XCTAssertEqual(card.reply, "Half a rep")
    }

    func testAnsweringACardOpensTheNextOne() async throws {
        let store = await makeStore(queue: [Fixtures.questionID, Fixtures.deliveryID])
        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.questionID))

        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.deliveryID], version: "answered")))))
        let id = try XCTUnwrap(store.state.inboxPath.ids.last)
        await store.send(.inboxPath(.popFrom(id: id)))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.deliveryID))
    }

    func testACardAnsweredAfterTheViewThatLoadedTheQueueIsGoneStillOpensTheNextOne() async throws {
        let store = await makeStore(queue: [])
        store.dependencies.viewsClient.perform = { _ in try await Task.never() }
        await store.send(.arranged(.columns))
        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.questionID, Fixtures.deliveryID], version: "arrived")))))
        let drawnByAViewThatGoes = await store.send(.tasks(.screen(.loaded(try Samples.document("tasks-populated")))))
        await drawnByAViewThatGoes.cancel()
        await store.send(.arranged(.laptop))

        let id = try XCTUnwrap(store.state.inboxPath.ids.last)
        let request = ActionRequest(commandId: "c", dataEpoch: try XCTUnwrap(store.state.triage.screen.document).dataEpoch, client: .ios,
                                    lang: "en", actionId: "accept:\(Fixtures.questionID)@1", input: ActionInput(text: "Ship it"))
        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.actions(.sent(request))))))
        await store.receive(\.triage.handedOff)
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.deliveryID))
        XCTAssertFalse(store.state.triage.orderedIDs.contains(Fixtures.questionID))
        await store.skipInFlightEffects()
    }

    func testATaskTakesThePlaceOfTheCardAndAPhoneThatClosesKeepsItOpen() async {
        let store = await makeStore(queue: [Fixtures.questionID])
        await store.send(.arranged(.columns))
        await store.send(.deskOpened(ViewKey(rawValue: "task:t-1")))
        XCTAssertEqual(store.state.deskSelection, ViewKey(rawValue: "task:t-1"))

        await store.send(.arranged(.stack))
        XCTAssertEqual(store.state.tab, .tasks)
        XCTAssertEqual(store.state.tasksPath.map(\.key), [ViewKey(rawValue: "task:t-1")])
    }

    func testWithNoCardWaitingTheTaskInProgressIsOpenUntilACardArrives() async throws {
        let store = await makeStore(queue: [])
        await store.send(.tasks(.screen(.loaded(try Samples.document("tasks-populated")))))
        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, ViewKey(rawValue: "task:t-4"))

        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.questionID], version: "arrived")))))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.questionID))
    }

    func testWithNoCardsAndNoTasksNothingIsLeftToLoadSoANewRequestShows() async throws {
        let store = await makeStore(queue: [])
        await store.send(.arranged(.columns))
        XCTAssertTrue(store.state.deskIsLoading)
        await store.send(.tasks(.screen(.loaded(try Samples.document("tasks-empty")))))
        XCTAssertFalse(store.state.deskIsLoading)
        XCTAssertNil(store.state.openScreen)
    }

    func testAPhoneWithoutRoomOpensNothingByItself() async {
        let store = await makeStore(queue: [Fixtures.questionID])
        await store.send(.arranged(.stack))
        XCTAssertTrue(store.state.inboxPath.isEmpty)
        XCTAssertFalse(store.state.triage.listsQueue)
    }

    private func makeStore(queue: [String]) async -> TestStoreOf<AppFeature> {
        let store = TestStore(initialState: AppFeature.State()) {
            AppFeature()
        } withDependencies: {
            $0.continuousClock = TestClock()
            $0.viewsClient.load = { _, _ in throw ViewsClientError.missingView }
            $0.viewsClient.openScreen = { _, _ in }
            $0.viewsClient.closeScreen = { _ in }
        }
        store.exhaustivity = .off
        if let home = try? Fixtures.home(queue: queue) { await store.send(.triage(.screen(.loaded(home)))) }
        return store
    }
}
