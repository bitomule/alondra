// implements: merge-queue
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraFeed
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI
import XCTest

/// The screen of a task whose accepted pull request could not be brought up to date.
@MainActor
final class AcceptedPullRequestSnapshotTests: XCTestCase {
    override func setUp() async throws {
        RelativeClock.now = { screenReferenceDate }
    }

    private func task(_ document: ViewDocument) -> StoreOf<TaskDetailFeature> {
        let key = ViewKey(rawValue: document.key)
        var state = TaskDetailFeature.State(key: key)
        state.screen = .showing(document, key: key)
        return Store(initialState: state) { TaskDetailFeature() } withDependencies: {
            $0.viewsClient.observe = ViewsClient.serving(document)
        }
    }

    func test_taskDetail_notUpToDate() throws {
        let document = try ScreenFixtures.document("task-update-failed-ios")
        assertScreen([.light], inWindow: true) {
            ScreenFrame(height: 1100, referenceDate: screenReferenceDate) { TaskDetailView(store: task(document)) }
        }
    }
}
