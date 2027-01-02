import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// The PR screen as the daemon's `pull_request:` view fills it.
@MainActor
final class PRReviewSnapshotTests: XCTestCase {
    private static let merge = """
    {"id":"merge:github.com/example/repo#12@3~abcdef12","label":"Squash and merge","style":"primary","role":"advance",
     "presentation":"button","option_id":"squash","stamp":"Merging…",
     "description":"This repository does not allow a merge commit: it merges with squash",
     "input":{"kind":"none"},"attachments":false,"enabled":true}
    """

    private static let conflicts = """
    {"id":"conflicts:github.com/example/repo#12@3","label":"Resolve conflicts","style":"primary","presentation":"button",
     "input":{"kind":"none"},"attachments":false,"enabled":true}
    """

    private static let heldConflicts = """
    {"id":"conflicts:github.com/example/repo#12@3","label":"Resolve conflicts","style":"primary","presentation":"button",
     "input":{"kind":"none"},"attachments":false,"enabled":false,
     "disabled_reason":"Another task is resolving these conflicts"}
    """

    private func screen(
        adding action: String,
        holding held: [String: String] = [:]
    ) throws -> some View {
        PRReviewView(store: store(try state(adding: action, holding: held)))
    }

    private func state(
        adding action: String,
        holding held: [String: String] = [:]
    ) throws -> PRReviewFeature.State {
        let document = try ScreenFixtures.document("pull-request-ios") { object in
            var sections = object["sections"] as? [[String: Any]] ?? []
            for index in sections.indices where sections[index]["id"] as? String == "actions" {
                var bar = sections[index]["items"] as? [[String: Any]] ?? []
                var actions = bar[0]["actions"] as? [[String: Any]] ?? []
                if !action.isEmpty {
                    let added = (try? JSONSerialization.jsonObject(with: Data(action.utf8)) as? [String: Any]) ?? [:]
                    let verb = { (action: [String: Any]) in (action["id"] as? String)?.split(separator: ":").first }
                    actions.removeAll { verb($0) == verb(added) }
                    actions.append(added)
                }
                for slot in actions.indices {
                    guard let verb = (actions[slot]["id"] as? String)?.split(separator: ":").first,
                          let reason = held[String(verb)] else { continue }
                    actions[slot]["enabled"] = false
                    actions[slot]["disabled_reason"] = reason
                }
                bar[0]["actions"] = actions
                sections[index]["items"] = bar
            }
            object["sections"] = sections
        }
        var state = PRReviewFeature.State(key: .pullRequest("github.com/example/repo#12"))
        state.screen.document = document
        state.screen.phase = .loaded
        return state
    }

    private func composer(_ state: PRReviewFeature.State) -> some View {
        let actions = store(state).scope(state: \.actions, action: \.actions)
        return ActionComposerSheet(store: actions, title: actions.action?.label ?? "") {
            ActionInputView(store: actions, showCommentEditor: false)
        }
        .background(Palette.night)
    }

    private func store(_ state: PRReviewFeature.State) -> StoreOf<PRReviewFeature> {
        Store(initialState: state) { PRReviewFeature() } withDependencies: {
            idleViewsClient(&$0.viewsClient)
        }
    }

    func test_prReview_readyToMerge() throws {
        let view = try screen(adding: Self.merge)
        assertDeviceScreen { view }
    }

    func test_prReview_conflicts() throws {
        let view = try screen(adding: Self.conflicts)
        assertDeviceScreen { view }
    }

    func test_prReview_requestChangesSheet() throws {
        var state = try state(adding: Self.merge)
        state.actions.action = try XCTUnwrap(state.review?.requestChanges)
        state.actions.text = "Keep the weekday picker and add a test for it."
        let view = composer(state)
        assertDeviceScreen(inNavigationStack: false) { view }
    }

    private var heldBackImage: Snapshotting<AnyView, UIImage> {
        Snapshotting<AnyView, UIImage>.image(drawHierarchyInKeyWindow: true, perceptualPrecision: 0.98,
               layout: .fixed(width: 393, height: 852), traits: .init(userInterfaceStyle: .light)).asRecorded
    }

    /// The server's own view with Merge held back until a question is answered: the bar says why
    /// instead of offering a button that does nothing.
    func test_prReview_mergeHeldBackSaysWhy() throws {
        let held = ["merge": "Answer “Ship the compact schedule editor with this beta?” first"]
        let view = try screen(adding: "", holding: held)
        assertAppSnapshot(of: AnyView(NavigationStack { view }), as: heldBackImage, named: "light")
    }

    /// Request changes and Resolve conflicts the server holds back: each says why on the bar's
    /// glass, and neither is a grey button.
    func test_prReview_changesAndConflictsHeldBackSayWhy() throws {
        let held = ["changes": "Answer “Ship the compact schedule editor with this beta?” first"]
        let view = try screen(adding: Self.heldConflicts, holding: held)
        assertAppSnapshot(of: AnyView(NavigationStack { view }), as: heldBackImage, named: "light")
    }

    func test_prReview_noLongerAvailable() {
        var state = PRReviewFeature.State(key: .pullRequest("github.com/example/repo#12"))
        state.screen.phase = .missing
        let view = PRReviewView(store: store(state))
        assertDeviceScreen { view }
    }
}
