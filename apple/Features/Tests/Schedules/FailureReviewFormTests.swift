// spec: failure-review/form
import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

final class FailureReviewFormTests: XCTestCase {
    private static let review = ViewKey(rawValue: "schedule:repeated-failures")

    private func forShop() throws -> ViewDocument {
        var object = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: try Fixtures.directory().appendingPathComponent("schedule-review-ios.json"))) as? [String: Any])
        object["key"] = "schedule:repeated-failures?project=shop"
        object["version"] = "vshop"
        var sections = try XCTUnwrap(object["sections"] as? [[String: Any]])
        var items = try XCTUnwrap(sections[0]["items"] as? [[String: Any]])
        var fields = try XCTUnwrap(items[0]["fields"] as? [[String: Any]])
        for index in fields.indices where fields[index]["id"] as? String == "project" { fields[index]["value"] = "shop" }
        items[0]["fields"] = fields
        sections[0]["items"] = items
        object["sections"] = sections
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: object))
    }

    private func form(of document: ViewDocument) throws -> AlondraContract.Form {
        try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> AlondraContract.Form? in
            if case .form(let form) = item { form } else { nil }
        }.first)
    }

    private func assertFilledIn(_ value: (String) -> JSONValue, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(value("name"), .string("Review repeated failures"), file: file, line: line)
        guard case .string(let mission) = value("mission") else { return XCTFail("no mission", file: file, line: line) }
        XCTAssertTrue(mission.contains("\"failure-review\""), mission, file: file, line: line)
        XCTAssertEqual(value("repeat"), .string("weekly"), file: file, line: line)
        XCTAssertEqual(value("weekday"), .integer(1), file: file, line: line)
        XCTAssertEqual(value("time"), .string("09:00"), file: file, line: line)
    }

    // spec: failure-review/form/each-app-opens-the-form-from-schedules
    @MainActor
    func testTheIPhoneOpensTheFilledFormFromSchedulesWithoutAnySchedule() async throws {
        let list = ScheduleList(document: try Fixtures.document("schedules-ios"))
        XCTAssertTrue(list.entries.isEmpty)
        let offer = try XCTUnwrap(list.offers.first)
        XCTAssertEqual(offer.title, "Review repeated failures")
        XCTAssertEqual(offer.line, "Suggests better instructions for the agents of a project")

        let schedules = TestStore(initialState: SchedulesFeature.State()) { SchedulesFeature() }
        await schedules.send(.open(offer.link))
        await schedules.receive(\.delegate.open, Self.review)

        guard case .scheduleEditor(let pushed)? = DetailRoute.State(key: Self.review, owner: "test") else {
            return XCTFail("the review opens the schedule form")
        }
        XCTAssertTrue(pushed.isNew)
        let document = try Fixtures.document("schedule-review-ios")
        let store = TestStore(initialState: pushed) { ScheduleEditorFeature() } withDependencies: {
            $0.viewsClient.observe = ViewsClient.showing(document)
        }
        store.exhaustivity = .off
        await store.send(.task)
        await store.finish()
        await store.skipReceivedActions()

        assertFilledIn(store.state.value)
    }

    // spec: failure-review/form/what-the-user-already-wrote-stays-when-the-project-is-chosen
    @MainActor
    func testTheIPhoneKeepsWhatWasWrittenWhenTheProjectIsChosen() async throws {
        let first = try Fixtures.document("schedule-review-ios")
        let reloaded = try forShop()
        let asked = LockIsolated<[String]>([])
        let store = TestStore(initialState: ScheduleEditorFeature.State(key: Self.review)) { ScheduleEditorFeature() } withDependencies: {
            $0.viewsClient.observe = { key in
                asked.withValue { $0.append(key.rawValue) }
                return ViewsClient.showing(key == Self.review ? first : reloaded)(key)
            }
        }
        store.exhaustivity = .off
        await store.send(.task)
        await store.finish()
        await store.skipReceivedActions()
        let mission = store.state.value("mission")
        await store.send(.set("time", .string("18:30")))

        await store.send(.set("project", .string("shop")))
        await store.receive(\.screen.loaded)
        await store.finish()

        XCTAssertEqual(asked.value, ["schedule:repeated-failures", "schedule:repeated-failures?project=shop"])
        XCTAssertEqual(store.state.value("time"), .string("18:30"))
        XCTAssertEqual(store.state.value("mission"), mission)
        XCTAssertEqual(store.state.value("pr"), .string("review"))
    }

    @MainActor
    private func macShowingTheReview() async throws -> TestStoreOf<MacPresentationFeature> {
        let document = try Fixtures.document("schedule-review-ios")
        let reloaded = try forShop()
        var state = MacPresentationFeature.State()
        state.detailDocument = document
        state.selection = .viewKey(document.key); state.selectedViewKey = document.key
        let store = TestStore(initialState: state) { MacPresentationFeature() } withDependencies: {
            $0.continuousClock = TestClock()
            $0.viewsClient.load = { key, _ in .document(key == Self.review ? document : reloaded) }
        }
        store.exhaustivity = .off
        await store.send(.beginViewForm(try form(of: document)))
        await store.skipReceivedActions()
        return store
    }

    // spec: failure-review/form/each-app-opens-the-form-from-schedules
    @MainActor
    func testTheMacOpensTheFilledFormFromSchedulesWithoutAnySchedule() async throws {
        let list = ScheduleList(document: try Fixtures.document("schedules-ios"))
        XCTAssertTrue(list.entries.isEmpty)
        XCTAssertEqual(list.offers.first?.link, .view(key: Self.review.rawValue))
        let document = try Fixtures.document("schedule-review-ios")
        let store = TestStore(initialState: MacPresentationFeature.State()) { MacPresentationFeature() } withDependencies: {
            $0.continuousClock = TestClock()
            $0.viewsClient.load = { _, _ in .document(document) }
        }
        store.exhaustivity = .off

        await store.send(.select(.viewKey(Self.review.rawValue)))
        await store.receive(\.viewLoaded)
        let shown = try XCTUnwrap(store.state.detailDocument)
        await store.send(.beginViewForm(try form(of: shown)))
        await store.skipReceivedActions()

        XCTAssertTrue(store.state.actionPresented)
        assertFilledIn { store.state.actionFeature.fields[$0] ?? .null }
    }

    // spec: failure-review/form/what-the-user-already-wrote-stays-when-the-project-is-chosen
    @MainActor
    func testTheMacKeepsWhatWasWrittenWhenTheProjectIsChosen() async throws {
        let store = try await macShowingTheReview()
        let mission = store.state.actionFeature.fields["mission"]
        var fields = store.state.actionFeature.fields
        fields["time"] = .string("18:30")
        fields["project"] = .string("shop")
        await store.send(.action(.fieldsChanged(fields)))

        await store.send(.reloadForm("project", .string("shop")))
        await store.receive(\.viewLoaded)
        await store.finish()

        XCTAssertEqual(store.state.selectedViewKey, "schedule:repeated-failures?project=shop")
        XCTAssertEqual(store.state.actionFeature.fields["time"], .string("18:30"))
        XCTAssertEqual(store.state.actionFeature.fields["mission"], mission)
        XCTAssertEqual(store.state.actionFeature.fields["pr"], .string("review"))
    }
}
