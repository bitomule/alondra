import AlondraAttachments
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import Foundation
import XCTest

final class CardDetailFeatureTests: XCTestCase {
    private let planText = "# Plan\n\nBuild the form first.\n\nWire the sheet after."

    @MainActor
    private func store(
        _ document: ViewDocument, feed: FeedStub = FeedStub(),
        content: (@Sendable (ContentRef) async throws -> String)? = nil,
        dismissed: LockIsolated<Int> = LockIsolated(0)
    ) -> TestStoreOf<CardDetailFeature> {
        var state = CardDetailFeature.State(key: ViewKey(rawValue: document.key))
        state.screen.document = document
        state.screen.phase = .loaded
        state.actions.dataEpoch = document.dataEpoch
        let store = TestStore(initialState: state) {
            CombineReducers {
                CardDetailFeature()
                Reduce { _, action in
                    if case .delegate(.handOff(let request)) = action { feed.deliver(request) }
                    return .none
                }
            }
        } withDependencies: {
            $0.viewsClient.observe = feed.observe
            $0.viewsClient.perform = feed.perform()
            if let content {
                $0.viewsClient.fetchContent = content
            }
            $0.dismiss = DismissEffect { dismissed.withValue { $0 += 1 } }
        }
        store.exhaustivity = .off
        return store
    }

    /// The plan card with its text fetched, ready to be commented.
    @MainActor
    private func planStore(feed: FeedStub = FeedStub(), dismissed: LockIsolated<Int> = LockIsolated(0)) async throws
        -> TestStoreOf<CardDetailFeature> {
        let plan = try Fixtures.planCard()
        let text = planText
        let store = store(plan, feed: feed, content: { _ in text }, dismissed: dismissed)
        await store.send(.screen(.loaded(plan)))
        await store.skipReceivedActions()
        return store
    }

    private func labels(_ store: TestStoreOf<CardDetailFeature>) -> [String] {
        store.state.subject?.buttons.map(\.label) ?? []
    }

    // MARK: What the detail shows

    @MainActor
    func testACardSettledElsewhereClosesSayingWhyInsteadOfShowingIt() async throws {
        let dismissed = LockIsolated(0)
        let store = store(try Fixtures.card(Fixtures.questionID), dismissed: dismissed)
        let settled = try Fixtures.document("card-settled-ios-es")
        await store.send(.screen(.loaded(settled)))
        await store.receive(\.delegate.settled, "Ya respondida")
        await store.finish()
        XCTAssertEqual(dismissed.value, 1)
        XCTAssertEqual(DetailRoute.Action.cardDetail(.delegate(.settled("Ya respondida"))).delegate, .completed("Ya respondida"))
    }

    @MainActor
    func testAnActionTheServerHoldsBackCannotBePressedAndSendsNothing() async throws {
        let feed = FeedStub()
        let document = try Fixtures.document("pull-request-ios", edit: { object in
            var bar = items(of: "actions", in: object)
            var actions = bar[0]["actions"] as? [[String: Any]] ?? []
            for index in actions.indices where (actions[index]["id"] as? String)?.hasPrefix("merge:") == true {
                actions[index]["enabled"] = false
                actions[index]["disabled_reason"] = "Answer the open question first"
            }
            bar[0]["actions"] = actions
            replaceItems(of: "actions", in: &object, with: bar)
        })
        let store = store(document, feed: feed)
        let merge = try XCTUnwrap(store.state.subject?.allActions.first { $0.id?.hasPrefix("merge:") == true })
        XCTAssertFalse(merge.enabled)
        XCTAssertFalse(store.state.isSendable(merge), "the button is drawn disabled, with its reason under it")

        await store.send(.actionTapped(merge))
        await store.skipReceivedActions(strict: false)
        XCTAssertNil(store.state.actions.action)
        XCTAssertEqual(feed.requests, [])
    }

    @MainActor
    func testTheDetailHasTheCardsActionsAndItsReplyAndTheServersSectionsInOrder() async throws {
        let store = store(try Fixtures.card(Fixtures.questionID))
        let subject = try XCTUnwrap(store.state.subject)

        XCTAssertEqual(subject.title, "Choose the welcome copy")
        XCTAssertEqual(subject.card?.kind, .decide)
        XCTAssertEqual(subject.sections.map(\.id), ["content", "context"])
        XCTAssertEqual(labels(store), ["★ Ship the concise copy", "Keep the warmer copy"])
        XCTAssertEqual(subject.menu, [])
        XCTAssertEqual(subject.replyAction?.id, "reply:\(Fixtures.questionID)@1")
    }

