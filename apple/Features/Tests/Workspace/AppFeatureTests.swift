import AlondraContract
import AlondraFeatures
import AlondraFeed
import AlondraLiveActivity
import ComposableArchitecture
import XCTest

final class AppFeatureTests: XCTestCase {
    private let clock = TestClock()

    @MainActor
    private func makeStore(_ state: AppFeature.State = AppFeature.State()) -> TestStoreOf<AppFeature> {
        let store = TestStore(initialState: state) {
            AppFeature()
        } withDependencies: {
            $0.continuousClock = clock
            $0.viewsClient.load = { _, _ in throw ViewsClientError.missingView }
            $0.viewsClient.openScreen = { _, _ in }
            $0.viewsClient.closeScreen = { _ in }
        }
        store.exhaustivity = .off
        return store
    }

    private func key(_ raw: String) -> ViewKey { ViewKey(rawValue: raw) }

    // MARK: Measurements

    // spec: phone-connection/measurements/a-screen-that-opens-leaves-the-time-of-each-part
    @MainActor
    func testEveryWayToOpenAScreenStartsItsMeasurement() async {
        let opened = LockIsolated<[ScreenObservation]>([])
        let openings = ScreenOpenings(record: { observation in opened.withValue { $0.append(observation) } })
        let store = makeStore()
        store.dependencies.screenOpenings = openings
        store.dependencies.viewsClient.observe = { _ in AsyncThrowingStream { _ in } }

        await store.send(.tabSelected(.tasks))
        openings.drawn(.tasks)
        await store.send(.open(.tasks, key("task:t-1")))
        openings.drawn(key("task:t-1"))
        await store.send(.notificationOpened(cardID: "i-7"))
        openings.drawn(.focusedHome("i-7"))
        await store.send(.linkOpened(.tasks))
        openings.drawn(.tasks)
        XCTAssertEqual(opened.value.map(\.screen), ["tasks", "task", "home", "tasks"])

        await store.send(.tabSelected(.tasks))
        openings.drawn(.tasks)
        XCTAssertEqual(opened.value.count, 4, "a tab already on screen does not open")

        await store.send(.open(.tasks, key("task:t-2")))
        openings.drawn(key("task:t-2"))
        await store.send(.tabSelected(.inbox))
        await store.send(.open(.inbox, key("card:i-1")))
        await store.send(.tabSelected(.tasks))
        openings.drawn(key("card:i-1"))
        XCTAssertEqual(opened.value.map(\.screen).suffix(1), ["task"], "a screen left for a tab with another one open is not measured")

        let measured = opened.value.count
        await store.send(.arranged(.columns))
        await store.send(.deskOpened(key("card:i-3")))
        openings.drawn(key("card:i-3"))
        await store.send(.deskOpened(key("task:t-3")))
        openings.drawn(key("task:t-3"))
        await store.send(.deskOpened(key("task:t-3")))
        openings.drawn(key("task:t-3"))
        XCTAssertEqual(opened.value.dropFirst(measured).map(\.screen), ["card", "task"], "a row already open does not open again")
        await store.skipInFlightEffects()
    }

    // MARK: Notifications

    @MainActor
    func testATappedNotificationShowsItsCardAtTheFrontOfWaitingForYou() async {
        var state = AppFeature.State()
        state.tab = .tasks
        let store = makeStore(state)

        await store.send(.notificationOpened(cardID: "card:a98d034b"))
        await store.receive(\.triage.focus, "a98d034b")
        XCTAssertEqual(store.state.tab, .inbox)

        await store.send(.notificationOpened(cardID: "i-7"))
        await store.receive(\.triage.focus, "i-7")
    }

    @MainActor
    func testATappedNotificationClosesWhateverWasOpenOverWaitingForYou() async {
        var state = AppFeature.State()
        state.tab = .tasks
        state.settingsPresented = true
        let store = makeStore(state)
        await store.send(.open(.inbox, key("task:t-1")))

        await store.send(.notificationOpened(cardID: "i-7"))
        XCTAssertEqual(store.state.tab, .inbox)
        XCTAssertFalse(store.state.settingsPresented)
        XCTAssertTrue(store.state.inboxPath.isEmpty)
    }

    // MARK: Links

