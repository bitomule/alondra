// implements: merge-queue
import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

@MainActor
final class AcceptedPullRequestTests: XCTestCase {
    func testAPullRequestNotUpToDateSaysWhyAndRetrySendsItsMerge() async throws {
        let document = try Fixtures.document("task-update-failed-ios")
        let sent = SentActions()
        let store = TestStore(initialState: TaskDetailFeature.State(key: ViewKey(rawValue: document.key))) {
            TaskDetailFeature()
        } withDependencies: {
            $0.continuousClock = TestClock()
            $0.uuid = .incrementing
            $0.viewsClient.observe = ViewsClient.showing(document)
            $0.viewsClient.perform = { request in
                sent.record(request)
                return try Responses.applied()
            }
        }
        store.exhaustivity = .off
        await store.send(.task)
        await store.finish()
        await store.skipReceivedActions()
        let detail = try XCTUnwrap(store.state.detail)

        XCTAssertEqual(detail.notices.map(\.tone), [.warning])
        XCTAssertTrue(try XCTUnwrap(detail.notices.first?.text).hasPrefix(
            "PR #1 could not be brought up to date with main (try 2 of 6): git fetch failed: could not read from remote."))
        XCTAssertEqual(detail.mergeRetries.map(\.label), ["Retry"])

        let retry = try XCTUnwrap(detail.mergeRetries.first)
        await store.send(.perform(retry))
        await store.skipReceivedActions()
        await store.finish()
        XCTAssertEqual(sent.requests.map(\.actionId), [try XCTUnwrap(retry.id)])
        XCTAssertEqual(sent.requests.map(\.optionId), ["squash"])
    }
}