    @MainActor
    func testAPullRequestCardShowsNoChanges() async throws {
        let store = store(try Fixtures.card(Fixtures.pullRequestID))

        XCTAssertEqual(store.state.subject?.sections.map(\.id), ["checks", "context"])
        XCTAssertEqual(store.state.subject?.title, "Review the beta candidate")
    }

    @MainActor
    func testAnOlderDaemonsDiffSectionIsLeftOutAndNeverFetched() async throws {
        let card = try Fixtures.document("card-pr") { object in
            var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
            sections.removeAll { $0["id"] as? String == "diff" }
            sections.insert(["id": "diff", "title": "Changes", "collapsed": false, "items": [[
                "type": "content_ref", "kind": "diff", "title": "Changes", "size": 120, "digest": "abcdef12",
                "fetch": "/pull-requests/github.com%2Fexample%2Frepo%2312/diff", "commentable": false,
            ]]], at: 1)
            object["sections"] = sections
        }
        let fetched = LockIsolated<[String]>([])
        let store = store(card, content: { reference in
            fetched.withValue { $0.append(reference.fetch) }
            return "diff --git a/a.swift b/a.swift\n"
        })

        await store.send(.screen(.loaded(card)))
        await store.finish()

        XCTAssertEqual(store.state.subject?.sections.map(\.id), ["checks", "context"])
        XCTAssertEqual(fetched.value, [])
    }

    @MainActor
    func testTheDetailOffersNoActionTheCardDoesNot() async throws {
        let card = try Fixtures.card(Fixtures.pullRequestID)
        let store = store(card)
        let onTheCard = card.sections.flatMap(\.items).compactMap { item -> Card? in
            if case .card(let card) = item { card } else { nil }
        }.first
        XCTAssertEqual(store.state.subject?.allActions.map(\.label),
                       ((onTheCard?.actions.prefix(3).map(\.label) ?? []) + (onTheCard?.more.map(\.label) ?? []) + ["Request changes"]))
    }

    // MARK: Block comments

    @MainActor
    func testACommentIsKeptPerBlockAndAnEmptyOneRemovesIt() async throws {
        let store = try await planStore()
        let block = try XCTUnwrap(store.state.blocks.first { $0.isCommentable })

        await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
        XCTAssertEqual(store.state.composing?.text, "")
        await store.send(.composingChanged("  Needs a number  "))
        await store.send(.commentSaved)
        XCTAssertNil(store.state.composing)
        XCTAssertEqual(store.state.comments[block.anchor]?.text, "Needs a number")
        XCTAssertEqual(store.state.comments[block.anchor]?.quote, block.plainText)

        await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
        XCTAssertEqual(store.state.composing?.text, "Needs a number", "editing starts from the saved comment")
        await store.send(.composingChanged("   "))
        await store.send(.commentSaved)
        XCTAssertNil(store.state.comments[block.anchor])
    }

    @MainActor
    func testDeletingAndCancellingACommentLeaveTheRestAlone() async throws {
        let store = try await planStore()
        let blocks = store.state.blocks.filter(\.isCommentable)
        let first = try XCTUnwrap(blocks.first), second = try XCTUnwrap(blocks.dropFirst().first)
        for block in [first, second] {
            await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
            await store.send(.composingChanged("note on \(block.plainText)"))
            await store.send(.commentSaved)
        }

        await store.send(.blockTapped(anchor: first.anchor, quote: first.plainText))
        await store.send(.commentDeleted)
        XCTAssertEqual(Set(store.state.comments.keys), [second.anchor])

        await store.send(.blockTapped(anchor: second.anchor, quote: second.plainText))
        await store.send(.composingChanged("something else"))
        await store.send(.commentCancelled)
        XCTAssertEqual(store.state.comments[second.anchor]?.text, "note on \(second.plainText)")
    }

    // MARK: A plan Claude Code holds, carried inside the card

    @MainActor
    private func heldPlanStore(feed: FeedStub = FeedStub()) async throws -> TestStoreOf<CardDetailFeature> {
        let plan = try Fixtures.heldPlanCard(text: planText)
        let store = store(plan, feed: feed, content: { _ in XCTFail("a held plan is not fetched"); return "" })
        await store.send(.screen(.loaded(plan)))
        return store
    }

