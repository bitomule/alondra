import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

@MainActor
final class DeskTests: XCTestCase {
    private let book = Crease(frame: CGRect(x: 455.5, y: 0, width: 40, height: 616))
    private let laptop = Crease(frame: CGRect(x: 0, y: 455.5, width: 669, height: 40))

    // spec: iphone-duo/the-room-of-the-window-and-the-crease-choose-the-arrangement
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

    // spec: iphone-duo/changing-how-the-phone-is-held-loses-nothing
    // spec: iphone-duo/changing-how-the-phone-is-held-loses-nothing/a-half-written-reply-follows-its-card-through-every-arrangement
    func testWhatIsOpenStaysOpenWithItsReplyThroughEveryPosture() async throws {
        let store = await makeStore(queue: [Fixtures.questionID, Fixtures.deliveryID])
        await store.send(.arranged(.columns))
        await store.send(.deskOpened(.card(Fixtures.deliveryID)))
        let id = try XCTUnwrap(store.state.inboxPath.ids.last)
        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.replyChanged("Half a reply")))))

        for posture in [DeskArrangement.book, .laptop, .columns] {
            await store.send(.arranged(posture))
            XCTAssertEqual(store.state.inboxPath.ids.last, id, "\(posture)")
            guard case .cardDetail(let card)? = store.state.inboxPath.last else { return XCTFail("the card is open: \(posture)") }
            XCTAssertEqual(card.reply, "Half a reply", "\(posture)")
        }
        await store.send(.arranged(.stack))
        XCTAssertTrue(store.state.inboxPath.isEmpty)
        XCTAssertEqual(store.state.triage.currentID, Fixtures.deliveryID)
        XCTAssertEqual(store.state.triage.cards[id: Fixtures.deliveryID]?.reply, "Half a reply")

        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.deliveryID))
        guard case .cardDetail(let card)? = store.state.inboxPath.last else { return XCTFail("the card is open") }
        XCTAssertEqual(card.reply, "Half a reply")
    }

    // spec: iphone-duo/something-is-always-open-beside-the-list/the-next-card-opens-after-an-answer
    func testAnsweringACardOpensTheNextOne() async throws {
        let store = await makeStore(queue: [Fixtures.questionID, Fixtures.deliveryID])
        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.questionID))

        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.deliveryID], version: "answered")))))
        let id = try XCTUnwrap(store.state.inboxPath.ids.last)
        await store.send(.inboxPath(.popFrom(id: id)))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.deliveryID))
    }

    // spec: iphone-duo/something-is-always-open-beside-the-list/the-next-card-opens-after-an-answer-given-once-the-phone-is-folded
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

    // spec: iphone-duo/something-is-always-open-beside-the-list/a-task-opened-from-the-list-takes-the-place-of-the-card
    // spec: iphone-duo/changing-how-the-phone-is-held-loses-nothing/a-task-stays-open-when-the-phone-is-closed
    func testATaskTakesThePlaceOfTheCardAndAPhoneThatClosesKeepsItOpen() async {
        let store = await makeStore(queue: [Fixtures.questionID])
        await store.send(.arranged(.columns))
        await store.send(.deskOpened(ViewKey(rawValue: "task:t-1")))
        XCTAssertEqual(store.state.deskSelection, ViewKey(rawValue: "task:t-1"))
        XCTAssertEqual(store.state.arrangement, .columns)
        XCTAssertTrue(store.state.triage.listsQueue)

        await store.send(.arranged(.stack))
        XCTAssertEqual(store.state.tab, .tasks)
        XCTAssertEqual(store.state.tasksPath.map(\.key), [ViewKey(rawValue: "task:t-1")])
    }

    // spec: iphone-duo/something-is-always-open-beside-the-list/with-no-card-waiting-the-task-in-progress-is-open
    // spec: iphone-duo/something-is-always-open-beside-the-list/a-card-that-arrives-takes-the-place-of-that-task
    func testWithNoCardWaitingTheTaskInProgressIsOpenUntilACardArrives() async throws {
        let store = await makeStore(queue: [])
        await store.send(.tasks(.screen(.loaded(try Samples.document("tasks-populated")))))
        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, ViewKey(rawValue: "task:t-4"))

        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.questionID], version: "arrived")))))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.questionID))
    }

    // spec: iphone-duo/something-is-always-open-beside-the-list/with-no-cards-and-no-tasks-a-new-request-is-open
    func testWithNoCardsAndNoTasksANewRequestIsOpen() async throws {
        let store = await makeStore(queue: [])
        await store.send(.arranged(.columns))
        XCTAssertFalse(store.state.deskOffersNewRequest, "the tasks are still on their way")
        await store.send(.tasks(.screen(.loaded(try Samples.document("tasks-empty")))))
        XCTAssertTrue(store.state.deskOffersNewRequest)
    }

    // spec: iphone-duo/something-is-always-open-beside-the-list/the-card-in-front-is-open
    func testTheCardInFrontOpensWhenTheWindowGetsRoomForTheList() async {
        let store = await makeStore(queue: [Fixtures.questionID, Fixtures.deliveryID])
        await store.send(.arranged(.stack))
        XCTAssertNil(store.state.deskSelection)
        await store.send(.arranged(.columns))
        XCTAssertEqual(store.state.deskSelection, .card(Fixtures.questionID))
        XCTAssertNotNil(store.state.openScreen)
    }

    // spec: iphone-duo/something-is-always-open-beside-the-list
    func testNoArrangementWithTheListLeavesTheOtherSideEmpty() async throws {
        for arrangement in [DeskArrangement.columns, .book, .laptop] {
            for (queue, tasks) in [([Fixtures.questionID], "tasks-populated"), ([Fixtures.questionID], "tasks-empty"),
                                   ([], "tasks-populated"), ([], "tasks-empty")] {
                for tab in [AppFeature.State.Tab.inbox, .tasks, .newRequest] {
                    let store = await makeStore(queue: queue)
                    await store.send(.tasks(.screen(.loaded(try Samples.document(tasks)))))
                    await store.send(.tabSelected(tab))
                    await store.send(.arranged(arrangement))
                    XCTAssertTrue(store.state.openScreen != nil || store.state.deskOffersNewRequest,
                                  "\(arrangement), \(queue), \(tasks), \(tab)")
                }
            }
        }
    }

    // spec: iphone-duo/two-windows
    // spec: iphone-duo/two-windows/writing-in-one-window-leaves-the-other-as-it-was
    func testWritingInOneWindowLeavesTheOtherAsItWas() async throws {
        let first = await makeStore(queue: [Fixtures.questionID]), second = await makeStore(queue: [Fixtures.questionID])
        for window in [first, second] { await window.send(.arranged(.columns)) }
        let id = try XCTUnwrap(first.state.inboxPath.ids.last)
        await first.send(.inboxPath(.element(id: id, action: .cardDetail(.replyChanged("Half a reply")))))

        XCTAssertEqual(openReply(first), "Half a reply")
        XCTAssertEqual(openReply(second), "")
        for window in [first, second] { await window.send(.arranged(.stack)) }
        XCTAssertEqual(first.state.triage.cards[id: Fixtures.questionID]?.reply, "Half a reply")
        XCTAssertEqual(second.state.triage.cards[id: Fixtures.questionID]?.reply, "")
    }

    private func openReply(_ store: TestStoreOf<AppFeature>) -> String? {
        guard case .cardDetail(let card)? = store.state.inboxPath.last else { return nil }
        return card.reply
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
