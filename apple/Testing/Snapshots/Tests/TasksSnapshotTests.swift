// implements: task-lists
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraFeed
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import XCTest

/// The Tasks tab and the task and request screens, from the daemon's own views and populated
/// samples: English and Spanish, light, dark and the largest accessibility text size.
@MainActor
final class TasksSnapshotTests: XCTestCase {
    private let lightAndDark: [SnapshotVariant] = [.light, .dark]

    override func setUp() async throws {
        RelativeClock.now = { screenReferenceDate }
    }

    /// `opened` are the pages the daemon sends for a fold when it is opened.
    private func tasks(_ document: ViewDocument, expanded: Set<String> = [], opened: [ViewDocument] = [],
                       openChains: Set<String> = []) -> StoreOf<TasksFeature> {
        var state = TasksFeature.State()
        state.screen = .showing(document, key: .tasks)
        state.expanded = expanded
        state.openChains = openChains
        for page in opened {
            for section in page.sections where expanded.contains(section.id) {
                let rows = section.items.compactMap { if case .row(let row) = $0 { row } else { nil } }
                state.pages[section.id] = TasksPage(rows: rows, more: section.more)
            }
        }
        state.pagesVersion = opened.isEmpty ? nil : document.version
        return Store(initialState: state) { TasksFeature() } withDependencies: {
            $0.viewsClient.observe = ViewsClient.serving(document)
        }
    }

    private func tasksUnavailable(_ phase: ScreenFeature.State.Phase, observing: @escaping @Sendable (ViewKey) -> AsyncThrowingStream<ViewFetch, any Error>) -> StoreOf<TasksFeature> {
        var state = TasksFeature.State()
        state.screen.phase = phase
        return Store(initialState: state) { TasksFeature() } withDependencies: {
            $0.viewsClient.observe = observing
        }
    }

    private func task(_ document: ViewDocument) -> StoreOf<TaskDetailFeature> {
        let key = ViewKey(rawValue: document.key)
        var state = TaskDetailFeature.State(key: key)
        state.screen = .showing(document, key: key)
        return Store(initialState: state) { TaskDetailFeature() } withDependencies: {
            $0.viewsClient.observe = ViewsClient.serving(document)
        }
    }

    func test_tasks_populated() throws {
        let document = try SampleViews.document("tasks-populated")
        assertScreen { TasksFrame(height: 1000) { TasksView(store: tasks(document)) } }
    }

    func test_tasks_populated_spanish() throws {
        let document = try SampleViews.document("tasks-populated-es")
        assertScreen(language: .spanish) { TasksFrame(height: 1000) { TasksView(store: tasks(document)) } }
    }

    func test_tasks_foldsOpen() throws {
        let document = try SampleViews.document("tasks-populated")
        assertScreen(lightAndDark) {
            TasksFrame(height: 1400) { TasksView(store: tasks(document, expanded: ["finished"])) }
        }
    }

    func test_tasks_foldsOpen_spanish() throws {
        let document = try SampleViews.document("tasks-populated-es")
        assertScreen(lightAndDark, language: .spanish) {
            TasksFrame(height: 1400) { TasksView(store: tasks(document, expanded: ["finished"])) }
        }
    }

    func test_tasks_empty() throws {
        let document = try SampleViews.document("tasks-empty")
        assertScreen(lightAndDark) { TasksFrame(height: 500) { TasksView(store: tasks(document)) } }
    }

    func test_tasks_empty_spanish() throws {
        let document = try SampleViews.document("tasks-empty-es")
        assertScreen(lightAndDark, language: .spanish) { TasksFrame(height: 500) { TasksView(store: tasks(document)) } }
    }

    func test_tasks_failedToLoad() {
        let failure = String(localized: "Couldn’t load this from your Mac. Try again.")
        assertScreen(lightAndDark) {
            TasksFrame(height: 400) {
                TasksView(store: tasksUnavailable(.failed(failure), observing: { _ in
                    AsyncThrowingStream { $0.finish(throwing: ViewsClientError.notInstalled) }
                }))
            }
        }
    }

    func test_tasks_theMacNotAnsweringWithSavedTasks() throws {
        let document = try SampleViews.document("tasks-empty")
        assertScreen(lightAndDark) {
            TasksFrame(height: 500) { TasksView(store: tasks(document)) }
                .environment(\.connectionState, .unreachable(.macNotAnswering))
        }
    }