    @MainActor
    func testAHeldPlansTextIsTheCardsOwnAndCanBeCommented() async throws {
        let store = try await heldPlanStore()

        XCTAssertEqual(store.state.markdown, planText)
        XCTAssertNil(store.state.contentDigest)
        XCTAssertTrue(store.state.canComment)
        XCTAssertFalse(store.state.blocks.filter(\.isCommentable).isEmpty)
    }

    @MainActor
    func testAnAnnotationOnAHeldPlanCanBeAddedThenRemoved() async throws {
        let store = try await heldPlanStore()
        let block = try XCTUnwrap(store.state.blocks.first { $0.plainText.hasPrefix("Build the form") })

        await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
        await store.send(.composingChanged("Which form?"))
        await store.send(.commentSaved)
        XCTAssertEqual(store.state.feedback.map(\.text), ["Which form?"])

        await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
        await store.send(.commentDeleted)
        XCTAssertTrue(store.state.feedback.isEmpty)
        XCTAssertFalse(store.state.hasFeedback)
    }

    @MainActor
    func testRequestingChangesOnAHeldPlanSendsEveryAnnotationWithTheBlockItIsAbout() async throws {
        let feed = FeedStub()
        let store = try await heldPlanStore(feed: feed)
        let blocks = store.state.blocks.filter(\.isCommentable)
        let first = try XCTUnwrap(blocks.first), last = try XCTUnwrap(blocks.last)
        for block in [last, first] {
            await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
            await store.send(.composingChanged("note on \(block.plainText)"))
            await store.send(.commentSaved)
        }
        let changes = try XCTUnwrap(store.state.subject?.replyAction)

        await store.send(.actionTapped(changes))
        await store.skipReceivedActions()

        let comments = try XCTUnwrap(feed.requests.first?.input.comments)
        XCTAssertEqual(comments.map(\.anchor), [first.anchor, last.anchor])
        XCTAssertEqual(comments.map(\.quote), [first.plainText, last.plainText])
    }

    // spec: card-reading/plan-detail/a-change-is-asked-for-on-any-part-of-the-plan [unit]
    @MainActor
    func testACommentOnAnyPartOfAPlanIsSentWithTheWordsItWasWrittenOn() async throws {
        let feed = FeedStub()
        let parts = ["Long code is shown shortened.", "- Long means over 100 lines", "- [ ] Shorten long code", "With one walk of the text."]
        let plan = try Fixtures.partedPlanCard(parts: parts)
        let store = store(plan, feed: feed, content: { _ in XCTFail("a held plan is not fetched"); return "" })
        await store.send(.screen(.loaded(plan)))
        let written = ["Long means over 100 lines", "Shorten long code", "With one walk of the text."]
        for words in written {
            let block = try XCTUnwrap(store.state.blocks.first { $0.isCommentable && $0.plainText.contains(words) }, words)
            await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
            await store.send(.composingChanged("On \(words)"))
            await store.send(.commentSaved)
        }

        await store.send(.actionTapped(try XCTUnwrap(store.state.subject?.replyAction)))
        await store.skipReceivedActions()

        let comments = try XCTUnwrap(feed.requests.first?.input.comments)
        XCTAssertEqual(comments.map(\.text), written.map { "On \($0)" })
        for (comment, words) in zip(comments, written) { XCTAssert(comment.quote?.contains(words) == true, "\(comment)") }
    }

    // MARK: Sending

    @MainActor
    func testRequestingChangesIsDisabledUntilThereIsFeedbackThenSendsTheCommentsInReadingOrder() async throws {
        let feed = FeedStub()
        let dismissed = LockIsolated(0)
        let store = try await planStore(feed: feed, dismissed: dismissed)
        let changes = try XCTUnwrap(store.state.subject?.replyAction)
        XCTAssertEqual(changes.id?.hasPrefix("changes:"), true, "the plan's field requests changes")
        XCTAssertFalse(store.state.isSendable(changes))
        await store.send(.actionTapped(changes))
        XCTAssertEqual(feed.requests, [], "nothing to send yet")

        let blocks = store.state.blocks.filter(\.isCommentable)
        let first = try XCTUnwrap(blocks.first), last = try XCTUnwrap(blocks.last)
        for block in [last, first] {
            await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
            await store.send(.composingChanged("note on \(block.plainText)"))
            await store.send(.commentSaved)
        }
        await store.send(.replyChanged("Overall: good"))
        XCTAssertTrue(store.state.isSendable(changes))
        await store.send(.actionTapped(changes))
        await store.skipReceivedActions()

        let request = try XCTUnwrap(feed.requests.first)
        XCTAssertEqual(request.actionId, changes.id)
        XCTAssertEqual(request.input.comments?.map(\.anchor), [first.anchor, last.anchor])
        XCTAssertEqual(request.input.text, "Overall: good")
        XCTAssertEqual(dismissed.value, 1, "the detail closes as it sends")
        XCTAssertTrue(store.state.comments.isEmpty)
        XCTAssertEqual(store.state.reply, "")
    }

