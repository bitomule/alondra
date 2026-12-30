import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

final class MacRequestedFormTests: XCTestCase {
    @MainActor
    func testTheMacSendsTheFilledFormWithTheOptionThatAcceptsIt() async throws {
        let feed = FeedStub()
        let document = try Fixtures.document("card-elicitation-form-ios")
        let card = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> Card? in if case let .card(card) = item { card } else { nil } }.first)
        let form = try XCTUnwrap(card.form)
        let accept = try XCTUnwrap(card.actions.first { form.isFilled(by: $0) })
        var state = MacPresentationFeature.State()
        state.detailDocument = document
        state.selection = .viewKey(document.key); state.selectedViewKey = document.key
        let store = TestStore(initialState: state) { MacPresentationFeature() } withDependencies: {
            $0.continuousClock = TestClock()
            $0.viewsClient.perform = feed.perform()
        }
        store.exhaustivity = .off

        await store.send(.sendForm(accept, form, content: ["remember": .bool(true)]))
        await store.skipReceivedActions()

        XCTAssertEqual(feed.requests.map(\.optionId), ["accept"])
        XCTAssertEqual(feed.requests.first?.input.content, ["remember": .bool(true)])
        XCTAssertFalse(store.state.actionPresented, "the card's own form is the answer: no sheet opens")
    }
}

final class MacPlanCommentTests: XCTestCase {
    // spec: card-reading/plan-detail/a-change-is-asked-for-on-any-part-of-the-plan
    @MainActor
    func testTheMacSendsEachCommentOnAPlanWithoutSpecsWithItsWords() async throws {
        let parts = ["Long code is shown shortened.", "- Long means over 100 lines", "- [ ] Shorten long code", "With one walk of the text."]
        let written = ["Long means over 100 lines", "Shorten long code", "With one walk of the text."]
        let document = try Fixtures.partedPlanCard(parts: parts)
        for replying in [false, true] {
            let feed = FeedStub()
            var state = MacPresentationFeature.State()
            state.detailDocument = document
            state.selection = .viewKey(document.key); state.selectedViewKey = document.key
            let store = TestStore(initialState: state) { MacPresentationFeature() } withDependencies: {
                $0.continuousClock = TestClock()
                $0.viewsClient.perform = feed.perform()
            }
            store.exhaustivity = .off
            for (part, words) in zip(parts.dropFirst(), written) {
                let block = try XCTUnwrap(store.state.passages(of: part)?.first { $0.plainText.contains(words) }, words)
                await store.send(.sheetCommentRequested(SheetAnchor(id: block.anchor, quote: block.plainText)))
                await store.send(.sheetCommentChanged("On \(words)"))
                await store.send(.sheetCommentSaved)
            }

            let card = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> Card? in if case let .card(card) = item { card } else { nil } }.first)
            let changes = try XCTUnwrap(card.reply)
            await store.send(replying ? .sendReply(changes, text: "Otherwise good") : .beginViewAction(changes))
            await store.skipReceivedActions()
            await store.send(.action(.submit))
            await store.skipReceivedActions()

            let comments = try XCTUnwrap(feed.requests.first?.input.comments)
            XCTAssertEqual(comments.map(\.text), written.map { "On \($0)" })
            for (comment, words) in zip(comments, written) { XCTAssert(comment.quote?.contains(words) == true, "\(comment)") }
        }
    }
}
