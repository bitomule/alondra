// implements: delivery-card
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import XCTest

/// A card read in full: its content, context and history, with the card's own actions pinned at
/// the bottom; a document opened by itself; the sheet that comments on a block.
@MainActor
final class CardDetailSnapshotTests: XCTestCase {
    override func setUp() async throws { ScreenStores.pinTime() }

    /// Drawn in the key window, where the floating Liquid Glass bar and its scroll edge exist; drawn
    /// outside one, the bar's glass and its safe area render nothing.
    private func assertDetail(
        _ store: StoreOf<CardDetailFeature>,
        language: SnapshotLanguage = .english,
        pixelPrecision: Float = 1,
        testName: String = #function,
        line: UInt = #line
    ) {
        assertScreen(language: language, inWindow: true, pixelPrecision: pixelPrecision, testName: testName, line: line) {
            ScreenFrame(height: 852) { CardDetailView(store: store) }
        }
    }

    private let plan = """
    # Release plan

    The beta goes out on Friday once the three checks below pass.

    - Build the archive on the release machine
    - Upload to TestFlight and wait for processing
    - Send the notes to the internal group

    | Step | Owner |
    | --- | --- |
    | Archive | Alondra |
    | Notes | You |

    Roll back by pulling the build if crash reports exceed the threshold.
    """

    private let planSpanish = """
    # Plan de publicación

    La beta sale el viernes cuando pasen las tres comprobaciones de abajo.

    - Generar el archivo en la máquina de publicación
    - Subirlo a TestFlight y esperar a que se procese
    - Enviar las notas al grupo interno

    | Paso | Responsable |
    | --- | --- |
    | Archivo | Alondra |
    | Notas | Tú |
    """

    private func fetchedPlan(spanish: Bool = false, edit: (inout CardDetailFeature.State) -> Void = { _ in }) throws
        -> StoreOf<CardDetailFeature> {
        let card = spanish ? try Fixtures.spanish(try Fixtures.planCard()) : try Fixtures.planCard()
        return ScreenStores.cardDetail(card) { state in
            state.contentDigest = "plan-digest"
            state.content = spanish ? planSpanish : plan
            edit(&state)
        }
    }

    // MARK: Loading

    func test_loading() {
        assertDetail(Store(initialState: CardDetailFeature.State(key: .card("c-1"))) { CardDetailFeature() })
    }

    func test_noLongerAvailable() {
        var state = CardDetailFeature.State(key: .card("c-1"))
        state.screen.phase = .missing
        assertDetail(ScreenStores.cardDetail(state: state))
    }

    // MARK: Each kind of card in full