    @MainActor
    func testAReviewSendsExactlyEveryCommentAsItIsWhenSentAndOpensEmptyAfterwards() async throws {
        let feed = FeedStub()
        let store = try await planStore(feed: feed)
        let changes = try XCTUnwrap(store.state.subject?.replyAction)
        let blocks = store.state.blocks.filter(\.isCommentable)
        XCTAssertGreaterThanOrEqual(blocks.count, 2)
        for block in blocks {
            await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
            await store.send(.composingChanged("first thought on \(block.plainText)"))
            await store.send(.commentSaved)
        }
        let edited = try XCTUnwrap(blocks.first)
        await store.send(.blockTapped(anchor: edited.anchor, quote: edited.plainText))
        await store.send(.composingChanged("what I mean now"))
        await store.send(.commentSaved)
        await store.send(.replyChanged("Overall"))
        await store.send(.replyChanged("Overall: ship it"))

        await store.send(.actionTapped(changes))
        await store.skipReceivedActions()

        let request = try XCTUnwrap(feed.requests.first)
        XCTAssertEqual(request.input.comments?.map(\.anchor), blocks.map(\.anchor), "every comment goes")
        XCTAssertEqual(request.input.comments?.map(\.text),
                       ["what I mean now"] + blocks.dropFirst().map { "first thought on \($0.plainText)" })
        XCTAssertEqual(request.input.text, "Overall: ship it")

        XCTAssertTrue(store.state.comments.isEmpty, "the detail keeps nothing after sending")
        XCTAssertEqual(store.state.reply, "")
        let reopened = try await planStore()
        XCTAssertTrue(reopened.state.comments.isEmpty)
        XCTAssertEqual(reopened.state.reply, "", "the same card opened again starts empty")
        await reopened.send(.blockTapped(anchor: edited.anchor, quote: edited.plainText))
        XCTAssertEqual(reopened.state.composing?.text, "", "a comment field opens empty")
    }

    @MainActor
    func testBlockCommentsAloneSatisfyAChangeRequestThatRequiresText() async throws {
        let feed = FeedStub()
        let store = try await planStore(feed: feed)
        let changes = try XCTUnwrap(store.state.subject?.replyAction)
        guard case .text(_, let required, _, _) = changes.input else { return XCTFail("the server asks for text") }
        XCTAssertTrue(required)
        let block = try XCTUnwrap(store.state.blocks.first { $0.isCommentable })
        await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
        await store.send(.composingChanged("Needs a number"))
        await store.send(.commentSaved)

        await store.send(.actionTapped(changes))
        await store.skipReceivedActions()
        XCTAssertEqual(feed.requests.first?.input.comments?.map(\.text), ["Needs a number"])
        XCTAssertNil(feed.requests.first?.input.text.flatMap { $0.isEmpty ? nil : $0 })
    }

    @MainActor
    func testApprovingNeedsNoFeedbackAndClosesTheDetail() async throws {
        let feed = FeedStub()
        let dismissed = LockIsolated(0)
        let store = try await planStore(feed: feed, dismissed: dismissed)
        let approve = try XCTUnwrap(store.state.subject?.buttons.first { $0.id?.hasPrefix("accept:") == true })

        await store.send(.actionTapped(approve))
        await store.skipReceivedActions()
        XCTAssertEqual(feed.requests.map(\.actionId), [approve.id])
        XCTAssertEqual(dismissed.value, 1)
    }

