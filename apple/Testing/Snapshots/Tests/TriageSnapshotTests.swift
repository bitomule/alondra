// implements: github-reads
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraFeed
import AlondraTransport
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import XCTest

/// Waiting for You in every state a person meets it in: waiting for the Mac, offline, empty, and
/// one card of each kind, with the buttons the daemon gives it.
@MainActor
final class TriageSnapshotTests: XCTestCase {
    override func setUp() async throws { ScreenStores.pinTime() }

    private struct Harness: View {
        let store: StoreOf<TriageFeature>
        var height: CGFloat = 852
        var tabBarHeight: CGFloat = 0
        var connection = ConnectionState.connected(.irohRelay)
        var savedSince: Date?
        var notices: StoreOf<AppFeature>?
        @Namespace private var zoom

        var body: some View {
            ScreenFrame(height: height, growsWithText: false) {
                TriageView(store: store, zoom: zoom)
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        if tabBarHeight > 0 { Color.red.frame(height: tabBarHeight) }
                    }
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        if let notices { NoticeToast(store: notices) }
                    }
                    .connectionLostOverlay(connection, hasSavedData: store.screen.document != nil, retry: {},
                                           signIn: nil, settings: {}, pairAgain: nil, localNetworkSettings: nil)
                    .environment(\.connectionState, connection)
                    .environment(\.savedSince, savedSince)
            }
        }
    }

    /// The queue as whoever draws it says the connection is.
    private struct SavedHarness: View {
        let store: StoreOf<TriageFeature>
        @Environment(\.connectionState) private var connection
        @Environment(\.savedSince) private var savedSince

        var body: some View { Harness(store: store, connection: connection, savedSince: savedSince) }
    }

    private func single(_ document: ViewDocument, spanish: Bool = false, edit: (inout TriageFeature.State) -> Void = { _ in }) throws
        -> StoreOf<TriageFeature> {
        let id = document.key.replacingOccurrences(of: "card:", with: "")
        return try ScreenStores.triage(queue: [id], cards: [document], home: try Fixtures.home(queue: [id], spanish: spanish), edit: edit)
    }

    // MARK: Before there is a queue

    func test_loading() {
        assertVariants { Harness(store: ScreenStores.triage(state: TriageFeature.State())) }
    }

    func test_loading_es() {
        assertVariants(language: .spanish) { Harness(store: ScreenStores.triage(state: TriageFeature.State())) }
    }

    func test_cannotReachTheMac() {
        var state = TriageFeature.State()
        state.screen.phase = .failed(TriageFeature.loadFailure)
        assertScreen([.light, .dark], inWindow: true) {
            Harness(store: ScreenStores.triage(state: state), connection: .unreachable(.macNotAnswering))
        }
    }

    func test_cannotReachTheMac_es() {
        var state = TriageFeature.State()
        state.screen.phase = .failed(TriageFeature.loadFailure)
        assertScreen([.light], language: .spanish, inWindow: true) {
            Harness(store: ScreenStores.triage(state: state), connection: .unreachable(.macNotAnswering))
        }
    }

    /// The Mac answers but this one view would not load: the screen's own failure, nothing about the connection.
    func test_theMacAnswersButThisViewWouldNotLoad() {
        var state = TriageFeature.State()
        state.screen.phase = .failed(TriageFeature.loadFailure)
        assertScreen([.light]) { Harness(store: ScreenStores.triage(state: state)) }
    }

    func test_empty() throws {
        let store = try ScreenStores.triage(queue: [])
        assertVariants { Harness(store: store) }
    }

    func test_empty_es() throws {
        let store = try ScreenStores.triage(queue: [], home: try Fixtures.home(queue: [], spanish: true))
        assertVariants(language: .spanish) { Harness(store: store) }
    }

    /// The daemon's own Spanish home, its front cards drawn from the cards it carries: nothing
    /// else was asked of the Mac.
    func test_theFrontCardsComeWithTheQueue_es() throws {
        let home = try Fixtures.document("home-ios-es")
        let queue = home.sections.first?.cardIds ?? []
        XCTAssertEqual(home.firstCards.map(\.key), queue.prefix(3).map { "card:\($0)" })
        let store = try ScreenStores.triage(queue: queue, cards: try home.firstCards.map(Fixtures.spanish), home: home)
        assertScreen([.light], language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_offlineWithTheSavedQueue() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) {
            $0.screen.phase = .failed("offline")
        }
        assertScreen([.light], inWindow: true) { Harness(store: store, connection: .unreachable(.macNotAnswering)) }
    }

    // MARK: One connection state, every indicator

    /// 14 Oct, 08:58, iPhone on 5G: a reload of the queue had failed, but the Mac answered this
    /// iPhone 11 s before. The header and the dot say the same thing: the Mac is answering.
    func test_aFailedReloadWhileTheMacAnswersShowsTheLiveQueue() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) { $0.screen.phase = .failed("offline") }
        assertScreen([.light, .dark], inWindow: true) { Harness(store: store, height: 320) }
    }

    func test_aFailedReloadWhileTheMacAnswersShowsTheLiveQueue_es() throws {
        let store = try single(try Fixtures.spanishCard(Fixtures.questionID), spanish: true) { $0.screen.phase = .failed("offline") }
        assertScreen([.light], language: .spanish, inWindow: true) { Harness(store: store, height: 320) }
    }

    // spec: phone-connection/saved-data/saved-line
    func test_connectingWithTheSavedQueue() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) {
            Harness(store: store, connection: .connecting, savedSince: since)
        }
    }

    // spec: phone-connection/saved-data/saved-line
    func test_connectedAndNotCaughtUp() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) { Harness(store: store, height: 320, savedSince: since) }
    }

    // spec: phone-connection/saved-data/saved-cards-look-saved
    func test_theSavedQueueLooksSavedAndTheCurrentOneDoesNot() async throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        try await assertLooksSaved(under: "Waiting for You") { SavedHarness(store: store) }
    }

    // spec: phone-connection/saved-data/saved-line
    func test_theSavedLineReadsInSpanish() throws {
        let strings = try XCTUnwrap(Bundle.main.path(forResource: "es", ofType: "lproj").flatMap(Bundle.init(path:)))
        let spanish = SnapshotLanguage.spanish.calendar
        let time = try ScreenFixtures.todayAt844().formatted(
            Date.FormatStyle(date: .omitted, time: .shortened, locale: SnapshotLanguage.spanish.locale, calendar: spanish, timeZone: spanish.timeZone))
        for (key, line) in ["Saved %@ · connecting…": "Guardado 8:44 · conectando…", "Saved %@ · updating…": "Guardado 8:44 · actualizando…"] {
            XCTAssertEqual(String(format: strings.localizedString(forKey: key, value: nil, table: nil), time), line)
        }
        XCTAssertEqual(String(format: strings.localizedString(forKey: "Saved %@ · %@", value: nil, table: nil), time,
                              strings.localizedString(forKey: "no internet", value: nil, table: nil)), "Guardado 8:44 · sin internet")
    }

    // spec: phone-connection/launch/the-app-opens-with-its-saved-screens
    func test_openedWithoutInternetOnTheSavedQueue() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) {
            Harness(store: store, connection: .unreachable(.noInternet), savedSince: since)
        }
    }

    func test_theMacNotAnsweringWithTheSavedQueue() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        assertScreen([.light], inWindow: true) {
            Harness(store: store, connection: .unreachable(.macNotAnswering))
        }
    }

    /// The Mac said the card is gone: the real reason, and no «try again» that could never work.
    func test_aDefinitiveRefusalShowsItsRealReasonWithoutTryAgain() throws {
        let message = SendFailure(APIError.server(status: 404, kind: nil, detail: nil, reasons: [])).message
        let strings = try XCTUnwrap(Bundle.main.path(forResource: "es", ofType: "lproj").flatMap(Bundle.init(path:)))
        for spanish in [false, true] {
            let document = spanish ? try Fixtures.spanishCard(Fixtures.questionID) : try Fixtures.card(Fixtures.questionID)
            let store = try single(document, spanish: spanish) {
                $0.cards[id: Fixtures.questionID]?.actions.error = spanish
                    ? strings.localizedString(forKey: message, value: nil, table: nil) : message
            }
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) { Harness(store: store) }
        }
    }

    func test_noInternetWithTheSavedQueue() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        assertScreen([.light], inWindow: true) {
            Harness(store: store, height: 320, connection: .unreachable(.noInternet))
        }
    }

    func test_answersSetAsideNameTheCardWaitingAgain() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) {
            $0.setAside = SetAsideAnswers(cards: [Fixtures.questionID], otherActions: 0, complete: true)
        }
        assertScreen([.light, .dark], inWindow: true, pixelPrecision: glassTextPixelPrecision) { Harness(store: store) }
    }

    func test_answersSetAsideNameTheCardWaitingAgain_es() throws {
        let store = try single(try Fixtures.spanishCard(Fixtures.questionID), spanish: true) {
            $0.setAside = SetAsideAnswers(cards: [Fixtures.questionID], otherActions: 0, complete: true)
        }
        assertScreen([.light], language: .spanish, inWindow: true, pixelPrecision: glassTextPixelPrecision) { Harness(store: store) }
    }

    func test_answersSetAsideFromAStoreThatShowedNothing() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) {
            $0.setAside = SetAsideAnswers(cards: [], otherActions: 0, complete: false)
        }
        assertScreen([.light], inWindow: true, pixelPrecision: glassTextPixelPrecision) { Harness(store: store) }
    }

    func test_offlineWithTheSavedQueueSaysWhy() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) { $0.screen.phase = .failed("offline") }
        assertScreen([.light], inWindow: true) {
            Harness(store: store, height: 320, connection: .unreachable(.localNetworkDenied))
                .environment(\.connectionRecovery, Self.recovery)
        }
    }

    private static let recovery = ConnectionRecovery(retry: {}, localNetworkSettings: {})

    // MARK: One card of each kind

    func test_decide() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_decide_es() throws {
        let store = try single(try Fixtures.spanishCard(Fixtures.questionID), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_aCardFromANewerDaemonAsksToUpdateForWhatItCannotUse() throws {
        let store = try single(try Fixtures.newerDaemonCard())
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_aCardFromANewerDaemonAsksToUpdateForWhatItCannotUse_es() throws {
        let store = try single(try Fixtures.newerDaemonCard(spanish: true), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_decideWithMoreOptionsThanButtons() throws {
        let store = try single(try Fixtures.crowdedDecision())
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    // MARK: One of several questions asked together

    func test_questionTwoOfThree() throws {
        let store = try single(try Fixtures.document("card-group"))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_questionTwoOfThree_es() throws {
        let store = try single(try Fixtures.spanish(try Fixtures.document("card-group-es")), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_decideWithAReplyBeingWritten() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) {
            $0.cards[0].reply = "Only if the title stays on one line"
        }
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_preparingActionKeepsItsCardAndWrittenReply() throws {
        let document = try Fixtures.card(Fixtures.questionID)
        let reply = "Only if the title stays on one line"
        let store = try single(document) { state in
            guard let action = state.cards[0].replyAction, let actionID = action.id else {
                XCTFail("The preparing fixture needs the card’s real reply action")
                return
            }
            state.cards[0].reply = reply
            state.cards[0].actions.action = action
            state.cards[0].actions.requiresAttachments = action.attachments
            state.cards[0].actions.text = reply
            state.cards[0].actions.pending = ActionRequest(
                commandId: "00000000-0000-4000-8000-000000000001", dataEpoch: document.dataEpoch,
                client: .ios, lang: "en", actionId: actionID, input: ActionInput(text: reply),
                resolvesCard: action.resolvesCard)
            state.cards[0].actions.inFlight = true
            state.cards[0].actions.stamp = nil
        }
        XCTAssertEqual(store.state.orderedIDs, [Fixtures.questionID])
        XCTAssertEqual(store.state.cards[0].reply, reply)
        XCTAssertEqual(store.state.cards[0].actions.text, reply)
        XCTAssertEqual(store.state.cards[0].actions.pending?.dataEpoch, document.dataEpoch)
        XCTAssertEqual(store.state.cards[0].actions.pending?.commandId, "00000000-0000-4000-8000-000000000001")
        XCTAssertTrue(store.state.cards[0].actions.inFlight)
        XCTAssertNil(store.state.cards[0].actions.stamp, "the written reply remains visible while its intent is being prepared")
        XCTAssertFalse(store.state.cards[0].actions.canSubmit)
        XCTAssertNil(store.state.cards[0].actions.unsure)
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_unconfirmedActionKeepsItsCardAndWrittenReply() throws {
        let document = try Fixtures.card(Fixtures.questionID)
        let reply = "Only if the title stays on one line"
        let store = try single(document) { state in
            state.cards[0].reply = reply
            guard let action = state.cards[0].replyAction ?? state.cards[0].buttons.first,
                  let actionID = action.id else { XCTFail("The fixture needs a real card action"); return }
            state.cards[0].actions.unsure = ActionRequest(
                commandId: "00000000-0000-4000-8000-000000000001", dataEpoch: document.dataEpoch,
                client: .ios, lang: "en", actionId: actionID, input: ActionInput(text: reply))
            state.cards[0].actions.error = OperationError.outcomeUnknown.localizedDescription
        }
        XCTAssertEqual(store.state.orderedIDs, [Fixtures.questionID])
        XCTAssertEqual(store.state.cards[0].reply, reply)
        XCTAssertEqual(store.state.cards[0].actions.unsure?.dataEpoch, document.dataEpoch)
        XCTAssertFalse(store.state.cards[0].actions.inFlight)
        assertScreen(inWindow: true, pixelPrecision: 0.9999) { Harness(store: store) }
    }

    /// An answer the Mac refused, or that could not be saved, brings its card back with what was written and why.
    func test_aRefusedAnswerComesBackWithItsTextAndWhy() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) {
            $0.cards[0].reply = "Only if the title stays on one line"
            $0.cards[0].actions.error = "Your Mac couldn’t do it. Nothing changed; try again."
        }
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_aRefusedAnswerComesBackWithItsTextAndWhy_es() throws {
        let store = try single(try Fixtures.spanishCard(Fixtures.questionID), spanish: true) {
            $0.cards[0].reply = "Solo si el título cabe en una línea"
            $0.cards[0].actions.error = "Tu Mac no pudo hacerlo. No cambió nada; inténtalo de nuevo."
        }
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_decideAnswered() throws {
        let store = try single(try Fixtures.card(Fixtures.questionID)) { state in
            state.cards[0].actions.action = state.cards[0].buttons.first
            state.cards[0].actions.stamp = "Answered"
        }
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_authorize() throws {
        let store = try single(try Fixtures.authorizeCard())
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_authorize_es() throws {
        let store = try single(try Fixtures.spanish(try Fixtures.authorizeCard()), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_problem() throws {
        let store = try single(try Fixtures.problemCard())
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_markdownInWhatTheCardNeedsAndWhy() throws {
        let store = try single(try Fixtures.markdownCard())
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_know() throws {
        let store = try single(try Fixtures.card(Fixtures.informationID))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_systemNoticesKeepTheirTitlesInEachLanguage() throws {
        for spanish in [false, true] {
            for kind in ["done", "tasks"] {
                let name = "card-outcome-\(kind)\(spanish ? "-es" : "")"
                let document = try Fixtures.document(name)
                let id = document.key.replacingOccurrences(of: "card:", with: "")
                let home = try Fixtures.document(spanish ? "home-ios-es" : "home-ios") { object in
                    var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
                    sections[0]["card_ids"] = [id]
                    sections[0]["card_waits"] = ["read"]
                    sections[0]["count"] = 1
                    object["sections"] = sections
                    var status = try XCTUnwrap(object["status"] as? [String: Any])
                    status["badge"] = 1
                    status["summary"] = spanish ? "1 por leer · 0 tareas trabajando" : "1 to read · 0 tasks working"
                    status["summary_parts"] = nil
                    object["status"] = status
                }
                let store = try ScreenStores.triage(queue: [id], cards: [document], home: home)
                XCTAssertEqual(store.withState(\.badge), 1)
                assertScreen([.light, .dark], language: spanish ? .spanish : .english, inWindow: true,
                             testName: "\(#function)_\(name)") { Harness(store: store) }
            }
        }
    }

    func test_reviewAPlan() throws {
        let store = try single(try Fixtures.planCard())
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_reviewAPlan_es() throws {
        let store = try single(try Fixtures.spanish(try Fixtures.planCard()), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    // spec: card-reading/plan-face
    func test_aPlanNeverCutsASentenceHoweverLittleRoomItsCardHas() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let store = try single(try Fixtures.longPlanCard())
        for height: CGFloat in [852, 667] {
            let said = try await reader.read(height: height) { Harness(store: store, height: height) }.joined(separator: "\n")
            for expected in [Fixtures.longPlanParagraphs[0], Fixtures.longPlanChoices, "Approve"] {
                XCTAssert(said.contains(expected), "at \(Int(height)) points does not say «\(expected)»")
            }
        }
    }

    // spec: card-reading/plan-face/the-iphone-never-cuts-a-sentence-of-the-summary
    func test_aPlanNeverCutsASentenceAtAnyTextSize() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let store = try single(try Fixtures.longPlanCard())
        let first = ScreenReader.words(Fixtures.longPlanParagraphs[0])
        let second = ScreenReader.words(Fixtures.longPlanParagraphs[1])
        for size in [DynamicTypeSize.large, .xxxLarge, .accessibility5] {
            let drawn = try await reader.drawn(width: 375, height: 667) {
                Harness(store: store, height: 667).environment(\.dynamicTypeSize, size)
            }
            for expected in [first, ScreenReader.words(Fixtures.longPlanChoices), "approve"] {
                XCTAssert(drawn.contains(expected), "at \(size) does not draw «\(expected)»: \(drawn)")
            }
            XCTAssert(drawn.contains(second) || !drawn.contains(String(second.prefix(30))), "at \(size) cuts the second paragraph: \(drawn)")
        }
    }

    // spec: card-reading/plan-face/the-iphone-keeps-the-button-to-the-specs-for-the-opened-card
    func test_aPlanInTheListKeepsTheButtonToItsSpecsForTheOpenedCard() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let mac = try SpecMapMac()
        let store = try single(try XCTUnwrap(mac.card()))
        let listed = try await reader.read(height: 852) { Harness(store: store) }
        XCTAssert(listed.contains { $0.contains("Approve") } && listed.contains { $0.contains("Describe the changes") }, "\(listed)")
        assertNeverSays(listed, ["See the specs"])
        let detail = try SpecMapScreens.card(mac)
        let opened = try await reader.read { ScreenFrame(height: 4000) { CardDetailView(store: detail) } }
        XCTAssert(opened.contains { $0.contains("See the specs") }, "\(opened)")
    }

    func test_reviewALongPlan() throws {
        let store = try single(try Fixtures.longPlanCard())
        assertScreen([.light], inWindow: true) { Harness(store: store) }
    }

    func test_reviewAPullRequestReadyToMerge() throws {
        let store = try single(try Fixtures.unblocked(try Fixtures.card(Fixtures.pullRequestID)))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_reviewAPullRequestReadyToMerge_es() throws {
        let store = try single(try Fixtures.spanishCard(Fixtures.pullRequestID), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    /// A PR whose task still works on a message of the user keeps its merge and says so beside it.
    func test_aPullRequestWithAnUnansweredMessageKeepsItsMerge() throws {
        let store = try single(try Fixtures.document("card-merge-unanswered"))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_aPullRequestWithAnUnansweredMessageKeepsItsMerge_es() throws {
        let store = try single(try Fixtures.document("card-merge-unanswered-es"), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_mergingOverAnUnansweredMessageAsksFirst() async throws {
        for spanish in [false, true] {
            let document = try Fixtures.document(spanish ? "card-merge-unanswered-es" : "card-merge-unanswered")
            let card = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> Card? in
                if case .card(let card) = item { card } else { nil }
            }.first)
            let merge = try XCTUnwrap(card.actions.first { $0.id?.hasPrefix("merge:") == true })
            XCTAssertEqual(merge.confirm?.cancel, spanish ? "Esperar" : "Wait")
            var actions = ActionFeature.State.device(dataEpoch: document.dataEpoch)
            actions.action = merge
            actions.confirmation = merge.confirm
            let store = try single(document, spanish: spanish) { $0.cards[id: "d"]?.actions = actions }
            await assertPresented(language: language(spanish), named: spanish ? "light_es" : "light") { Harness(store: store) }
        }
    }

    /// Once the merge is sent the stamp covers the whole card: no button shows through it.
    func test_aMergeSentHidesTheCardButtonsUnderTheStamp() throws {
        for spanish in [false, true] {
            let store = try pullRequest(spanish: spanish) { actions, card in
                actions.action = try XCTUnwrap(card.actions.first { $0.id?.hasPrefix("merge:") == true })
                actions.stamp = spanish ? "Haciendo merge…" : "Merging…"
            }
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) { Harness(store: store) }
        }
    }

    // MARK: What an action asks first, and what it says after

    private static let changedReply = [
        false: #"{"protocol":1,"outcome":"changed","result":{"kind":"changed","title":"PR #12 has new commits","body":"You reviewed an older version. Send anyway, or open the PR to see what changed.","next":{"id":"changes:github.com/example/repo#12@7~fedcba98","label":"Send anyway","style":"primary","presentation":"button","input":{"kind":"none"},"attachments":false,"enabled":true}}}"#,
        true: #"{"protocol":1,"outcome":"changed","result":{"kind":"changed","title":"La PR #12 tiene commits nuevos","body":"Revisaste una versión anterior. Envíalo igualmente o abre la PR para ver qué cambió.","next":{"id":"changes:github.com/example/repo#12@7~fedcba98","label":"Enviar igualmente","style":"primary","presentation":"button","input":{"kind":"none"},"attachments":false,"enabled":true}}}"#,
    ]

    private static let mergingReply = [
        false: #"{"protocol":1,"outcome":"applied","stamp":"Merging…","result":{"kind":"started","title":"The PR is merging","body":"You'll see it finished in its task when GitHub confirms."}}"#,
        true: #"{"protocol":1,"outcome":"applied","stamp":"Haciendo merge…","result":{"kind":"started","title":"Se está haciendo merge de la PR","body":"La verás terminada en su tarea cuando GitHub lo confirme."}}"#,
    ]

    /// The pull request card with its action state edited, in either language.
    private func pullRequest(spanish: Bool, _ edit: (inout ActionFeature.State, Card) throws -> Void) throws -> StoreOf<TriageFeature> {
        let document = spanish ? try Fixtures.spanishCard(Fixtures.pullRequestID) : try Fixtures.card(Fixtures.pullRequestID)
        let card = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> Card? in
            if case .card(let card) = item { card } else { nil }
        }.first)
        var actions = ActionFeature.State.device(dataEpoch: document.dataEpoch)
        try edit(&actions, card)
        return try single(document, spanish: spanish) { $0.cards[id: Fixtures.pullRequestID]?.actions = actions }
    }

    private func language(_ spanish: Bool) -> SnapshotLanguage { spanish ? .spanish : .english }

    private static let joinedCopyReply = [
        false: #"{"protocol":1,"outcome":"rejected","code":"pr_superseded","message":"This card was another copy of the same pull request; use the one that remains","result":{"kind":"refused","title":"This card was another copy of the same pull request; use the one that remains"}}"#,
        true: #"{"protocol":1,"outcome":"rejected","code":"pr_superseded","message":"Esta tarjeta era otra copia del mismo PR; usa la que queda","result":{"kind":"refused","title":"Esta tarjeta era otra copia del mismo PR; usa la que queda"}}"#,
    ]

    private static let notCheckedYetReply = [
        false: #"{"protocol":1,"outcome":"rejected","message":"Alondra is still checking on GitHub which pull request this is. Nothing was changed; try again in a minute.","result":{"kind":"refused","title":"Alondra is still checking on GitHub which pull request this is. Nothing was changed; try again in a minute."}}"#,
        true: #"{"protocol":1,"outcome":"rejected","message":"Alondra aún está comprobando en GitHub qué PR es. No se cambió nada; vuelve a intentarlo en un minuto.","result":{"kind":"refused","title":"Alondra aún está comprobando en GitHub qué PR es. No se cambió nada; vuelve a intentarlo en un minuto."}}"#,
    ]

    /// A pull request Alondra cannot check says why and offers only to take it out of Alondra.
    func test_aPullRequestAlondraCannotCheckOffersOnlyRemoval() throws {
        for spanish in [false, true] {
            let name = spanish ? "card-pr-uncheckable-es" : "card-pr-uncheckable"
            let document = spanish ? try Fixtures.spanish(try Fixtures.document(name)) : try Fixtures.document(name)
            let card = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> Card? in
                if case .card(let card) = item { card } else { nil }
            }.first)
            XCTAssertEqual(card.actions.compactMap(\.id), ["detach_pr:github.com/example/repo#12@6"])
            XCTAssertTrue(card.more.isEmpty)
            XCTAssertNil(card.reply)
            let store = try single(document, spanish: spanish)
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) { Harness(store: store) }
        }
    }

    /// Merging or closing from a card that turned out to be another copy of the same pull request
    /// does nothing and says which card to use.
    func test_aJoinedCopyIsRefusedSayingWhichCardRemains() throws {
        for spanish in [false, true] {
            let reply = try ContractCodec.decode(ActionResponse.self, from: Data(try XCTUnwrap(Self.joinedCopyReply[spanish]).utf8))
            guard case .failure(let why) = OutcomeStyle(reply) else { return XCTFail("a refusal fails") }
            let store = try pullRequest(spanish: spanish) { actions, card in
                actions.action = try XCTUnwrap(card.more.first { $0.id?.hasPrefix("close_unmerged:") == true })
                actions.error = why
            }
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) { Harness(store: store) }
        }
    }

    /// Merging a pull request GitHub has not yet confirmed at its address does nothing and says
    /// to try again in a minute.
    func test_aPullRequestNotCheckedYetIsRefusedUntilGitHubAnswers() throws {
        for spanish in [false, true] {
            let reply = try ContractCodec.decode(ActionResponse.self, from: Data(try XCTUnwrap(Self.notCheckedYetReply[spanish]).utf8))
            guard case .failure(let why) = OutcomeStyle(reply) else { return XCTFail("a refusal fails") }
            let store = try pullRequest(spanish: spanish) { actions, card in
                actions.action = try XCTUnwrap(card.actions.first { $0.id?.hasPrefix("merge:") == true })
                actions.error = why
            }
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) { Harness(store: store) }
        }
    }

    func test_closingWithoutMergingAsksFirstInRed() async throws {
        for spanish in [false, true] {
            let store = try pullRequest(spanish: spanish) { actions, card in
                let close = try XCTUnwrap(card.more.first { $0.id?.hasPrefix("close_unmerged:") == true })
                actions.action = close
                actions.confirmation = close.confirm
            }
            await assertPresented(language: language(spanish), named: spanish ? "light_es" : "light") { Harness(store: store) }
        }
    }

    func test_aPullRequestThatChangedAsksBeforeSendingAnyway() async throws {
        for spanish in [false, true] {
            let reply = try ContractCodec.decode(ActionResponse.self, from: Data(try XCTUnwrap(Self.changedReply[spanish]).utf8))
            guard case .ask(let changed) = OutcomeStyle(reply) else { return XCTFail("a changed answer asks") }
            let store = try pullRequest(spanish: spanish) { actions, card in
                actions.action = card.reply
                actions.changed = changed
            }
            await assertPresented(language: language(spanish), named: spanish ? "light_es" : "light") { Harness(store: store) }
        }
    }

    func test_theNoticeSaysWhatTheServerSaid() throws {
        for spanish in [false, true] {
            let reply = try ContractCodec.decode(ActionResponse.self, from: Data(try XCTUnwrap(Self.mergingReply[spanish]).utf8))
            guard case .success(let title) = OutcomeStyle(reply) else { return XCTFail("a started merge is a notice") }
            var app = AppFeature.State()
            app.notice = WorkspaceNotice(event: .actionCompleted(title))
            let notices = Store(initialState: app) { EmptyReducer<AppFeature.State, AppFeature.Action>() }
            let store = try single(spanish ? try Fixtures.spanishCard(Fixtures.questionID) : try Fixtures.card(Fixtures.questionID), spanish: spanish)
            assertScreen([.light], language: language(spanish), inWindow: true) {
                Harness(store: store, notices: notices)
            }
        }
    }

    /// A notification for a card answered elsewhere: the card is never drawn, the queue shows what
    /// still waits and the toast says what happened, in the words the daemon sent.
    func test_aSettledCardIsNotShownAndTheToastSaysWhy() throws {
        for spanish in [false, true] {
            let settled = try Fixtures.document(spanish ? "card-settled-ios-es" : "card-settled-ios")
            let notices = Store(initialState: AppFeature.State()) { AppFeature() } withDependencies: {
                $0.continuousClock = TestClock()
            }
            notices.send(.triage(.delegate(.noLongerPending(settled.settledNotice))))
            XCTAssertEqual(notices.notice?.event, .actionCompleted(spanish ? "Ya respondida" : "Already answered"))
            let waiting = spanish ? try Fixtures.spanishCard(Fixtures.informationID) : try Fixtures.card(Fixtures.informationID)
            let store = try single(waiting, spanish: spanish)
            assertScreen([.light], language: language(spanish), inWindow: true) {
                Harness(store: store, notices: notices)
            }
        }
    }

    // MARK: An answer that did not go through

    /// An answer the Mac never confirmed: its card waits again, plain, with nothing about the
    /// retry inside it, and the toast says which answer did not arrive, why, and that it keeps going.
    func test_anUnconfirmedAnswerBringsItsCardBackAndTheToastSaysWhich() throws {
        let document = try Fixtures.card(Fixtures.questionID)
        let store = try single(document) { state in
            let request = ActionRequest(commandId: "00000000-0000-4000-8000-000000000001", dataEpoch: document.dataEpoch,
                                        client: .ios, lang: "en", actionId: "answer:\(Fixtures.questionID)@1", resolvesCard: true)
            state.optimistic.begin(Fixtures.questionID, request)
            state.optimistic.expire(Fixtures.questionID)
        }
        XCTAssertEqual(store.state.orderedIDs, [Fixtures.questionID])
        let card = try XCTUnwrap(store.state.currentCard)
        let title = card.need ?? card.title
        let message = LateNotice.answer(title).message(.unreachable(.macNotAnswering))
        let notices = Store(initialState: AppFeature.State()) { AppFeature() } withDependencies: {
            $0.continuousClock = TestClock()
        }
        notices.send(.triage(.delegate(.answerNotConfirmed(message))))
        XCTAssertEqual(notices.notice?.event, .failure(message))
        assertScreen([.light], inWindow: true) {
            Harness(store: store, connection: .unreachable(.macNotAnswering), notices: notices)
        }
    }

    func test_unknownActionExplainsWhatToCheck() throws {
        try unknownAction(reason: .unrecorded)
    }

    func test_interruptedActionExplainsWhatToCheck() throws {
        try unknownAction(reason: .interrupted)
    }

    private func unknownAction(reason: APIError.OutcomeUnknownReason, testName: String = #function) throws {
        let message = SendFailure(APIError.outcomeUnknown(reason: reason)).message
        let strings = try XCTUnwrap(Bundle.main.path(forResource: "es", ofType: "lproj").flatMap(Bundle.init(path:)))
        for spanish in [false, true] {
            let document = spanish ? try Fixtures.spanishCard(Fixtures.pullRequestID) : try Fixtures.card(Fixtures.pullRequestID)
            let store = try single(document, spanish: spanish) {
                $0.cards[id: Fixtures.pullRequestID]?.actions.error = spanish
                    ? strings.localizedString(forKey: message, value: nil, table: nil) : message
            }
            assertScreen([.light, .dark], language: language(spanish), inWindow: true, testName: testName) { Harness(store: store) }
        }
    }

    func test_runningActionKeepsItsReplyAndSaysTheMacIsStillDoingIt() throws {
        for spanish in [false, true] {
            let document = spanish ? try Fixtures.spanishCard(Fixtures.questionID) : try Fixtures.card(Fixtures.questionID)
            let store = try single(document, spanish: spanish) { state in
                let action = state.cards[0].replyAction
                state.cards[0].actions.action = action
                state.cards[0].actions.text = spanish ? "Adelante con el cambio" : "Go ahead with the change"
                state.cards[0].actions.inFlight = true
                state.cards[0].actions.connection = .unreachable(.macNotAnswering)
                state.cards[0].actions.stamp = spanish ? "Enviado" : "Sent"
            }
            let actions = Store(initialState: store.state.cards[0].actions) { ActionFeature() }
            XCTAssertNotNil(actions.stallNotice)
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) {
                ActionComposerSheet(store: actions, title: actions.action?.label ?? "") {
                    ActionInputView(store: actions)
                }
                .frame(height: 852)
            }
        }
    }

    func test_aReplyTheMacTookForExpiredComesBackToTheTextBoxWithTheFullReason() throws {
        let message = SendFailure(DirectSessionError.arrivedExpired(skewMilliseconds: 3_600_000)).message
        let strings = try XCTUnwrap(Bundle.main.path(forResource: "es", ofType: "lproj").flatMap(Bundle.init(path:)))
        for spanish in [false, true] {
            let document = spanish ? try Fixtures.spanishCard(Fixtures.questionID) : try Fixtures.card(Fixtures.questionID)
            let store = try single(document, spanish: spanish) { state in
                state.cards[0].actions.action = state.cards[0].replyAction
                state.cards[0].actions.text = spanish ? "Adelante con el cambio" : "Go ahead with the change"
                state.cards[0].actions.error = spanish
                    ? String(format: strings.localizedString(forKey: "The clock of your Mac and this device differ by %lld s, so your Mac refused it as expired. Turn on Set Automatically in Date & Time settings on both. Nothing was done.", value: nil, table: nil), 3_600)
                    : message
            }
            let actions = Store(initialState: store.state.cards[0].actions) { ActionFeature() }
            assertScreen([.light, .dark], language: language(spanish), inWindow: true) {
                ActionComposerSheet(store: actions, title: actions.action?.label ?? "") {
                    ActionInputView(store: actions)
                }
                .frame(height: 852)
            }
        }
    }

    func test_aPullRequestBackSaysWhy() throws {
        let document = try Fixtures.card(Fixtures.pullRequestID)
        let store = try single(document) {
            $0.cards[id: Fixtures.pullRequestID]?.actions.error =
                "Your Mac didn’t confirm it. It may have arrived: try again and it won’t be done twice."
        }
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_aPullRequestBackSaysWhy_es() throws {
        let store = try single(try Fixtures.spanishCard(Fixtures.pullRequestID), spanish: true) {
            $0.cards[id: Fixtures.pullRequestID]?.actions.error =
                "Tu Mac no lo confirmó. Puede que llegara: vuelve a intentarlo y no se hará dos veces."
        }
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    // MARK: A queue

    func test_stackOfFiveWithThePageDots() throws {
        let queue = [Fixtures.questionID, Fixtures.informationID, Fixtures.deliveryID, Fixtures.pullRequestID]
        let store = try ScreenStores.triage(queue: queue, cards: try queue.prefix(3).map(Fixtures.card))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    /// A question arrived while the report was in front: the report stays, the question waits right
    /// behind it, and the header says there is one new card.
    func test_aCardThatArrivedWhileReadingIsAnnounced() throws {
        let queue = [Fixtures.deliveryID, Fixtures.questionID, Fixtures.informationID]
        let store = try ScreenStores.triage(queue: queue, cards: try queue.map(Fixtures.card)) { $0.arrivals = [Fixtures.questionID] }
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_aCardThatArrivedWhileReadingIsAnnounced_es() throws {
        let queue = [Fixtures.deliveryID, Fixtures.questionID, Fixtures.informationID]
        let store = try ScreenStores.triage(queue: queue, cards: try queue.map(Fixtures.spanishCard),
                                            home: try Fixtures.home(queue: queue, spanish: true)) { $0.arrivals = [Fixtures.questionID] }
        assertScreen([.light, .dark], language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_stackOfAShortAndALongCardShareOneHeight() throws {
        let queue = [Fixtures.informationID, Fixtures.questionID, Fixtures.deliveryID]
        let store = try ScreenStores.triage(queue: queue, cards: try queue.map(Fixtures.card))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    private func stackWithAFrontCard(
        in phase: ScreenFeature.State.Phase, spanish: Bool = false
    ) throws -> StoreOf<TriageFeature> {
        let queue = [Fixtures.questionID, "perm-1"]
        let behind = spanish ? try Fixtures.spanish(try Fixtures.authorizeCard()) : try Fixtures.authorizeCard()
        return try ScreenStores.triage(queue: queue, cards: [behind], home: try Fixtures.home(queue: queue, spanish: spanish)) { state in
            var front = TriageCardFeature.State(id: Fixtures.questionID)
            front.screen.phase = phase
            state.cards.append(front)
        }
    }

    func test_stackWhoseFrontCardIsStillLoading() throws {
        let store = try stackWithAFrontCard(in: .loading)
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_stackWhoseFrontCardIsStillLoading_es() throws {
        let store = try stackWithAFrontCard(in: .loading, spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_stackWhoseFrontCardFailedToLoad() throws {
        let store = try stackWithAFrontCard(in: .failed(TriageFeature.loadFailure))
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_stackWhoseFrontCardFailedToLoad_es() throws {
        let store = try stackWithAFrontCard(in: .failed(TriageFeature.loadFailure), spanish: true)
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    private static let longNeed = "Decide whether the release goes out on the beta channel this evening or waits for the "
        + "full regression pass that the QA team asked for last week, because both cannot happen together"
    private static let longWhy = "The regression pass touches the same migration the beta ships, so shipping first means "
        + "every tester runs the old schema while the new one is being verified, and rolling back afterwards "
        + "would need a manual export for each of them, which nobody has time for before the weekend."

    private static let longNeedSpanish = "Decide si la publicación sale hoy por la tarde en el canal beta o espera a "
        + "la pasada de regresión completa que pidió el equipo de QA la semana pasada, porque no pueden ir juntas"
    private static let longWhySpanish = "La pasada de regresión toca la misma migración que lleva la beta: si sale antes, "
        + "cada tester usa el esquema viejo mientras se verifica el nuevo, y volver atrás después exigiría una "
        + "exportación manual para cada uno, y nadie tiene tiempo antes del fin de semana."

    private func stackWithALongCard(spanish: Bool = false) throws -> StoreOf<TriageFeature> {
        let long = try Fixtures.card(spanish ? "card-question-es" : "card-question") { item in
            item["need"] = spanish ? Self.longNeedSpanish : Self.longNeed
            item["title"] = spanish ? Self.longNeedSpanish : Self.longNeed
            item["why"] = spanish ? Self.longWhySpanish : Self.longWhy
        }
        let queue = [Fixtures.questionID, Fixtures.informationID, Fixtures.deliveryID]
        let cards = spanish
            ? [try Fixtures.spanish(long), try Fixtures.spanishCard(Fixtures.informationID), try Fixtures.spanishCard(Fixtures.deliveryID)]
            : [long, try Fixtures.card(Fixtures.informationID), try Fixtures.card(Fixtures.deliveryID)]
        return try ScreenStores.triage(queue: queue, cards: cards, home: try Fixtures.home(queue: queue, spanish: spanish))
    }

    func test_stackWithAVeryLongCardKeepsItsHeightAndItsButtons() throws {
        let store = try stackWithALongCard()
        assertScreen([.light, .ax3], inWindow: true) { Harness(store: store) }
    }

    func test_stackWithAVeryLongCardKeepsItsHeightAndItsButtons_es() throws {
        let store = try stackWithALongCard(spanish: true)
        assertScreen([.light, .ax3], language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_stackOnASmallScreenAtTheLargestTextStaysOneHeightWithItsButtons() throws {
        let store = try stackWithALongCard()
        assertScreen([.light], inWindow: true) {
            Harness(store: store, height: 667).environment(\.dynamicTypeSize, .xxxLarge)
        }
    }

    func test_stackOnASmallScreenAtTheLargestAccessibilityTextDoesNotScroll() throws {
        let store = try stackWithALongCard()
        assertScreen([.light], inWindow: true) {
            Harness(store: store, height: 667).environment(\.dynamicTypeSize, .accessibility5)
        }
    }

    func test_stackLeavesTheBottomMarginAboveTheTabBar() throws {
        let store = try stackWithALongCard()
        assertScreen([.light], inWindow: true) {
            Harness(store: store, height: 667, tabBarHeight: 83)
        }
    }

    func test_aCardAloneIsAsTallAsTheFrontOfAStack() throws {
        let alone = try single(try Fixtures.card(Fixtures.questionID))
        let queue = [Fixtures.questionID, Fixtures.informationID, Fixtures.deliveryID]
        let stacked = try ScreenStores.triage(queue: queue, cards: try queue.map(Fixtures.card))
        assertScreen([.light], inWindow: true, pixelPrecision: nativeLabelPixelPrecision) {
            VStack(spacing: 0) {
                Harness(store: alone, tabBarHeight: 83)
                Harness(store: stacked, tabBarHeight: 83)
            }
        }
    }

    func test_stackAfterTheLastCardWrapsToTheFirst() throws {
        let queue = [Fixtures.questionID, Fixtures.informationID, Fixtures.deliveryID, Fixtures.pullRequestID]
        let shown = [Fixtures.pullRequestID, Fixtures.questionID, Fixtures.informationID]
        let store = try ScreenStores.triage(queue: queue, cards: try shown.map(Fixtures.card)) { $0.index = 3 }
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    // MARK: Claude usage has run out

    private func exhaustedHome(in seconds: TimeInterval, macsExhausted: Int = 1, macsTotal: Int = 1, pausedByUser: Bool = false,
                               spanish: Bool = false) throws -> ViewDocument {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let until = formatter.string(from: Date(timeIntervalSince1970: 1_790_000_000).addingTimeInterval(seconds))
        return try Fixtures.document(spanish ? "home-ios-es" : "home-ios") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            sections[0]["card_ids"] = [Fixtures.questionID]
            object["sections"] = sections
            var status = try XCTUnwrap(object["status"] as? [String: Any])
            status["usage_exhausted"] = [
                "scope": macsTotal > 1 ? "all_macs" : "this_mac", "until": until,
                "macs_exhausted": macsExhausted, "macs_total": macsTotal,
                "paused_by_user": pausedByUser,
            ] as [String: Any]
            object["status"] = status
        }
    }

    private func sessionWaitHome(spanish: Bool = false) throws -> ViewDocument {
        try Fixtures.document(spanish ? "home-ios-es" : "home-ios") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            sections[0]["card_ids"] = [Fixtures.questionID]
            object["sections"] = sections
            var status = try XCTUnwrap(object["status"] as? [String: Any])
            status["session_wait"] = [
                "text": spanish
                    ? "Esperando una sesión de Claude · inicia sesión en una cuenta en Cuentas de Claude"
                    : "Waiting for a Claude session · sign in to an account in Claude accounts",
                "tone": "warning",
            ] as [String: Any]
            object["status"] = status
        }
    }

    func test_sessionWait() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.card(Fixtures.questionID)], home: try sessionWaitHome()
        )
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_sessionWait_es() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.spanishCard(Fixtures.questionID)], home: try sessionWaitHome(spanish: true)
        )
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    private func githubLimitHome(spanish: Bool = false) throws -> ViewDocument {
        try Fixtures.document(spanish ? "home-ios-es" : "home-ios") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            sections[0]["card_ids"] = [Fixtures.questionID]
            object["sections"] = sections
            var status = try XCTUnwrap(object["status"] as? [String: Any])
            status["github_limit"] = [
                "text": spanish ? "GitHub limita las lecturas hasta las 16:20" : "GitHub limits reads until 16:20",
                "tone": "warning",
            ] as [String: Any]
            object["status"] = status
        }
    }

    func test_githubLimit() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.card(Fixtures.questionID)], home: try githubLimitHome()
        )
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_githubLimit_es() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.spanishCard(Fixtures.questionID)], home: try githubLimitHome(spanish: true)
        )
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    // spec: github-reads/status-line/line-reads-well-on-the-iphone
    func test_githubLimitTakesOneRowAndLeavesTheQuestionInView() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        for (language, line) in [(SnapshotLanguage.english, "GitHub limits reads until 16:20"), (.spanish, "GitHub limita las lecturas hasta las 16:20")] {
            let spanish = language == .spanish
            let question = try spanish ? Fixtures.spanishCard(Fixtures.questionID) : Fixtures.card(Fixtures.questionID)
            let home = try githubLimitHome(spanish: spanish)
            let store = try ScreenStores.triage(queue: [Fixtures.questionID], cards: [question], home: home)
            let window = try reader.open(height: 852, language: language) { Harness(store: store) }
            defer { window.isHidden = true }
            let said = try await reader.read(window)
            func frame(_ text: String) throws -> CGRect {
                try XCTUnwrap(ScreenReader.elements(in: window).first { ScreenReader.spoken($0).contains(text) }, "nothing says «\(text)»: \(said)").accessibilityFrame
            }
            let row = try frame(line), header = try frame(XCTUnwrap(store.queueTitle))
            XCTAssertGreaterThanOrEqual(row.minY, header.maxY, "the line is not under the header")
            XCTAssertLessThan(row.height, UIFont.preferredFont(forTextStyle: .footnote).lineHeight * 1.5, "the line takes more than one row")
            let card = try XCTUnwrap(ScreenStores.cardState(question).card)
            for text in [card.title] + card.actions.prefix(2).map({ $0.label.replacingOccurrences(of: "★ ", with: "") }) {
                let shown = try frame(text)
                XCTAssertTrue(shown.minY >= row.maxY && window.bounds.contains(shown), "«\(text)» is out of view: \(shown)")
            }
            let limit = try XCTUnwrap(home.status.githubLimit)
            assertReads(try await reader.read(width: row.width, height: 200, language: language, whole: true) { GitHubLimitBanner(limit) }, [line])
        }
    }

    func test_usageExhausted() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.card(Fixtures.questionID)], home: try exhaustedHome(in: 2 * 3600)
        )
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_usageExhausted_es() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.spanishCard(Fixtures.questionID)], home: try exhaustedHome(in: 2 * 3600, spanish: true)
        )
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_usageExhausted_pausedByUser() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.card(Fixtures.questionID)],
            home: try exhaustedHome(in: 5 * 3600, pausedByUser: true)
        )
        assertScreen(inWindow: true) { Harness(store: store) }
    }

    func test_usageExhausted_pausedByUser_es() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.spanishCard(Fixtures.questionID)],
            home: try exhaustedHome(in: 5 * 3600, pausedByUser: true, spanish: true)
        )
        assertScreen(language: .spanish, inWindow: true) { Harness(store: store) }
    }

    func test_usageExhausted_someMacsWithMinutesLeft() throws {
        let store = try ScreenStores.triage(
            queue: [Fixtures.questionID], cards: [try Fixtures.card(Fixtures.questionID)],
            home: try exhaustedHome(in: 25 * 60, macsExhausted: 2, macsTotal: 3)
        )
        assertScreen(inWindow: true) { Harness(store: store) }
    }
}

extension ViewDocument {
    fileprivate var firstCard: Card? {
        sections.flatMap(\.items).compactMap { item -> Card? in
            if case .card(let card) = item { card } else { nil }
        }.first
    }
}