    @MainActor
    func testTheInboxLinkShowsWaitingForYouFromItsRoot() async {
        var state = AppFeature.State()
        state.tab = .tasks
        state.settingsPresented = true
        let store = makeStore(state)
        await store.send(.open(.inbox, key("task:t-1")))

        await store.send(.linkOpened(.inbox))
        XCTAssertEqual(store.state.tab, .inbox)
        XCTAssertFalse(store.state.settingsPresented)
        XCTAssertTrue(store.state.inboxPath.isEmpty)
    }

    @MainActor
    func testTheTasksLinkShowsTasksFromItsRootAndLeavesWaitingForYouAsItWas() async {
        let store = makeStore()
        await store.send(.open(.inbox, key("task:t-1")))
        await store.send(.open(.tasks, key("task:t-2")))

        await store.send(.linkOpened(.tasks))
        XCTAssertEqual(store.state.tab, .tasks)
        XCTAssertTrue(store.state.tasksPath.isEmpty)
        XCTAssertEqual(store.state.inboxPath.count, 1)
    }

    @MainActor
    func testACardThatIsNoLongerPendingSaysSoInAToast() async {
        let store = makeStore()
        await store.send(.triage(.delegate(.noLongerPending(nil))))
        XCTAssertEqual(store.state.notice?.event, .actionCompleted("That’s no longer pending"))
    }

    @MainActor
    func testACardSettledElsewhereSaysWhatHappenedInTheToast() async {
        let store = makeStore()
        await store.send(.triage(.delegate(.noLongerPending("Ya aceptada"))))
        XCTAssertEqual(store.state.notice?.event, .actionCompleted("Ya aceptada"))
    }

    @MainActor
    func testOpeningFromACardInWaitingForYouPushesItsScreenAsTheOnlyOne() async {
        let store = makeStore()
        await store.send(.open(.inbox, key("task:t-1")))
        await store.send(.triage(.delegate(.open(key("card:i-1")))))
        await store.receive(\.openFromTriage)
        XCTAssertEqual(store.state.inboxPath.map(\.key), [key("card:i-1")])
    }