    func test_decide() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.questionID))
        assertDetail(store)
    }

    func test_decide_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.spanishCard(Fixtures.questionID))
        assertDetail(store, language: .spanish)
    }

    // spec: phone-connection/saved-data/saved-line
    func test_connectingWithASavedCard() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.questionID))
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) {
            ScreenFrame(height: 852) { CardDetailView(store: store) }
                .environment(\.connectionState, .connecting)
                .environment(\.savedSince, since)
        }
    }

    // spec: phone-connection/saved-data/saved-line
    func test_connectedAndNotCaughtUp() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.questionID))
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) {
            ScreenFrame(height: 400) { CardDetailView(store: store) }
                .environment(\.connectionState, .connected(.irohRelay))
                .environment(\.savedSince, since)
        }
    }

    // spec: phone-connection/saved-data/saved-cards-look-saved
    func test_aSavedCardLooksSavedAndACurrentOneDoesNot() async throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.questionID))
        try await assertLooksSaved(under: "Choose the welcome copy") { ScreenFrame(height: 852) { CardDetailView(store: store) } }
    }

    /// An answer the phone could not save keeps the detail open with what was written and why.
    func test_anAnswerThatCouldNotBeSavedKeepsItsTextAndWhy() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.questionID)) {
            $0.reply = "Only if the title stays on one line"
            $0.actions.error = "Alondra couldn’t prepare this request."
        }
        assertDetail(store)
    }

    func test_anAnswerThatCouldNotBeSavedKeepsItsTextAndWhy_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.spanishCard(Fixtures.questionID)) {
            $0.reply = "Solo si el título cabe en una línea"
            $0.actions.error = "Alondra no ha podido preparar esta petición."
        }
        assertDetail(store, language: .spanish)
    }

    func test_aCardFromANewerDaemonAsksToUpdateForWhatItCannotUse() throws {
        // The label of each disabled glass action is drawn a few levels differently from one run to
        // the next: only the pixels of those labels move, by at most 6 of 255.
        assertDetail(ScreenStores.cardDetail(try Fixtures.newerDaemonCard()), pixelPrecision: glassTextPixelPrecision)
    }

    func test_aCardFromANewerDaemonAsksToUpdateForWhatItCannotUse_es() throws {
        assertDetail(ScreenStores.cardDetail(try Fixtures.newerDaemonCard(spanish: true)), language: .spanish, pixelPrecision: glassTextPixelPrecision)
    }

    private func formCard(spanish: Bool) throws -> StoreOf<CardDetailFeature> {
        let base = try Fixtures.document("card-elicitation-form-ios")
        let card = try RequestedFormCard.document(spanish ? try Fixtures.spanish(base) : base, spanish: spanish)
        return ScreenStores.cardDetail(card) { state in
            let form = state.subject?.card?.form
            state.form = form
            state.formValues = (form?.initialValues ?? [:]).merging(["email": .string("ana@example.com")]) { $1 }
        }
    }

    func test_anMCPServersForm() throws {
        assertDetail(try formCard(spanish: false))
    }

    func test_anMCPServersForm_es() throws {
        assertDetail(try formCard(spanish: true), language: .spanish)
    }

    func test_decideWithItsHistory() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.questionID).withHistory())
        assertDetail(store)
    }

    func test_authorize() throws {
        let store = ScreenStores.cardDetail(try Fixtures.authorizeCard())
        assertDetail(store)
    }

    func test_aPermissionShowsItsCommandWhileAQuestionKeepsItsOptionExplanations() throws {
        func content(_ document: ViewDocument) throws -> [String] {
            let store = ScreenStores.cardDetail(document)
            let subject = try XCTUnwrap(store.subject)
            return subject.sections.filter { $0.id == "content" }.flatMap(\.items).compactMap {
                if case .markdown(let markdown) = $0 { markdown.text } else { nil }
            }
        }
        XCTAssertEqual(try content(Fixtures.authorizeCard()), ["```\nalondra update --channel brew\n```"])
        XCTAssertEqual(try content(Fixtures.markdownCard()), [], "a card with only its need and why inherits no question content")
        let question = try content(Fixtures.card(Fixtures.questionID))
        XCTAssertTrue(question.contains("Ship the concise copy\n\nUse a short title and one explanatory sentence."))
        XCTAssertTrue(question.contains("Keep the warmer copy\n\nPreserve the more conversational explanation."))
    }

    func test_problem() throws {
        let store = ScreenStores.cardDetail(try Fixtures.problemCard())
        assertDetail(store)
    }

    func test_markdownInWhatTheCardNeedsAndWhy() throws {
        assertDetail(ScreenStores.cardDetail(try Fixtures.markdownCard()))
    }

    func test_know() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.informationID))
        assertDetail(store)
    }

    /// Send in the reply field of an orchestrator notice sends: no sheet with a second field opens.
    func test_orchestratorNoticeReplySent() async throws {
        let handoff = AsyncStream<Void>.makeStream()
        let store = ScreenStores.cardDetailWithHandoff(try Fixtures.orchestratorNotice(),
            onHandOff: { handoff.continuation.yield(()) })
        store.send(.replyChanged("Stop the Lumo node, it can wait"))
        let reply = try XCTUnwrap(store.subject?.replyAction)
        let send = store.send(.actionTapped(reply))
        await send.finish()
        handoff.continuation.finish()
        var events = handoff.stream.makeAsyncIterator()
        let handedOff: Void? = await events.next()
        XCTAssertNotNil(handedOff, "capture starts after the real sent reducer reaches its dismissal handoff")
        XCTAssertNil(store.composition)
        XCTAssertEqual(store.reply, "")
        XCTAssertEqual(store.actions.stamp, reply.stamp ?? String(localized: "Sent"))
        assertDetail(store)
    }

    func test_knowWithACommandInItsBody_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-know-command-es") { _ in })
        assertDetail(store, language: .spanish)
    }

    func test_codexCutTheTurnThreeTimes() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-codex-cut") { _ in })
        assertDetail(store)
    }

    func test_codexCutTheTurnThreeTimes_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-codex-cut-es") { _ in })
        assertDetail(store, language: .spanish)
    }

    // MARK: How a request of the user ended, written by Alondra

    func test_outcomeAnswer() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-outcome-answer") { _ in })
        assertDetail(store)
    }

    func test_outcomeAnswer_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-outcome-answer-es") { _ in })
        assertDetail(store, language: .spanish)
    }

    func test_outcomeDone() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-outcome-done") { _ in })
        assertDetail(store)
    }

    func test_outcomeDone_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-outcome-done-es") { _ in })
        assertDetail(store, language: .spanish)
    }

    func test_outcomeTasks() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-outcome-tasks") { _ in })
        assertDetail(store)
    }

    func test_outcomeTasks_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-outcome-tasks-es") { _ in })
        assertDetail(store, language: .spanish)
    }

    func test_pullRequestHeldBackByAnotherCard() throws {
        let store = ScreenStores.cardDetail(try Fixtures.card(Fixtures.pullRequestID))
        assertDetail(store)
    }

    func test_pullRequestReadyToMerge() throws {
        let store = ScreenStores.cardDetail(try Fixtures.unblocked(try Fixtures.card(Fixtures.pullRequestID)))
        assertDetail(store)
    }

    /// A daemon from before the diff was dropped still sends its section: the detail leaves it out.
    func test_pullRequestFromAnOlderDaemonLeavesItsChangesOut() throws {
        let card = try Fixtures.document("card-pr") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            sections.removeAll { $0["id"] as? String == "diff" }
            sections.insert(["id": "diff", "title": "Changes", "collapsed": false, "items": [[
                "type": "content_ref", "kind": "diff", "title": "Changes", "size": 120, "digest": "abcdef12",
                "fetch": "/pull-requests/github.com%2Fexample%2Frepo%2312/diff", "commentable": false,
            ]]], at: 1)
            object["sections"] = sections
        }
        assertDetail(ScreenStores.cardDetail(card))
    }

    func test_pullRequestReadyToMerge_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.spanishCard(Fixtures.pullRequestID))
        assertDetail(store, language: .spanish)
    }

    func test_onePullRequestOfTwoOnItsOwnCard_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-two-prs-es"))
        assertDetail(store, language: .spanish)
    }

    func test_theOtherPullRequestOnItsOwnCard_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.document("card-two-prs-other-es"))
        assertDetail(store, language: .spanish)
    }

    // MARK: A merge GitHub does not allow yet

    func test_aMergeGitHubDoesNotAllowYetIsDisabledAndSaysWhy() throws {
        assertDetail(ScreenStores.cardDetail(try Fixtures.document("card-merge-blocked")))
    }

    func test_aMergeGitHubDoesNotAllowYetIsDisabledAndSaysWhy_es() throws {
        assertDetail(ScreenStores.cardDetail(try Fixtures.document("card-merge-blocked-es")), language: .spanish)
    }

    // MARK: A final delivery held to its approved plan

    func test_deliveryWithItsApprovedPlan() throws {
        let store = ScreenStores.cardDetail(try Fixtures.unblocked(try Fixtures.document("card-delivery-checklist")))
        assertDetail(store)
    }

    func test_deliveryWithItsApprovedPlan_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.spanish(try Fixtures.unblocked(try Fixtures.document("card-delivery-checklist-es"))))
        assertDetail(store, language: .spanish)
    }

    // MARK: The cards of a stack of pull requests

    // spec: delivery-card/stack-cards/stack-cards-in-every-client
    func test_stackCard1_es() async throws { try await assertStackCard(ClientScreenTexts.stack[0]) }
    // spec: delivery-card/stack-cards/stack-cards-in-every-client
    func test_stackCard2_es() async throws { try await assertStackCard(ClientScreenTexts.stack[1]) }
    // spec: delivery-card/stack-cards/stack-cards-in-every-client
    func test_stackCard3_es() async throws { try await assertStackCard(ClientScreenTexts.stack[2]) }

    private func assertStackCard(_ card: ClientScreenTexts.StackCard, testName: String = #function, line: UInt = #line) async throws {
        let store = ScreenStores.cardDetail(try Fixtures.document(card.name))
        assertScreen([.light], language: .spanish, inWindow: true, testName: testName, line: line) {
            ScreenFrame(height: 852) { CardDetailView(store: store) }
        }
        let reader = try ScreenReader()
        defer { reader.stop() }
        let texts = DrawnTexts()
        let window = try reader.open(language: .spanish) { ScreenFrame(height: 4000) { CardDetailView(store: store) }.watched(by: texts) }
        defer { window.isHidden = true }
        assertReads(try await reader.read(window), card.reads, line: line)
        texts.assertWhole("in \(card.name)", line: line)
        let merges = ScreenReader.elements(in: window).filter { element in
            let label = element.accessibilityLabel ?? ""
            return element.accessibilityTraits.contains(.button) && label != ClientScreenTexts.leave && label.lowercased().contains("merge")
        }
        XCTAssertEqual(merges.map { $0.accessibilityLabel ?? "" }, [card.merge].compactMap(\.self), line: line)
        XCTAssertFalse(merges.contains { $0.accessibilityTraits.contains(.notEnabled) }, "its merge button cannot be pressed", line: line)
    }

    // MARK: A final delivery with its specs

    func test_deliveryWithItsSpecs() async throws {
        let document = try Fixtures.document("card-delivery-specs")
        await drawDiagrams(of: document)
        assertWholeCard(document, language: .english)
    }

    func test_deliveryWithItsSpecs_es() async throws {
        let document = try Fixtures.document("card-delivery-specs-es")
        await drawDiagrams(of: document)
        assertWholeCard(document, language: .spanish)
    }

    private func assertWholeCard(_ document: ViewDocument, language: SnapshotLanguage, testName: String = #function, line: UInt = #line) {
        let store = ScreenStores.cardDetail(document)
        assertScreen([.light, .dark], language: language, inWindow: true, testName: testName, line: line) {
            ScreenFrame(height: 2600) { CardDetailView(store: store) }
        }
    }

    // MARK: A research that ends in a plan card, or in a report that is only seen

    /// The screen reads the plan a card carries when it loads; the store starts already loaded.
    private func proposedPlan(_ document: ViewDocument) -> StoreOf<CardDetailFeature> {
        ScreenStores.cardDetail(document) { state in
            state.content = document.sections.lazy.flatMap(\.items).compactMap { item -> String? in
                if case .markdown(let markdown) = item, markdown.commentable { markdown.text } else { nil }
            }.first
        }
    }

    func test_deliveryThatProposesAPlan() throws {
        assertDetail(proposedPlan(try Fixtures.unblocked(try Fixtures.document("card-delivery-plan"))))
    }

    func test_deliveryThatProposesAPlan_es() throws {
        assertDetail(proposedPlan(try Fixtures.spanish(try Fixtures.unblocked(try Fixtures.document("card-delivery-plan-es")))), language: .spanish)
    }

    func test_reportAlone() throws {
        let store = ScreenStores.cardDetail(try Fixtures.unblocked(try Fixtures.document("card-delivery-report")))
        assertDetail(store)
    }

    func test_reportAlone_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.spanish(try Fixtures.unblocked(try Fixtures.document("card-delivery-report-es"))))
        assertDetail(store, language: .spanish)
    }

    func test_secretCard_saysWhereTheValueGoes() throws {
        let store = ScreenStores.cardDetail(try Fixtures.unblocked(try Fixtures.document("card-secret")))
        assertDetail(store)
    }

    func test_secretCard_saysWhereTheValueGoes_es() throws {
        let store = ScreenStores.cardDetail(try Fixtures.spanish(try Fixtures.unblocked(try Fixtures.document("card-secret-es"))))
        assertDetail(store, language: .spanish)
    }

    func test_cardWithItsDocuments() throws {
        assertDetail(proposedPlan(try Fixtures.unblocked(try Fixtures.document("card-documents"))))
    }

    func test_cardWithItsDocuments_es() throws {
        assertDetail(proposedPlan(try Fixtures.spanish(try Fixtures.unblocked(try Fixtures.document("card-documents-es")))), language: .spanish)
    }

    // MARK: A plan to comment on

    func test_plan() throws {
        let store = try fetchedPlan()
        assertDetail(store)
    }

    func test_planWithComments() throws {
        let store = try fetchedPlan { state in
            for block in state.blocks.filter(\.isCommentable).prefix(2) {
                state.comments[block.anchor] = ActionComment(
                    anchor: block.anchor, text: "Say which simulator", quote: block.plainText
                )
            }
            state.reply = "Looks right overall."
        }
        assertDetail(store)
    }

    func test_planWithComments_es() throws {
        let store = try fetchedPlan(spanish: true) { state in
            if let block = state.blocks.first(where: \.isCommentable) {
                state.comments[block.anchor] = ActionComment(
                    anchor: block.anchor, text: "Indica el simulador", quote: block.plainText
                )
            }
        }
        assertDetail(store, language: .spanish)
    }

    func test_planFetching() throws {
        let store = ScreenStores.cardDetail(try Fixtures.planCard()) { $0.contentDigest = "plan-digest" }
        assertDetail(store)
    }

    func test_planThatCouldNotBeFetched() throws {
        let store = ScreenStores.cardDetail(try Fixtures.planCard()) { state in
            state.contentDigest = "plan-digest"
            state.contentFailed = true
        }
        assertDetail(store)
    }

    // MARK: A plan Claude Code holds, annotated

    private func heldPlan(annotating count: Int, spanish: Bool = false, edit: (inout CardDetailFeature.State) -> Void = { _ in }) throws
        -> StoreOf<CardDetailFeature> {
        let text = spanish ? planSpanish : plan
        let card = try Fixtures.heldPlanCard(text: text)
        return ScreenStores.cardDetail(spanish ? try Fixtures.spanish(card) : card) { state in
            state.content = text
            let notes = spanish ? ["Indica el simulador", "¿Quién aprueba las notas?"] : ["Say which simulator", "Who approves the notes?"]
            for (block, note) in zip(state.blocks.filter(\.isCommentable).dropFirst(), notes).prefix(count) {
                state.comments[block.anchor] = ActionComment(anchor: block.anchor, text: note, quote: block.plainText)
            }
            edit(&state)
        }
    }

    // spec: card-reading/plan-detail/the-hint-on-how-to-ask-for-a-change-stays-with-the-buttons
    func testTheHintOnHowToAskForAChangeIsSaidOnceWithTheButtons() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let store = try SpecMapScreens.card(SpecMapMac())
        let said = try await reader.read { ScreenFrame(height: 4000) { CardDetailView(store: store) } }
        let hint = "Tap a block to request a change"
        XCTAssertEqual(said.filter { $0.contains(hint) }.count, 1, "\(said)")
        assertSays(said, ["Specs and scenarios", hint, "Approve"])
    }

    // spec: card-reading/plan-detail/nothing-is-said-twice
    // spec: card-reading/plan-detail/the-details-are-folded-under-their-own-headings
    func testAnOpenedPlanFoldsItsDetailsAndSaysEachThingOnce() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let document = try Fixtures.document("card-plan-story")
        let store = ScreenStores.cardDetail(document) { state in
            state.content = document.sections.flatMap(\.items).compactMap { item -> String? in
                if case .markdown(let markdown) = item, markdown.commentable { markdown.text } else { nil }
            }.joined(separator: "\n\n")
        }
        let screen = { ScreenFrame(height: 4000) { CardDetailView(store: store) } }
        let folded = try await reader.read(screen)
        assertSays(folded, ["Measure it", "How", "Limits"])
        assertNeverSays(folded, ["With one walk of the text.", "Nothing else changes"])
        let how = try await reader.read(opening: ["How"], screen)
        assertSays(how, ["With one walk of the text."])
        assertNeverSays(how, ["Nothing else changes"])
        let whole = try await reader.read(opening: ["How", "Limits"], screen).joined(separator: "\n")
        for said in ["Long code is shown shortened.", "Today it opens blank.", "Long means over 100 lines", "The card shows 30 lines",
                     "Shorten long code", "Measure it", "With one walk of the text.", "Nothing else changes", "What I chose without asking you", "What will be done"] {
            XCTAssertEqual(whole.lowercased().components(separatedBy: said.lowercased()).count - 1, 1, "«\(said)»: \(whole)")
        }
    }

    // spec: delivery-card/folded-parts/a-folded-part-opens-in-every-client
    func testAFoldedSpecsPartOpensWithItsRowsAndTheButtonToTheSpecs() async throws {
        let reader = try ScreenReader()
        defer { reader.stop() }
        let store = ScreenStores.cardDetail(try Fixtures.document("card-delivery-folded"))
        let screen = { ScreenFrame(height: 4000) { CardDetailView(store: store) } }
        let folded = try await reader.read(screen)
        assertNeverSays(folded, ["billing.refunds", "See the specs"])
        let opened = try await reader.read(opening: ["Specs · 26 validated"], screen)
        assertSays(opened, ["billing.partial", "billing.refunds", "See the specs"])
        assertSays(opened, ["Specs · 26 validated"])
    }

    func test_heldPlan() throws {
        assertDetail(try heldPlan(annotating: 0))
    }

    func test_heldPlanWithTwoAnnotations() throws {
        assertDetail(try heldPlan(annotating: 2))
    }

    func test_heldPlanWithTwoAnnotations_es() throws {
        assertDetail(try heldPlan(annotating: 2, spanish: true), language: .spanish)
    }

    // MARK: A document opened by itself

    func test_documentFetching() throws {
        let store = ScreenStores.cardDetail(try Fixtures.documentRevision()) { state in
            state.contentDigest = "digest-1"
        }
        assertDetail(store)
    }

    func test_document() throws {
        let store = ScreenStores.cardDetail(try Fixtures.documentRevision()) { state in
            state.contentDigest = "digest-1"
            state.content = plan
        }
        assertDetail(store)
    }

    // MARK: Commenting

    func test_commentSheet() throws {
        let store = try fetchedPlan { state in
            let block = state.blocks.first(where: \.isCommentable)!
            state.composing = CardDetailFeature.Composing(
                anchor: block.anchor, quote: block.plainText, text: "Which simulator was it?"
            )
        }
        let composing = store.withState { $0.composing! }
        assertVariants { NavigationStack { CommentSheet(store: store, composing: composing) }.frame(height: 560) }
    }
}