    @MainActor
    func testSendingLeavesAtOnceAndHandsTheRequestToTheAppWithoutWaitingForTheDaemon() async throws {
        let dismissed = LockIsolated(0)
        let performed = LockIsolated(0)
        let plan = try Fixtures.planCard()
        var state = CardDetailFeature.State(key: .card("plan-1"))
        state.screen.document = plan
        state.content = planText
        state.contentDigest = "plan-digest"
        let store = TestStore(initialState: state) { CardDetailFeature() } withDependencies: {
            $0.viewsClient.perform = { _ in
                performed.withValue { $0 += 1 }
                throw CancellationError()
            }
            $0.dismiss = DismissEffect { dismissed.withValue { $0 += 1 } }
        }
        store.exhaustivity = .off
        let block = try XCTUnwrap(store.state.blocks.first { $0.isCommentable })
        await store.send(.blockTapped(anchor: block.anchor, quote: block.plainText))
        await store.send(.composingChanged("keep me"))
        await store.send(.commentSaved)
        let changes = try XCTUnwrap(store.state.subject?.replyAction)

        await store.send(.actionTapped(changes))
        await store.receive(\.actions.sent)
        await store.receive(\.delegate.handOff)
        await store.finish()
        XCTAssertEqual(dismissed.value, 1)
        XCTAssertEqual(performed.value, 0, "the app delivers it; the detail never waits for the daemon")
        XCTAssertTrue(store.state.comments.isEmpty)
    }

    /// The detail emptied its field as the answer was tapped, before anything kept it on the phone.
    @MainActor
    func testTheDetailKeepsItsTextUntilTheAnswerIsSavedOnThePhoneAndHandsOffWhatWasSaved() async throws {
        let gate = Gate()
        let dismissed = LockIsolated(0)
        let handedOff = LockIsolated<[ActionRequest]>([])
        let card = try Fixtures.card(Fixtures.questionID)
        var state = CardDetailFeature.State(key: ViewKey(rawValue: card.key))
        state.screen.document = card
        state.screen.phase = .loaded
        state.actions.dataEpoch = card.dataEpoch
        let store = TestStore(initialState: state) {
            CombineReducers {
                CardDetailFeature()
                Reduce { _, action in
                    if case .delegate(.handOff(let request)) = action { handedOff.withValue { $0.append(request) } }
                    return .none
                }
            }
        } withDependencies: {
            $0.viewsClient.prepare = { request in
                await gate.wait()
                return ActionRequest(commandId: "saved-on-the-phone", dataEpoch: request.dataEpoch, client: request.client, lang: request.lang,
                                     actionId: request.actionId, optionId: request.optionId, input: request.input, resolvesCard: request.resolvesItsCard)
            }
            $0.dismiss = DismissEffect { dismissed.withValue { $0 += 1 } }
        }
        store.exhaustivity = .off
        let reply = try XCTUnwrap(store.state.subject?.replyAction)
        await store.send(.replyChanged("Concise, but keep the greeting"))

        await store.send(.actionTapped(reply))
        await Task.megaYield()
        XCTAssertEqual(store.state.reply, "Concise, but keep the greeting", "nothing is cleared before the phone keeps it")
        XCTAssertEqual(dismissed.value, 0)
        XCTAssertTrue(handedOff.value.isEmpty)

        await gate.open()
        await store.receive(\.actions.sent)
        await store.skipReceivedActions()
        XCTAssertEqual(handedOff.value.map(\.commandId), ["saved-on-the-phone"])
        XCTAssertEqual(handedOff.value.first?.input.text, "Concise, but keep the greeting")
        XCTAssertEqual(store.state.reply, "")
        XCTAssertEqual(dismissed.value, 1)
    }

    @MainActor
    func testAnAnswerThatCannotBeSavedOnThePhoneKeepsTheDetailOpenWithItsTextAndTheError() async throws {
        let dismissed = LockIsolated(0)
        let feed = FeedStub()
        let store = store(try Fixtures.card(Fixtures.questionID), feed: feed, dismissed: dismissed)
        store.dependencies.viewsClient.prepare = { _ in throw FeedError.commandIdentityConflict }
        let reply = try XCTUnwrap(store.state.subject?.replyAction)
        await store.send(.replyChanged("Concise, but keep the greeting"))

        await store.send(.actionTapped(reply))
        await store.receive(\.actions.undelivered)
        await store.skipReceivedActions()
        XCTAssertEqual(dismissed.value, 0, "the detail stays open")
        XCTAssertEqual(feed.requests, [], "nothing was handed off")
        XCTAssertEqual(store.state.reply, "Concise, but keep the greeting")
        XCTAssertEqual(store.state.actions.error, "Alondra couldn’t prepare this request.")
        XCTAssertFalse(store.state.actions.inFlight, "it can be sent again")
    }