    @MainActor
    func testACardOpenFromWaitingForYouStaysOpenWhenAnotherArrives() async throws {
        let store = makeStore()
        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.deliveryID])))))
        await store.send(.openFromTriage(key("card:\(Fixtures.deliveryID)")))

        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [Fixtures.questionID, Fixtures.deliveryID], version: "arrived")))))
        XCTAssertEqual(store.state.inboxPath.map(\.key), [key("card:\(Fixtures.deliveryID)")])
        XCTAssertEqual(store.state.triage.currentID, Fixtures.deliveryID)
        XCTAssertEqual(store.state.triage.arrivals, [Fixtures.questionID])
    }

    @MainActor
    func testTheReviewIsTheScreenForACardAndItsLinksOpenOnTheSameTab() async throws {
        let store = makeStore()
        await store.send(.open(.tasks, key("card:i-9")))
        let id = try XCTUnwrap(store.state.tasksPath.ids.first)
        guard case .cardDetail = store.state.tasksPath[id: id] else { return XCTFail("a card opens the card detail") }

        await store.send(.tasksPath(.element(id: id, action: .cardDetail(.delegate(.open(key("task:t-1")))))))
        XCTAssertEqual(store.state.tasksPath.map(\.key), [key("card:i-9"), key("task:t-1")])
        XCTAssertTrue(store.state.inboxPath.isEmpty)
    }

    // MARK: Navigation

    @MainActor
    func testATriageCardReplacesWhateverWasPushedInWaitingForYou() async {
        let store = makeStore()
        await store.send(.open(.inbox, key("task:t-1")))
        await store.send(.open(.inbox, key("card:i-1")))
        XCTAssertEqual(store.state.inboxPath.map(\.key), [key("task:t-1"), key("card:i-1")])

        await store.send(.openFromTriage(key("card:i-9")))
        XCTAssertEqual(store.state.inboxPath.map(\.key), [key("card:i-9")])
    }

    @MainActor
    func testEachTabKeepsItsOwnStack() async {
        let store = makeStore()
        await store.send(.open(.tasks, key("task:t-1")))
        await store.send(.open(.newRequest, key("task:t-2")))

        XCTAssertEqual(store.state.tasksPath.map(\.key), [key("task:t-1")])
        XCTAssertEqual(store.state.newRequestPath.map(\.key), [key("task:t-2")])
        XCTAssertTrue(store.state.inboxPath.isEmpty)
    }

    @MainActor
    func testTheSameScreenIsNotPushedTwiceAndAnUnknownKeyOpensNothing() async {
        let store = makeStore()
        await store.send(.open(.tasks, key("task:t-1")))
        await store.send(.open(.tasks, key("task:t-1")))
        await store.send(.open(.tasks, key("unknown:1")))
        await store.send(.open(.tasks, key("home")))
        XCTAssertEqual(store.state.tasksPath.map(\.key), [key("task:t-1")])
    }

    // MARK: Toast

    @MainActor
    func testACompletedActionShowsAToastThatLeavesAfterTwoPointTwoSeconds() async {
        var state = AppFeature.State()
        state.triage.cards = [TriageCardFeature.State(id: "c-1")]
        let store = makeStore(state)
        await store.send(.triage(.cards(.element(id: "c-1", action: .actions(.delegate(.completed("Answered")))))))
        XCTAssertEqual(store.state.notice?.event, .actionCompleted("Answered"))

        await clock.advance(by: .seconds(2))
        XCTAssertNotNil(store.state.notice)
        await clock.advance(by: .seconds(2.2))
        await store.receive(\.dismissNotice)
        XCTAssertNil(store.state.notice)
    }

    @MainActor
    func testAFailureStaysLongerAndANewerToastReplacesTheOlderOne() async {
        let store = makeStore()
        await store.send(.tasks(.delegate(.failed("Couldn’t send. Try again."))))
        XCTAssertEqual(store.state.notice?.event, .failure("Couldn’t send. Try again."))
        await clock.advance(by: .seconds(3))
        XCTAssertNotNil(store.state.notice)

        await store.send(.newRequest(.delegate(.completed("Done"))))
        XCTAssertEqual(store.state.notice?.event, .actionCompleted("Done"))
        await clock.advance(by: .seconds(2.2))
        await store.receive(\.dismissNotice)
        XCTAssertNil(store.state.notice, "the first toast's timer must not outlive its replacement")
    }

    @MainActor
    func testToastsComeFromScreensPushedOnAnyTab() async throws {
        let delegate = ViewsScreenFeature.Action.action(.delegate(.failed("No")))
        for tab in AppFeature.State.Tab.allCases {
            let store = makeStore()
            await store.send(.open(tab, key("tasks?section=finished&after=20")))
            switch tab {
            case .inbox:
                let id = try XCTUnwrap(store.state.inboxPath.ids.first)
                await store.send(.inboxPath(.element(id: id, action: .legacy(delegate))))
            case .tasks:
                let id = try XCTUnwrap(store.state.tasksPath.ids.first)
                await store.send(.tasksPath(.element(id: id, action: .legacy(delegate))))
            case .newRequest:
                let id = try XCTUnwrap(store.state.newRequestPath.ids.first)
                await store.send(.newRequestPath(.element(id: id, action: .legacy(delegate))))
            }
            XCTAssertEqual(store.state.notice?.event, .failure("No"), "\(tab)")
        }
    }

    @MainActor
    func testToastsComeFromTheRebuiltScreensOnAnyTab() async throws {
        let routes: [(String, DetailRoute.Action)] = [
            ("task:t-1", .taskDetail(.delegate(.failed("No")))),
            ("schedules", .schedules(.delegate(.failed("No")))),
            ("schedule:new", .scheduleEditor(.delegate(.failed("No")))),
            ("pull_request:github.com/o/r#1", .prReview(.delegate(.failed("No")))),
        ]
        for tab in AppFeature.State.Tab.allCases {
            for (screen, action) in routes {
                let store = makeStore()
                await store.send(.open(tab, key(screen)))
                switch tab {
                case .inbox: await store.send(.inboxPath(.element(id: try XCTUnwrap(store.state.inboxPath.ids.first), action: action)))
                case .tasks: await store.send(.tasksPath(.element(id: try XCTUnwrap(store.state.tasksPath.ids.first), action: action)))
                case .newRequest: await store.send(.newRequestPath(.element(id: try XCTUnwrap(store.state.newRequestPath.ids.first), action: action)))
                }
                XCTAssertEqual(store.state.notice?.event, .failure("No"), "\(screen) on \(tab)")
            }
        }
    }

    @MainActor
    func testAScreenAsksForAnotherAndItIsPushedOnItsOwnTab() async throws {
        let store = makeStore()
        await store.send(.tasks(.delegate(.open(key("schedules")))))
        XCTAssertEqual(store.state.tasksPath.map(\.key), [key("schedules")])

        let schedules = try XCTUnwrap(store.state.tasksPath.ids.first)
        await store.send(.tasksPath(.element(id: schedules, action: .schedules(.delegate(.open(key("schedule:new")))))))
        XCTAssertEqual(store.state.tasksPath.map(\.key), [key("schedules"), key("schedule:new")])

        await store.send(.open(.inbox, key("task:t-1")))
        let task = try XCTUnwrap(store.state.inboxPath.ids.first)
        await store.send(.inboxPath(.element(id: task, action: .taskDetail(.delegate(.open(key("card:i-1")))))))
        XCTAssertEqual(store.state.inboxPath.map(\.key), [key("task:t-1"), key("card:i-1")])
        XCTAssertEqual(store.state.tasksPath.count, 2, "the other tabs are not touched")
    }

    @MainActor
    func testAScreenCannotOpenAKeyTheAppDoesNotKnow() async {
        let store = makeStore()
        await store.send(.tasks(.delegate(.open(key("unknown:1")))))
        XCTAssertTrue(store.state.tasksPath.isEmpty)
    }

    @MainActor
    func testTheReviewReportsItsActionsAsToasts() async throws {
        let store = makeStore()
        await store.send(.open(.inbox, key("card:i-9")))
        let id = try XCTUnwrap(store.state.inboxPath.ids.first)
        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.actions(.delegate(.completed("Accepted")))))))
        XCTAssertEqual(store.state.notice?.event, .actionCompleted("Accepted"))
    }

    // MARK: Hand-off

    @MainActor
    func testAnActionSentFromAReviewThatLeftIsDeliveredByTheAppAndARefusalBringsTheCardBackWithItsTextAndWhy() async throws {
        let gate = Gate()
        let cards = ["c-1", "c-2"]
        var state = AppFeature.State()
        state.triage.screen.document = try Fixtures.home(queue: cards)
        state.triage.orderedIDs = cards
        let store = makeStore(state)
        store.dependencies.viewsClient.observe = { _ in AsyncThrowingStream { $0.finish() } }
        let performed = LockIsolated<[ActionRequest]>([])
        store.dependencies.viewsClient.perform = { request in
            performed.withValue { $0.append(request) }
            await gate.wait()
            return try Responses.rejected("This card has changed")
        }
        await store.send(.open(.inbox, key("card:c-1")))
        let id = try XCTUnwrap(store.state.inboxPath.ids.first)
        let request = ActionRequest(commandId: "c", dataEpoch: try XCTUnwrap(store.state.triage.screen.document).dataEpoch, client: .ios, lang: "en",
                                    actionId: "accept:c-1@1", input: ActionInput(text: "Ship it on Friday"))

        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.delegate(.handOff(request))))))
        await store.receive(\.triage.handedOff)
        XCTAssertEqual(store.state.triage.orderedIDs, ["c-2"], "the card leaves Waiting for You at once")

        await gate.open()
        await store.receive(\.handOffAnswered)
        XCTAssertEqual(performed.value, [request])
        await store.receive(\.triage.handOffSettled)
        XCTAssertEqual(store.state.triage.currentID, "c-1", "the refused card is back in front")
        XCTAssertEqual(store.state.triage.cards[id: "c-1"]?.reply, "Ship it on Friday", "with what was written")
        XCTAssertEqual(store.state.triage.cards[id: "c-1"]?.actions.error, "This card has changed")
        XCTAssertEqual(store.state.notice?.event, .failure("This card has changed"))
    }

    @MainActor
    func testAnAnswerFromACardScreenTheMacNoLongerHasStaysOutAndSaysTheCardIsGone() async throws {
        let store = try await answerOnItsScreen(withText: nil)
        await store.receive(\.triage.delegate.answerNotSent, OutcomeStyle.cardGone)
        XCTAssertEqual(store.state.triage.orderedIDs, ["c-2"], "the Mac no longer asks it: it does not come back")
        XCTAssertEqual(store.state.notice?.event, .failure(OutcomeStyle.cardGone))
    }

    // spec: app-resend/delivery/the-text-of-an-answer-to-a-card-that-is-no-longer-open-is-not-lost
    @MainActor
    func testATextFromACardScreenTheMacNoLongerHasWaitsInTheInboxWithoutASecondNotice() async throws {
        let store = try await answerOnItsScreen(withText: "Ship it on Friday")
        await store.receive(\.triage.delegate.textKept, OutcomeStyle.cardGoneWithText)
        XCTAssertEqual(store.state.triage.orderedIDs, ["c-2"], "the Mac no longer asks it: it does not come back")
        XCTAssertEqual(store.state.triage.unsent.items.map(\.text), ["Ship it on Friday"])
        XCTAssertNil(store.state.notice, "the inbox already says it, beside the text")
    }

    @MainActor
    private func answerOnItsScreen(withText text: String?) async throws -> TestStoreOf<AppFeature> {
        let cards = ["c-1", "c-2"]
        var state = AppFeature.State()
        state.triage.screen.document = try Fixtures.home(queue: cards)
        state.triage.orderedIDs = cards
        let store = makeStore(state)
        store.dependencies.viewsClient.observe = { _ in AsyncThrowingStream { $0.finish() } }
        store.dependencies.viewsClient.perform = { _ in try Responses.noLongerAvailable() }
        await store.send(.open(.inbox, key("card:c-1")))
        let id = try XCTUnwrap(store.state.inboxPath.ids.first)
        let request = ActionRequest(commandId: "c", dataEpoch: try XCTUnwrap(store.state.triage.screen.document).dataEpoch, client: .ios, lang: "en",
                                    actionId: "accept:c-1@1", input: ActionInput(text: text))

        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.delegate(.handOff(request))))))
        await store.receive(\.triage.handedOff)
        await store.receive(\.handOffAnswered)
        await store.receive(\.triage.handOffSettled)
        return store
    }

    @MainActor
    func testAnAnswerFromACardScreenTheMacNeverConfirmsComesBackToWaitingForYouWithAToast() async throws {
        let gate = Gate()
        let cards = ["c-1", "c-2"]
        var state = AppFeature.State()
        state.triage.screen.document = try Fixtures.home(queue: cards)
        state.triage.orderedIDs = cards
        let store = makeStore(state)
        let connection = ConnectionStub()
        store.dependencies.viewsClient.connection = { connection.stream() }
        store.dependencies.viewsClient.observe = { _ in AsyncThrowingStream { $0.finish() } }
        let prepared = LockIsolated<[ActionRequest]>([])
        store.dependencies.viewsClient.prepare = { request in
            prepared.withValue { $0.append(request) }
            return request
        }
        store.dependencies.viewsClient.perform = { _ in
            await gate.wait()
            return try Responses.applied()
        }
        await store.send(.open(.inbox, key("card:c-1")))
        let id = try XCTUnwrap(store.state.inboxPath.ids.first)
        let request = ActionRequest(commandId: "c", dataEpoch: try XCTUnwrap(store.state.triage.screen.document).dataEpoch, client: .ios, lang: "en", actionId: "accept:c-1@1")

        await store.send(.inboxPath(.element(id: id, action: .cardDetail(.delegate(.handOff(request))))))
        await store.receive(\.triage.handedOff)
        XCTAssertEqual(store.state.triage.orderedIDs, ["c-2"], "the card leaves Waiting for You at once")
        XCTAssertNil(store.state.notice, "nothing shows while it retries")

        connection.set(.unreachable(.macNotAnswering))
        await clock.advance(by: ConnectionMachine.noticeAfter)
        await store.receive(\.triage.answerOverdue, "c-1")
        await store.receive(\.triage.delegate.answerNotConfirmed)
        XCTAssertEqual(store.state.triage.orderedIDs, cards, "it waits again")
        XCTAssertEqual(store.state.triage.currentID, "c-1")
        XCTAssertEqual(store.state.notice?.event, .failure("Your Mac hasn’t confirmed an answer."))
        XCTAssertEqual(prepared.value, [request], "the screen hands its answer off before it is prepared")

        await gate.open()
        await store.receive(\.handOffAnswered)
        await store.receive(\.triage.handOffSettled)
        await store.skipReceivedActions()
        XCTAssertEqual(store.state.triage.orderedIDs, ["c-2"], "confirmed late, it leaves")
    }

    // MARK: No fleet

    @MainActor
    func testTheTabsAreTheInboxTasksAndANewRequestAndANodeOpensNothing() async {
        XCTAssertEqual(AppFeature.State.Tab.allCases, [.inbox, .tasks, .newRequest])
        let store = makeStore()
        for tab in AppFeature.State.Tab.allCases {
            await store.send(.open(tab, key("node:a-1")))
        }
        XCTAssertTrue(store.state.inboxPath.isEmpty)
        XCTAssertTrue(store.state.tasksPath.isEmpty)
        XCTAssertTrue(store.state.newRequestPath.isEmpty)
    }

    // MARK: Saved data

    private static let confirmedAt = Date(timeIntervalSince1970: 100)
    private static let lostAt = Date(timeIntervalSince1970: 200)
    private static let answeredAt = Date(timeIntervalSince1970: 300)

    /// Waiting for You drawn from what the Mac confirmed at `confirmedAt`, and the connection lost at `lostAt`.
    @MainActor
    private func storeWithSavedQueue(_ queue: [String]) async throws -> TestStoreOf<AppFeature> {
        let store = TestStore(initialState: AppFeature.State()) { AppFeature() } withDependencies: {
            $0.continuousClock = clock
            $0.date.now = Self.lostAt
            $0.viewsClient.load = { _, _ in throw ViewsClientError.missingView }
            $0.viewsClient.openScreen = { _, _ in }
            $0.viewsClient.closeScreen = { _ in }
        }
        store.exhaustivity = .off
        await store.send(.connectionChanged(.connected(.irohRelay)))
        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: queue, version: "v1")))))
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.confirmedAt, versions: ["home": "v1"]))))
        XCTAssertNil(store.state.savedSince)
        await store.send(.connectionChanged(.connecting))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt)
        return store
    }

    // spec: phone-connection/launch/the-app-opens-with-its-saved-screens
    @MainActor
    func testAnAppThatOpensOnASavedQueueMarksItUntilTheMacConfirmsIt() async throws {
        let store = TestStore(initialState: AppFeature.State()) { AppFeature() } withDependencies: {
            $0.continuousClock = clock
            $0.date.now = Self.lostAt
            $0.viewsClient.load = { _, _ in throw ViewsClientError.missingView }
        }
        store.exhaustivity = .off
        var saved = try Fixtures.home(queue: [Fixtures.questionID], version: "v1")
        let confirmed = saved
        saved.savedAt = Self.confirmedAt
        await store.send(.connectionChanged(.connecting))
        await store.send(.triage(.screen(.loaded(saved))))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt)
        XCTAssertNil(store.state.triage.iconBadge, "a saved queue does not replace the number a push set")
        await store.send(.connectionChanged(.unreachable(.noInternet)))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt)

        await store.send(.connectionChanged(.connected(.irohRelay)))
        await store.send(.triage(.screen(.loaded(confirmed))))
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.answeredAt, versions: ["home": "v1"]))))
        XCTAssertNil(store.state.savedSince)
        XCTAssertEqual(store.state.triage.iconBadge, 1)
    }

    // spec: phone-connection/saved-data/mark-goes-when-current
    @MainActor
    func testACardAlreadySettledLeavesBeforeTheSavedMarkDoes() async throws {
        let settled = Fixtures.questionID, waiting = Fixtures.informationID
        let store = try await storeWithSavedQueue([settled, waiting])

        await store.send(.connectionChanged(.connected(.irohRelay)))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt)
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.answeredAt, versions: ["home": "v2"]))))
        XCTAssertTrue(store.state.triage.orderedIDs.contains(settled))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt, "the settled card is still on screen")

        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [waiting], version: "v2")))))
        XCTAssertEqual(store.state.triage.orderedIDs, [waiting])
        XCTAssertNil(store.state.savedSince)
    }

    // spec: phone-push/live-activity-current/the-app-s-counts-are-current-only-once-the-mac-confirms-them
    @MainActor
    func testTheCountsAreCurrentOnlyOnceTheMacConfirmsTheQueue() async throws {
        let store = try await storeWithSavedQueue([Fixtures.questionID])
        XCTAssertFalse(store.state.showsCurrentQueue)
        await store.send(.connectionChanged(.connected(.irohRelay)))
        XCTAssertEqual(store.state.triage.iconBadge, 1)
        XCTAssertFalse(store.state.showsCurrentQueue, "the Mac answered something else")
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.answeredAt, versions: ["home": "v1"]))))
        XCTAssertTrue(store.state.showsCurrentQueue)
    }

    // spec: phone-connection/saved-data/mark-goes-with-nothing-new
    @MainActor
    func testTheSavedMarkGoesWithTheFirstAnswerWhenNothingChanged() async throws {
        let store = try await storeWithSavedQueue([Fixtures.questionID])
        await store.send(.connectionChanged(.connected(.irohRelay)))
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.answeredAt, versions: ["home": "v1"]))))
        XCTAssertNil(store.state.savedSince)
    }

    // spec: phone-connection/saved-data/the-mark-goes-over-a-queue-opened-from-a-notification
    @MainActor
    func testTheSavedMarkGoesWithTheFirstAnswerOverAQueueOpenedFromANotification() async throws {
        let card = Fixtures.questionID
        let versions = ["home": "h1", ViewKey.focusedHome(card).rawValue: "f1"]
        let store = try await storeWithSavedQueue([card])
        store.dependencies.viewsClient.observe = { _ in AsyncThrowingStream { _ in } }
        await store.send(.connectionChanged(.connected(.irohRelay)))
        await store.send(.notificationOpened(cardID: card))
        await store.skipReceivedActions()
        await store.send(.triage(.screen(.loaded(try Fixtures.home(queue: [card], version: "f1", focus: card)))))
        await store.send(.connectionChanged(.connecting))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt)

        await store.send(.connectionChanged(.connected(.irohRelay)))
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.answeredAt, versions: versions))))
        XCTAssertNil(store.state.savedSince)

        await store.send(.connectionChanged(.connecting))
        XCTAssertEqual(store.state.savedSince, Self.answeredAt, "the saved time is that of the last answer")
    }

    // spec: phone-connection/saved-data/the-mark-goes-over-a-queue-opened-from-a-notification
    @MainActor
    func testAQueueOpenedFromANotificationIsTheOnlyOneFollowed() async throws {
        let card = Fixtures.questionID
        let focused = ViewKey.focusedHome(card)
        let feed = FeedStub([try Fixtures.home(queue: [card]), try Fixtures.home(queue: [card], version: "f1", focus: card)])
        let followed = FollowedKeys(feed.observeOpen)
        let store = TestStore(initialState: AppFeature.State()) { AppFeature() } withDependencies: {
            $0.continuousClock = clock
            $0.viewsClient.observe = followed.observe
        }
        store.exhaustivity = .off
        let appeared = await store.send(.appeared)
        let shown = await store.send(.triage(.task))
        await fulfillment(of: [followed.expectation { $0.filter { $0 == .home }.count == 2 }], timeout: 10)

        let focus = await store.send(.notificationOpened(cardID: card))

        await fulfillment(of: [followed.expectation { queues in
            queues.filter { $0 == focused }.count == 2 && !queues.contains(.home)
        }], timeout: 10)
        await focus.cancel()
        await shown.cancel()
        await appeared.cancel()
    }

    @MainActor
    func testAFocusedQueueTheMacNoLongerHasGivesWayToTheWholeQueueFromAnyTab() async throws {
        let feed = FeedStub([try Fixtures.home(queue: [Fixtures.questionID])])
        var state = AppFeature.State()
        state.triage.screen = ScreenFeature.State(key: .focusedHome("gone"))
        let store = TestStore(initialState: state) { AppFeature() } withDependencies: {
            $0.continuousClock = clock
            $0.viewsClient.observe = feed.observeOpen
        }
        store.exhaustivity = .off

        let appeared = await store.send(.appeared)
        await store.receive(\.queueMissing)
        await store.receive(\.triage.screen.loaded)
        XCTAssertEqual(store.state.triage.screen.key, .home)
        XCTAssertEqual(store.state.triage.orderedIDs, [Fixtures.questionID])
        await appeared.cancel()
    }

    @MainActor
    func testAnAnswerFromBeforeTheConnectionWasLostDoesNotClearTheMark() async throws {
        let store = try await storeWithSavedQueue([Fixtures.questionID])
        await store.send(.connectionChanged(.connected(.irohRelay)))
        await store.send(.viewsFeed(.current(FeedConfirmation(at: Self.lostAt.addingTimeInterval(-1), versions: ["home": "v1"]))))
        XCTAssertEqual(store.state.savedSince, Self.confirmedAt)
    }

    // MARK: Feed

    @MainActor
    func testAChangeReachesTheRootScreensAndOnlyTheScreensStillOnTheLegacyRenderer() async {
        let store = makeStore()
        await store.send(.open(.tasks, key("tasks?section=finished&after=20")))
        await store.send(.open(.inbox, key("tasks?section=active&after=20")))
        await store.send(.open(.inbox, key("card:i-9")))
        await store.send(.open(.newRequest, key("pull_request:github.com/o/r#1")))
        store.exhaustivity = .on

        await store.send(.viewsFeed(.stale(["card:i-9"])))
        await store.receive(\.inboxPath.element)
        await store.receive(\.tasksPath.element)
        XCTAssertEqual(store.state.inboxPath.count, 2, "the review is not sent the change, it observes its own key")
    }

    @MainActor
    func testTheWaitingBadgeFollowsTheQueueFromAnyTab() async throws {
        var state = AppFeature.State()
        state.tab = .tasks
        let queue = [Fixtures.questionID, Fixtures.informationID]
        let feed = FeedStub([try Fixtures.home(queue: queue)])
        let store = TestStore(initialState: state) { AppFeature() } withDependencies: {
            $0.continuousClock = clock
            $0.viewsClient.observe = feed.observe
        }
        store.exhaustivity = .off

        let appeared = await store.send(.appeared)
        await store.receive(\.triage.screen.loaded)
        XCTAssertEqual(store.state.triage.orderedIDs, queue)
        XCTAssertEqual(store.state.triage.badge, 1, "the badge counts the queue without Waiting for You on screen, never the notice that is only read")
        await appeared.cancel()
    }

    @MainActor
    func testARebuiltScreenObservesItselfSoTheRootSendsItNothing() async {
        let store = makeStore()
        for screen in ["task:t-1", "schedules", "schedule:new"] {
            await store.send(.open(.tasks, key(screen)))
        }

        await store.send(.viewsFeed(.stale(["task:t-1", "schedules"])))
        await store.send(.viewsFeed(.reset))
    }
}

