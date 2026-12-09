import AlondraContract
import AlondraFeatures
import XCTest

final class DetailRouteTests: XCTestCase {
    func testEveryServerLinkInTheFixturesOpensAScreen() throws {
        let keys = try Fixtures.linkedKeys()
        XCTAssertFalse(keys.isEmpty, "the walker found no links")
        let unrouted = keys.filter { DetailRoute.State(key: ViewKey(rawValue: $0), owner: "test") == nil }
        XCTAssertEqual(unrouted, [], "a link the app cannot open")
    }

    func testEachKindOfKeyHasItsScreen() {
        let expected: [(String, DetailRoute.Kind)] = [
            ("card:i-1", .card), ("card:github.com/o/r#1", .card), ("document:rev-1", .document),
            ("pull_request:github.com/o/r#1", .pullRequest), ("task:t-1", .task), ("task_specs:t-1", .taskSpecs),
            ("task_specs:t-1:scenario:c1", .taskSpecs), ("delivery_spec:i-3:task-flow.stalls", .deliverySpec), ("task_specs:t-1:decision:d1", .taskSpecs),
            ("schedules", .schedules),
            ("model_profile:codex-orchestrator", .modelProfile), ("task_selection:t-1", .taskSelection),
            ("schedule:new", .schedule), ("schedule:s-1", .schedule), ("tasks?section=finished&after=20", .tasksPage),
        ]
        for (key, kind) in expected {
            XCTAssertEqual(DetailRoute.Kind(key: ViewKey(rawValue: key)), kind, key)
        }
    }

    func testTheRebuiltScreensOpenTheirOwnFeatureAndTheRestStayOnTheLegacyRenderer() throws {
        func route(_ key: String) throws -> DetailRoute.State {
            try XCTUnwrap(DetailRoute.State(key: ViewKey(rawValue: key), owner: "test"), key)
        }

        for key in ["card:i-1", "document:rev-1"] {
            guard case .cardDetail = try route(key) else { return XCTFail("\(key) must open the card detail") }
        }
        guard case .taskDetail = try route("task:t-1") else { return XCTFail("task") }
        guard case .schedules = try route("schedules") else { return XCTFail("schedules") }
        guard case .scheduleEditor = try route("schedule:new") else { return XCTFail("new schedule") }
        guard case .scheduleEditor = try route("schedule:s-1") else { return XCTFail("schedule") }
        guard case .prReview(let card) = try route("card:github.com/o/r#1") else { return XCTFail("a pull request card opens the PR review") }
        XCTAssertEqual(card.screen.key, .pullRequest("github.com/o/r#1"))
        guard case .prReview = try route("pull_request:github.com/o/r#1") else { return XCTFail("pull request") }
        for key in ["tasks?section=finished&after=20", "model_profile:claude-general", "model_profile:codex-orchestrator", "task_selection:t-1", "task_specs:t-1", "task_specs:t-1:scenario:c1"] {
            guard case .legacy = try route(key) else { return XCTFail("\(key) is not on the legacy renderer yet") }
        }
    }

    func testTheKeyOfARebuiltScreenIsTheKeyItWasOpenedWith() throws {
        for key in ["card:i-1", "document:rev-1", "task:t-1", "schedules", "schedule:new", "schedule:s-1", "pull_request:github.com/o/r#1", "model_profile:codex-orchestrator", "task_selection:t-1", "task_specs:t-1"] {
            XCTAssertEqual(DetailRoute.State(key: ViewKey(rawValue: key), owner: "test")?.key.rawValue, key)
        }
    }

    func testAKeyOutsideTheTableOpensNothing() {
        for key in ["", "home", "tasks", "fleet", "node:a-1", "node:orchestrator", "new_request", "cards:i-1", "request:r-1", "taskz:1", "scheduled", "unknown:1"] {
            XCTAssertNil(DetailRoute.State(key: ViewKey(rawValue: key), owner: "test"), key)
        }
    }

    func testOnlyAViewLinkOpensAScreen() {
        XCTAssertEqual(DetailRoute.State(link: .view(key: "task:t-1"), owner: "o")?.key, ViewKey(rawValue: "task:t-1"))
        XCTAssertNil(DetailRoute.State(link: .url(url: "https://github.com/o/r/pull/1"), owner: "o"))
        XCTAssertNil(DetailRoute.State(link: .local(local: .attach(session: "s")), owner: "o"))
    }
}
