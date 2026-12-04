import AlondraContract
import AlondraFeatures
import AlondraFeed
import AlondraTransport
import ComposableArchitecture
import Foundation
import XCTest

/// A Mac that takes a send and never answers it, until the test lets it go.
private actor SilentMac {
    private var waiting: [CheckedContinuation<ActionResponse, Never>] = []
    private(set) var attempts = 0

    func perform(_ answer: ActionResponse) async -> ActionResponse {
        attempts += 1
        return await withCheckedContinuation { waiting.append($0) }
    }

    func answer(_ reply: ActionResponse) {
        for continuation in waiting { continuation.resume(returning: reply) }
        waiting.removeAll()
    }
}

@MainActor
final class ActionDraftTests: XCTestCase {
    private let id = "00000000-0000-4000-8000-0000000000d1"

    private func state() throws -> ActionFeature.State {
        var state = ActionFeature.State(dataEpoch: "epoch", client: .ios, lang: "en")
        state.action = try ContractCodec.decode(AlondraContract.Action.self, from: Data(#"{"id":"reply:q-1@1","label":"Reply","style":"primary","presentation":"button","input":{"kind":"text","required":true,"multiline":true},"attachments":false,"enabled":true,"resolves_card":false}"#.utf8))
        state.text = "Keep the written reply"
        return state
    }

    private func request() -> ActionRequest {
        ActionRequest(commandId: id, dataEpoch: "epoch", client: .ios, lang: "en",
            actionId: "reply:q-1@1", input: ActionInput(text: "Keep the written reply"), resolvesCard: false)
    }

    private func reply() throws -> ActionResponse {
        try ContractCodec.decode(ActionResponse.self, from: Data(#"{"protocol":1,"outcome":"applied","stamp":"Saved","revision":2}"#.utf8))
    }

    func testAMessageTheMacDoesNotConfirmComesBackToTheTextBoxWhenTheRetryTimeIsUpWithTheReason() async throws {
        let draft = request()
        let initial = try state()
        let mac = SilentMac()
        let answer = try reply()
        let store = TestStore(initialState: initial) { ActionFeature() } withDependencies: {
            $0.uuid = .constant(UUID(uuidString: id)!)
            $0.viewsClient.giveUpAfter = { .milliseconds(50) }
            $0.viewsClient.perform = { _ in await mac.perform(answer) }
        }

        await store.send(.submit) { $0.pending = draft; $0.inFlight = true; $0.sends = 1 }
        await store.receive(\.sending, draft)
        await store.receive(\.prepared) { $0.stamp = "Sent" }
        await store.receive(\.sent, draft)
        XCTAssertTrue(store.state.inFlight, "it keeps retrying until the give-up time")
        await store.receive(\.gaveUp) {
            $0.inFlight = false; $0.pending = nil; $0.stamp = nil; $0.unsure = draft
            $0.error = SendFailure.unsure.message
        }
        XCTAssertEqual(store.state.text, "Keep the written reply")
        XCTAssertEqual(store.state.error, "Your Mac didn’t confirm it. It may have arrived: try again and it won’t be done twice.")
        await mac.answer(answer)
        await store.finish()
    }

    func testAMessageThatNeverLeftStaysInTheTextBoxWithoutAToast() async throws {
        let draft = request()
        let initial = try state()
        let store = TestStore(initialState: initial) { ActionFeature() } withDependencies: {
            $0.uuid = .constant(UUID(uuidString: id)!)
            $0.viewsClient.giveUpAfter = { .seconds(60) }
            $0.viewsClient.perform = { _ in throw DirectRouteError.unreachable }
        }

        await store.send(.submit) { $0.pending = draft; $0.inFlight = true; $0.sends = 1 }
        await store.receive(\.sending, draft)
        await store.receive(\.prepared) { $0.stamp = "Sent" }
        await store.receive(\.sent, draft)
        await store.receive(\.settled)
        await store.receive(\.undelivered) {
            $0.inFlight = false; $0.pending = nil; $0.stamp = nil
            $0.error = SendFailure.unreached.message
        }
        XCTAssertEqual(store.state.text, "Keep the written reply")
        await store.finish()
    }

    func testAnAnswerTheMacRefusedStillTellsThePersonWithAToast() async throws {
        let draft = request()
        let initial = try state()
        let refusal = SendFailure.answered("Your Mac couldn’t do it. Nothing changed; try again.")
        let store = TestStore(initialState: initial) { ActionFeature() } withDependencies: {
            $0.uuid = .constant(UUID(uuidString: id)!)
            $0.viewsClient.giveUpAfter = { .seconds(60) }
            $0.viewsClient.perform = { _ in throw APIError.server(status: 500, kind: nil, detail: nil, reasons: []) }
        }

        await store.send(.submit) { $0.pending = draft; $0.inFlight = true; $0.sends = 1 }
        await store.receive(\.sending, draft)
        await store.receive(\.prepared) { $0.stamp = "Sent" }
        await store.receive(\.sent, draft)
        await store.receive(\.settled)
        await store.receive(\.undelivered) {
            $0.inFlight = false; $0.pending = nil; $0.stamp = nil; $0.error = refusal.message
        }
        await store.receive(\.delegate.failed, refusal.message)
        await store.finish()
    }

    func testARequestTheMacTookForExpiredNamesTheClockOnlyWhenItIsFarOff() {
        let off = SendFailure(DirectSessionError.arrivedExpired(skewMilliseconds: 3_600_000))
        XCTAssertTrue(off.keepsDraft)
        XCTAssertTrue(off.message.contains("3600 s"), off.message)
        XCTAssertTrue(off.message.contains("Set Automatically"), off.message)
        let near = SendFailure(DirectSessionError.arrivedExpired(skewMilliseconds: nil))
        XCTAssertTrue(near.keepsDraft)
        XCTAssertFalse(near.message.contains("clock"), near.message)
        XCTAssertFalse(SendFailure.answered("x").keepsDraft)
    }
}