/// The queues observed right now, however many screens observe each.
private final class FollowedKeys: @unchecked Sendable {
    typealias Observe = @Sendable (ViewKey) -> AsyncThrowingStream<ViewFetch, any Error>
    private let lock = NSLock()
    private let source: Observe
    private var open: [ViewKey] = []
    private var waiting: [(reached: ([ViewKey]) -> Bool, expectation: XCTestExpectation)] = []

    init(_ source: @escaping Observe) { self.source = source }

    var observe: Observe {
        { [self] key in
            guard key == .home || key.rawValue.hasPrefix("home?") else { return source(key) }
            update { $0.append(key) }
            let documents = source(key)
            return AsyncThrowingStream { continuation in
                let task = Task {
                    do {
                        for try await fetch in documents { continuation.yield(fetch) }
                        continuation.finish()
                    } catch { continuation.finish(throwing: error) }
                }
                continuation.onTermination = { [self] _ in
                    task.cancel()
                    update { open in open.firstIndex(of: key).map { _ = open.remove(at: $0) } }
                }
            }
        }
    }

    func expectation(_ reached: @escaping ([ViewKey]) -> Bool) -> XCTestExpectation {
        let expectation = XCTestExpectation(description: "the queues followed are the expected ones")
        lock.withLock { waiting.append((reached, expectation)) }
        update { _ in }
        return expectation
    }

    private func update(_ change: (inout [ViewKey]) -> Void) {
        let met = lock.withLock {
            change(&open)
            let met = waiting.filter { $0.reached(open) }.map(\.expectation)
            waiting.removeAll { $0.reached(open) }
            return met
        }
        for expectation in met { expectation.fulfill() }
    }
}