    func test_tasks_theMacNotAnsweringWithSavedTasks_spanish() throws {
        let document = try SampleViews.document("tasks-empty-es")
        assertScreen(language: .spanish) {
            TasksFrame(height: 500) { TasksView(store: tasks(document)) }
                .environment(\.connectionState, .unreachable(.macNotAnswering))
        }
    }

    // spec: phone-connection/saved-data/saved-line [unit]
    func test_tasks_connectingWithSavedTasks() throws {
        let document = try SampleViews.document("tasks-ios")
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) {
            daemonsOwnTasks(document, height: 800)
                .environment(\.connectionState, .connecting)
                .environment(\.savedSince, since)
        }
    }

    // spec: phone-connection/saved-data/saved-line [unit]
    func test_tasks_connectedAndNotCaughtUp() throws {
        let document = try SampleViews.document("tasks-ios")
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], inWindow: true) {
            daemonsOwnTasks(document, height: 800)
                .environment(\.connectionState, .connected(.irohRelay))
                .environment(\.savedSince, since)
        }
    }

    // spec: phone-connection/saved-data/saved-line [unit]
    func test_tasks_connectingWithSavedTasks_spanish() throws {
        let document = try SampleViews.document("tasks-ios-es")
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], language: .spanish, inWindow: true) {
            daemonsOwnTasks(document, height: 800)
                .environment(\.connectionState, .connecting)
                .environment(\.savedSince, since)
        }
    }

    // spec: phone-connection/saved-data/saved-line [unit]
    func test_tasks_connectedAndNotCaughtUp_spanish() throws {
        let document = try SampleViews.document("tasks-ios-es")
        let since = try ScreenFixtures.todayAt844()
        assertScreen([.light], language: .spanish, inWindow: true) {
            daemonsOwnTasks(document, height: 800)
                .environment(\.connectionState, .connected(.irohRelay))
                .environment(\.savedSince, since)
        }
    }

    func test_tasks_nothingSavedAndTheMacNotAnswering_spanish() {
        assertScreen(language: .spanish) {
            TasksFrame(height: 400) {
                TasksView(store: tasksUnavailable(.loading, observing: { _ in AsyncThrowingStream { _ in } }))
            }
            .environment(\.connectionState, .unreachable(.macNotAnswering))
        }
    }

    private func daemonsOwnTasks(_ document: ViewDocument, expanded: Set<String> = [], opened: [ViewDocument] = [],
                                 openChains: Set<String> = [], height: CGFloat) -> some View {
        TasksFrame(height: height) {
            TasksView(store: tasks(document, expanded: expanded, opened: opened, openChains: openChains))
        }
    }

    func test_tasks_theDaemonsOwnFixture() throws {
        let document = try SampleViews.document("tasks-ios")
        assertScreen(lightAndDark, inWindow: true) { daemonsOwnTasks(document, height: 1650) }
    }

    func test_tasks_theDaemonsOwnFixture_spanish() throws {
        let document = try SampleViews.document("tasks-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { daemonsOwnTasks(document, height: 1750) }
    }

    /// A task whose node waits for its own command says so and names the command; one whose node the machine
    /// paused says it is paused and why, never that it works.
    func test_tasks_waitingForItsCommandAndPausedByTheMachine_spanish() throws {
        let document = try ScreenFixtures.document("node-states-tasks-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { daemonsOwnTasks(document, height: 1750) }
    }

    func test_tasks_workingFacts() throws {
        let document = try ScreenFixtures.document("task-working-rows-ios")
        assertScreen(lightAndDark, inWindow: true) { daemonsOwnTasks(document, height: 1000) }
    }

    func test_tasks_workingFacts_spanish() throws {
        let document = try ScreenFixtures.document("task-working-rows-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { daemonsOwnTasks(document, height: 1000) }
    }

    func test_tasks_theDaemonsOwnFixture_foldsOpen() throws {
        let document = try SampleViews.document("tasks-ios")
        let finished = try SampleViews.document("tasks-ios-finished")
        assertScreen(lightAndDark, inWindow: true) {
            daemonsOwnTasks(document, expanded: ["finished"], opened: [finished], height: 2000)
        }
    }

    func test_tasks_theDaemonsOwnFixture_foldsOpen_spanish() throws {
        let document = try SampleViews.document("tasks-ios-es")
        let finished = try SampleViews.document("tasks-ios-es-finished")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) {
            daemonsOwnTasks(document, expanded: ["finished"], opened: [finished], height: 2100)
        }
    }

    func test_taskDetail() throws {
        let document = try SampleViews.document("task-detail")
        assertScreen { TasksFrame(height: 1100) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_spanish() throws {
        let document = try SampleViews.document("task-detail-es")
        assertScreen(language: .spanish) { TasksFrame(height: 1100) { TaskDetailView(store: task(document)) } }
    }

    /// A cancel the Mac has not confirmed after thirty seconds: its button is back on the task and
    /// the toast says which action has not reached the Mac and why, while it keeps being sent.
    func test_taskDetail_anUnconfirmedCancelShowsItsButtonAgainAndTheToastSaysWhich() throws {
        for spanish in [false, true] {
            let document = try SampleViews.document(spanish ? "task-detail-es" : "task-detail")
            let cancel = try XCTUnwrap(TaskDetail(document: document).cancel)
            let request = ActionRequest(commandId: "00000000-0000-4000-8000-000000000001", dataEpoch: document.dataEpoch,
                                        client: .ios, lang: spanish ? "es" : "en", actionId: try XCTUnwrap(cancel.id))
            let key = ViewKey(rawValue: document.key)
            var state = TaskDetailFeature.State(key: key)
            state.screen = .showing(document, key: key)
            state.optimistic.begin(request.actionId, request)
            state.optimistic.expire(request.actionId)
            let store = Store(initialState: state) { TaskDetailFeature() } withDependencies: {
                $0.viewsClient.observe = ViewsClient.serving(document)
            }
            XCTAssertFalse(store.optimistic.hides(cancel.id))
            let message = spanish ? "Tu Mac no responde: se sigue enviando «\(cancel.label)»."
                : LateNotice.action(cancel.label).message(.unreachable(.macNotAnswering))
            var app = AppFeature.State()
            app.notice = WorkspaceNotice(event: .failure(message))
            let notices = Store(initialState: app) { EmptyReducer<AppFeature.State, AppFeature.Action>() }
            assertScreen(lightAndDark, language: spanish ? .spanish : .english, inWindow: true) {
                ZStack(alignment: .bottom) {
                    TasksFrame(height: 1500) { TaskDetailView(store: store) }
                    NoticeToast(store: notices)
                }
            }
        }
    }

    func test_taskDetail_queuedWithItsPriority() throws {
        let document = try ScreenFixtures.document("task-pacing-ios")
        assertScreen([.light], inWindow: true) { TasksFrame(height: 1300) { TaskDetailView(store: task(document)) } }
        let spanish = try ScreenFixtures.document("task-pacing-ios-es")
        assertScreen([.light], language: .spanish, inWindow: true) { TasksFrame(height: 1300) { TaskDetailView(store: task(spanish)) } }
    }

    func test_taskDetail_allowedInTask() throws {
        let document = try ScreenFixtures.document("task-allowed-ios")
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_allowedInTask_spanish() throws {
        let document = try ScreenFixtures.document("task-allowed-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_finishedShowsTheTimeItTook() throws {
        let document = try ScreenFixtures.document("task-allowed-ios") { finish(&$0, took: "Took") }
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_finishedShowsTheTimeItTook_spanish() throws {
        let document = try ScreenFixtures.document("task-allowed-ios-es") { finish(&$0, took: "Duró") }
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    /// The task's time row as the daemon sends it once the task ended at 09:05.
    private func finish(_ document: inout [String: Any], took: String) {
        guard var sections = document["sections"] as? [[String: Any]],
              let index = sections.firstIndex(where: { $0["id"] as? String == "elapsed" }),
              var items = sections[index]["items"] as? [[String: Any]], var row = items.first,
              var badges = row["badges"] as? [[String: Any]], var elapsed = badges.first?["elapsed"] as? [String: Any] else { return }
        elapsed["until"] = "2026-09-30T09:05:00Z"
        badges[0]["elapsed"] = elapsed
        badges[0]["text"] = "1 h 05 min"
        row["badges"] = badges
        row["title"] = took
        items[0] = row
        sections[index]["items"] = items
        document["sections"] = sections
    }

    func test_taskDetail_modelOtherThanRequested() throws {
        let document = try ScreenFixtures.document("task-model-ios")
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 2500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_modelOtherThanRequested_spanish() throws {
        let document = try ScreenFixtures.document("task-model-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 2500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_stages() throws {
        let document = try ScreenFixtures.document("task-stages-ios")
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 2500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_stages_spanish() throws {
        let document = try ScreenFixtures.document("task-stages-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 2500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_working() throws {
        let document = try SampleViews.document("task-detail-working")
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 2500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_working_spanish() throws {
        let document = try SampleViews.document("task-detail-working-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 2500) { TaskDetailView(store: task(document)) } }
    }

    func test_tasks_aDeliveryInTheTurnThatPresentedIt() throws {
        let document = try SampleViews.document("delivered-working-tasks-ios")
        assertScreen(lightAndDark) { TasksFrame(height: 900) { TasksView(store: tasks(document)) } }
    }

    func test_taskDetail_aDeliveryInTheTurnThatPresentedIt() throws {
        let document = try SampleViews.document("delivered-working-task-ios")
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_tasks_aDeliveryInTheTurnThatPresentedIt_spanish() throws {
        let document = try SampleViews.document("delivered-working-tasks-ios-es")
        assertScreen(lightAndDark, language: .spanish) { TasksFrame(height: 900) { TasksView(store: tasks(document)) } }
    }

    func test_taskDetail_aDeliveryInTheTurnThatPresentedIt_spanish() throws {
        let document = try SampleViews.document("delivered-working-task-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_tasks_aDeliveryOnceItsTurnEnded() throws {
        let document = try SampleViews.document("delivered-review-tasks-ios")
        assertScreen(lightAndDark) { TasksFrame(height: 900) { TasksView(store: tasks(document)) } }
    }

    func test_taskDetail_aDeliveryOnceItsTurnEnded() throws {
        let document = try SampleViews.document("delivered-review-task-ios")
        assertScreen(lightAndDark, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_tasks_aDeliveryOnceItsTurnEnded_spanish() throws {
        let document = try SampleViews.document("delivered-review-tasks-ios-es")
        assertScreen(lightAndDark, language: .spanish) { TasksFrame(height: 900) { TasksView(store: tasks(document)) } }
    }

    func test_taskDetail_aDeliveryOnceItsTurnEnded_spanish() throws {
        let document = try SampleViews.document("delivered-review-task-ios-es")
        assertScreen(lightAndDark, language: .spanish, inWindow: true) { TasksFrame(height: 1500) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_theDaemonsOwnFixture() throws {
        let document = try SampleViews.document("task-ios")
        assertScreen(lightAndDark) { TasksFrame(height: 1400) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_nodeClosed_offersRelaunch() throws {
        let document = try SampleViews.document("task-closed-ios")
        assertScreen([.light], inWindow: true) { TasksFrame(height: 1000) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_nodeClosed_offersRelaunch_spanish() throws {
        let document = try SampleViews.document("task-closed-ios-es")
        assertScreen([.light], language: .spanish, inWindow: true) { TasksFrame(height: 1000) { TaskDetailView(store: task(document)) } }
    }

    func test_taskDetail_gone() {
        var state = TaskDetailFeature.State(key: ViewKey(rawValue: "task:t-gone"))
        state.screen.phase = .missing
        let store = Store(initialState: state) { TaskDetailFeature() } withDependencies: {
            $0.viewsClient.observe = { _ in AsyncThrowingStream { $0.finish(throwing: ViewsClientError.missingView) } }
        }
        assertScreen(lightAndDark) { TasksFrame(height: 320) { TaskDetailView(store: store) } }
    }
}

/// The samples these screens show were taken at the screen reference date, so «8 min ago» reads as past.
/// The shared frame's own clock sits months earlier and would turn every time into a future one.
private struct TasksFrame<Content: View>: View {
    let height: CGFloat
    @ViewBuilder let content: Content

    var body: some View {
        ScreenFrame(height: height, referenceDate: screenReferenceDate) { content }
    }
}