    @MainActor
    func testAnOptionButtonAnswersWithItsOptionID() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.card(Fixtures.questionID), feed: feed)
        let warm = try XCTUnwrap(store.state.subject?.buttons.last)

        await store.send(.actionTapped(warm))
        await store.skipReceivedActions()
        XCTAssertEqual(feed.requests.first?.optionId, "warm")
        XCTAssertEqual(feed.requests.count, 1)
    }

    @MainActor
    func testTheReplyFieldSendsItsTextToTheNodeAndIsEmptyUntilThereIsSome() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.card(Fixtures.questionID), feed: feed)
        let reply = try XCTUnwrap(store.state.subject?.replyAction)
        XCTAssertFalse(store.state.isSendable(reply), "an empty reply sends nothing")

        await store.send(.replyChanged("Can you show both?"))
        XCTAssertTrue(store.state.isSendable(reply))
        await store.send(.actionTapped(reply))
        await store.skipReceivedActions()
        XCTAssertEqual(feed.requests.first?.actionId, reply.id)
        XCTAssertEqual(feed.requests.first?.input.text, "Can you show both?")
        XCTAssertNil(feed.requests.first?.optionId)
    }

    @MainActor
    func testReplyingToAnOrchestratorNoticeSendsAtOnceWithoutASheet() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.orchestratorNotice(), feed: feed)
        let reply = try XCTUnwrap(store.state.subject?.replyAction)

        await store.send(.replyChanged("Restarted it"))
        await store.send(.actionTapped(reply))
        await store.skipReceivedActions()

        XCTAssertNil(store.state.composition, "the reply field is the words: no second field asks for them")
        XCTAssertEqual(feed.requests.map(\.actionId), ["msg:view@7"])
        XCTAssertEqual(feed.requests.first?.input.text, "Restarted it")
    }

    /// The user wrote «Hazlo tú» under the orchestrator's Decide card: it went out as a new message
    /// and the card stayed. The reply field of an open question answers that card.
    @MainActor
    func testWordsUnderAnOrchestratorDecideAnswerThatCard() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.orchestratorDecide(), feed: feed)
        let reply = try XCTUnwrap(store.state.subject?.replyAction)
        XCTAssertEqual(reply.resolvesCard, true)
        XCTAssertEqual(reply.stamp, "You answered")

        await store.send(.replyChanged("Hazlo tú"))
        await store.send(.actionTapped(reply))
        await store.skipReceivedActions()

        let request = try XCTUnwrap(feed.requests.first)
        XCTAssertTrue(request.actionId.hasPrefix("reply:\(Fixtures.orchestratorDecideID)@"), request.actionId)
        XCTAssertEqual(request.input.text, "Hazlo tú")
        XCTAssertTrue(request.resolvesItsCard, "the card leaves the queue on send")
    }

    @MainActor
    func testRequestChangesInAPullRequestsFieldSendsItsWordsInsteadOfOpeningThePullRequest() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.card(Fixtures.pullRequestID), feed: feed)
        let field = try XCTUnwrap(store.state.subject?.replyAction)
        XCTAssertEqual(field.id?.hasPrefix("changes:"), true, "the PR card's field requests changes")

        await store.send(.replyChanged("Rename the flag"))
        await store.send(.actionTapped(field))
        await store.skipReceivedActions()
        XCTAssertEqual(feed.requests.first?.actionId, field.id)
        XCTAssertEqual(feed.requests.first?.input.text, "Rename the flag")
    }

    @MainActor
    func testALinkActionOpensItsScreenInsteadOfSending() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.card(Fixtures.questionID), feed: feed)
        let action = try ContractCodec.decode(AlondraContract.Action.self, from: Data(
            #"{"label":"Open","style":"secondary","presentation":"button","input":{"kind":"none"},"attachments":false,"enabled":true,"link":{"kind":"view","key":"task:t-1"}}"#.utf8))

        await store.send(.actionTapped(action))
        await store.receive(\.delegate.open, ViewKey(rawValue: "task:t-1"))
        XCTAssertEqual(feed.requests, [])
    }

    @MainActor
    func testAnActionTheDaemonDisabledSendsNothing() async throws {
        let feed = FeedStub()
        let store = store(try Fixtures.card(Fixtures.pullRequestID), feed: feed)
        let merge = try ContractCodec.decode(AlondraContract.Action.self, from: Data(
            #"{"id":"merge:github.com/example/repo#12@1","label":"Merge","style":"primary","presentation":"button","input":{"kind":"none"},"attachments":false,"enabled":false,"disabled_reason":"Answer the question first"}"#.utf8))
        XCTAssertFalse(merge.enabled)

        await store.send(.actionTapped(merge))
        XCTAssertEqual(feed.requests, [])
        XCTAssertNil(store.state.actions.action)
    }

    // MARK: Document text

    @MainActor
    func testADocumentsTextIsFetchedOnceByDigestAndRefetchedWhenItChanges() async throws {
        let fetched = LockIsolated<[String?]>([])
        let store = store(try Fixtures.documentRevision(digest: "d1"), content: { reference in
            fetched.withValue { $0.append(reference.digest) }
            return "# Plan\n\nFirst paragraph.\n\nSecond paragraph."
        })

        await store.send(.screen(.loaded(try Fixtures.documentRevision(digest: "d1"))))
        await store.skipReceivedActions()
        XCTAssertEqual(store.state.markdown, "# Plan\n\nFirst paragraph.\n\nSecond paragraph.")
        XCTAssertEqual(store.state.blocks.count, 3)
        XCTAssertFalse(store.state.contentPending)

        await store.send(.screen(.loaded(try Fixtures.documentRevision(digest: "d1"))))
        XCTAssertEqual(fetched.value, ["d1"], "the same digest is not fetched twice")

        await store.send(.screen(.loaded(try Fixtures.documentRevision(digest: "d2"))))
        await store.skipReceivedActions()
        XCTAssertEqual(fetched.value, ["d1", "d2"])
    }

    @MainActor
    func testADocumentThatCouldNotBeFetchedCanBeRetried() async throws {
        struct Offline: Error {}
        let attempts = LockIsolated(0)
        let store = store(try Fixtures.documentRevision(), content: { _ in
            let attempt = attempts.withValue { $0 += 1; return $0 }
            if attempt == 1 { throw Offline() }
            return "Recovered text"
        })

        await store.send(.screen(.loaded(try Fixtures.documentRevision())))
        await store.skipReceivedActions()
        XCTAssertTrue(store.state.contentFailed)
        XCTAssertEqual(store.state.markdown, "")

        await store.send(.screen(.loaded(try Fixtures.documentRevision())))
        await store.skipReceivedActions()
        XCTAssertFalse(store.state.contentFailed)
        XCTAssertEqual(store.state.markdown, "Recovered text")
    }

    @MainActor
    func testADocumentOffersApproveAndRequestChangesFromItsActionBar() async throws {
        let store = store(try Fixtures.documentRevision())
        XCTAssertNil(store.state.subject?.card)
        XCTAssertEqual(store.state.subject?.title, "Release plan")
        XCTAssertEqual(labels(store), ["Approve", "Request changes"])
        XCTAssertNil(store.state.subject?.replyAction)
        XCTAssertTrue(store.state.canComment)
    }

    @MainActor
    func testTheScreenObservesItsOwnKeyAndStopsWhenAsked() async throws {
        let card = try Fixtures.card(Fixtures.questionID)
        let feed = FeedStub([card])
        let state = CardDetailFeature.State(key: ViewKey(rawValue: card.key))
        let store = TestStore(initialState: state) { CardDetailFeature() } withDependencies: {
            $0.viewsClient.observe = feed.observe
            $0.continuousClock = TestClock()
        }
        store.exhaustivity = .off

        await store.send(.task)
        await store.skipReceivedActions()
        XCTAssertEqual(store.state.subject?.title, "Choose the welcome copy")
        XCTAssertEqual(store.state.actions.dataEpoch, "test-epoch")
    }
    // MARK: An MCP server's form

    @MainActor
    func testAcceptingAnMCPFormSendsWhatWasFilledTypedAndDecliningSendsNone() async throws {
        let feed = FeedStub()
        let card = try Fixtures.document("card-elicitation-form-ios")
        let store = self.store(card, feed: feed)
        await store.send(.screen(.loaded(card)))
        XCTAssertEqual(store.state.formValues, ["remember": .bool(false)], "a switch starts off, as it is shown")
        let accept = try XCTUnwrap(store.state.subject?.buttons.first { $0.optionId == "accept" })
        let decline = try XCTUnwrap(store.state.subject?.buttons.first { $0.optionId == "decline" })

        await store.send(.formChanged(["remember": .bool(true), "minutes": .integer(5)]))
        await store.send(.actionTapped(accept))
        await store.skipReceivedActions()

        let declining = self.store(card, feed: feed)
        await declining.send(.screen(.loaded(card)))
        await declining.send(.formChanged(["remember": .bool(true)]))
        await declining.send(.actionTapped(decline))
        await declining.skipReceivedActions()

        XCTAssertEqual(feed.requests.map(\.optionId), ["accept", "decline"])
        XCTAssertEqual(feed.requests.map(\.input.content), [["remember": .bool(true), "minutes": .integer(5)], nil])
    }

    @MainActor
    func testAnMCPFormOutsideItsLimitsIsNotSentAndSaysWhichField() async throws {
        let feed = FeedStub()
        let card = try Fixtures.document("card-elicitation-form-ios")
        let store = self.store(card, feed: feed)
        await store.send(.screen(.loaded(card)))
        let accept = try XCTUnwrap(store.state.subject?.buttons.first { $0.optionId == "accept" })

        await store.send(.formChanged(["remember": .bool(true), "minutes": .integer(0)]))
        await store.send(.actionTapped(accept))
        await store.skipReceivedActions()

        XCTAssertTrue(feed.requests.isEmpty)
        XCTAssertEqual(store.state.actions.error, "Check minutes: it is outside what it allows")
    }

    func testAFormStartsFromItsDefaultsAndNamesTheFirstFieldItLacks() throws {
        let form = try ContractCodec.decode(RequestedForm.self, from: Data(#"""
        {"fields":[
          {"name":"email","title":"Email","required":true,"kind":{"kind":"text","format":"email","max_length":5}},
          {"name":"size","required":true,"kind":{"kind":"choice","options":[{"value":"s","title":"Small"},{"value":"l"}],"default":"s"}},
          {"name":"tags","kind":{"kind":"choices","options":[{"value":"a"},{"value":"b"}],"max_items":1}},
          {"name":"ratio","kind":{"kind":"number","integer":false,"maximum":1,"default":0.5}}
        ]}
        """#.utf8))

        XCTAssertEqual(form.initialValues, ["size": .string("s"), "ratio": .number(0.5)])
        XCTAssertEqual(form.problem(form.initialValues), "Fill in Email")
        XCTAssertNil(form.problem(form.initialValues.merging(["email": .string("a@b")]) { $1 }))
        for wrong: [String: JSONValue] in [["email": .string("a@b.es")], ["size": .string("m")], ["tags": .array([.string("a"), .string("b")])],
                                            ["ratio": .number(2)], ["size": .integer(1)]] {
            XCTAssertNotNil(form.problem(form.initialValues.merging(["email": .string("a@b")]) { $1 }.merging(wrong) { $1 }), "\(wrong)")
        }
    }

}

final class CardDetailLoadingTests: XCTestCase {
    /// A view that does not arrive keeps its placeholder: no clock on the screen turns the wait into
    /// an error, the connection state says why the Mac is not answering once it has gone 30 s.
    @MainActor
    func testAViewThatHasNotArrivedKeepsLoadingWithoutAScreenClock() async throws {
        let clock = TestClock()
        let card = try Fixtures.card(Fixtures.questionID)
        let streams = LockIsolated([
            AsyncThrowingStream<ViewFetch, any Error> { _ in },
            AsyncThrowingStream<ViewFetch, any Error> { $0.yield(.document(card)) },
        ])
        let store = TestStore(initialState: CardDetailFeature.State(key: .card(Fixtures.questionID))) {
            CardDetailFeature()
        } withDependencies: {
            $0.continuousClock = clock
            $0.viewsClient.observe = { _ in streams.withValue { $0.removeFirst() } }
        }
        store.exhaustivity = .off

        await store.send(.task)
        await clock.advance(by: .seconds(120))
        XCTAssertEqual(store.state.screen.phase, .loading)

        await store.send(.screen(.retry))
        await store.receive(\.screen.loaded)
        XCTAssertEqual(store.state.screen.phase, .loaded)
        await store.send(.screen(.stop))
    }
}
