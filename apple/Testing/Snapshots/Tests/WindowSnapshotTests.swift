import AlondraContract
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import ObjectiveC
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// A window capture whose navigation bar glass never got the second configuration UIKit gives it while
/// placing the bar, as happens on a loaded machine, still draws the bar the way its baseline shows.
@MainActor
final class WindowSnapshotTests: XCTestCase {
    func test_aBarWhoseGlassMissedItsSecondConfigurationDrawsSettled() {
        let client = MacSettingsClient(load: { throw CancellationError() }, save: { _ in throw CancellationError() },
                                       folders: { _ in throw CancellationError() })
        let listing = FolderListing(path: "/Users/david/Work", parent: "/Users/david", folders: [
            .init(name: "alondra", path: "/Users/david/Work/alondra", repo: true, repos: 0),
            .init(name: "clients", path: "/Users/david/Work/clients", repo: false, repos: 7),
            .init(name: "notes", path: "/Users/david/Work/notes", repo: false, repos: 0),
        ])
        let store = Store(initialState: FolderBrowserFeature.State(client: client, listing: listing)) {
            EmptyReducer<FolderBrowserFeature.State, FolderBrowserFeature.Action>()
        }
        let traits = UITraitCollection(traitsFrom: [UITraitCollection(userInterfaceStyle: .dark), UITraitCollection(displayScale: 1)])

        let blocker = GlassRelayoutBlocker()
        defer { blocker.stop() }
        let image = drawInKeyWindow(
            screen(.dark) { ScreenFrame(height: 852) { NavigationStack { FolderBrowserView(store: store) } } },
            size: nil,
            traits: traits,
            placed: { blocker.stop() }
        )

        XCTAssertGreaterThan(blocker.blocked, 0, "the glass was never laid out a second time, so nothing was reproduced")
        assertAppSnapshot(
            of: image.pngData().flatMap { UIImage(data: $0, scale: image.scale) } ?? image,
            as: .image(precision: 1, perceptualPrecision: 0.98, scale: traits.displayScale),
            named: "dark"
        )
    }
}

extension WindowSnapshotTests {
    /// Moving the host off the screen takes its top safe area away, and one turn of the run loop later
    /// the navigation controller hands its content the new bottom edge of the bar. On a loaded machine
    /// that turn comes during the capture instead of after it; the screen must be the same either way,
    /// not drawn again with the bar and the content ~50 pt higher than they were placed.
    func test_aLayoutPassAfterTheHostLeftTheScreenMovesNothing() {
        let traits = UITraitCollection(traitsFrom: [UITraitCollection(userInterfaceStyle: .light), UITraitCollection(displayScale: 1)])
        func draw(_ latePass: @escaping (UIView) -> Void) -> UIImage {
            drawInKeyWindow(
                screen(.light) { ScreenFrame(height: 852) { LateLayoutScreen() } },
                size: nil, traits: traits, drawn: latePass)
        }
        let settled = draw { _ in }
        let late = draw { host in
            host.window?.layoutIfNeeded()
            while CFRunLoopRunInMode(.defaultMode, 0, true) == .handledSource {}
            host.window?.layoutIfNeeded()
        }
        XCTAssertNil(
            Snapshotting<UIImage, UIImage>.image(precision: 1, perceptualPrecision: 1, scale: traits.displayScale)
                .diffing.diff(settled, late),
            "a layout pass after the host left the screen moved the bar or the content")
    }

    /// The clear button of a search field that holds text animates in on the render server's clock, so
    /// a capture reached late drew it where one reached at once did not. A capture that waits for the
    /// animation must equal one that does not.
    func test_aSearchFieldWithTextDrawsTheSameHoweverLateTheCaptureIsReached() throws {
        var state = IssuePickerFeature.State(selected: "")
        state.query = "https://github.com/me/Other/issues/3"
        state.loading = false
        let document = try SampleViews.document("issue-picker")
        state.rows = document.sections.flatMap(\.items).compactMap { if case .row(let row) = $0 { row } else { nil } }
        let store = Store(initialState: state) { EmptyReducer<IssuePickerFeature.State, IssuePickerFeature.Action>() }
        let traits = UITraitCollection(traitsFrom: [UITraitCollection(userInterfaceStyle: .light), UITraitCollection(displayScale: 1)])
        func draw(waiting: TimeInterval) -> UIImage {
            drawInKeyWindow(
                screen(.light) { ScreenFrame(height: 700) { IssuePickerView(store: store) } },
                size: nil, traits: traits,
                drawn: { _ in RunLoop.main.run(until: Date(timeIntervalSinceNow: waiting)) })
        }
        let atOnce = draw(waiting: 0)
        let late = draw(waiting: 1)
        XCTAssertNil(
            Snapshotting<UIImage, UIImage>.image(precision: 1, perceptualPrecision: 1, scale: traits.displayScale)
                .diffing.diff(atOnce, late),
            "the search field's clear button was drawn differently by a capture that came later")
    }
}

private struct LateLayoutScreen: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Waiting for You").font(.largeTitle.bold()).padding(.horizontal, 20)
            Spacer()
            Text("Footer").padding(20)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color.orange.opacity(0.2))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Mac") {} } }
    }
}

/// Lets each of the navigation bar's glass views lay out once and drops every later layout until
/// `stop`, the way a bar that UIKit never laid out again ends up.
@MainActor
private final class GlassRelayoutBlocker {
    private static let selector = NSSelectorFromString("layoutSublayersOfLayer:")
    private let method: Method
    private let original: IMP
    private var laidOut: Set<ObjectIdentifier> = []
    private(set) var blocked = 0
    private var active = true

    init() {
        method = class_getInstanceMethod(UIView.self, Self.selector)!
        original = method_getImplementation(method)
        typealias Layout = @convention(c) (UIView, Selector, CALayer) -> Void
        let layout = unsafeBitCast(original, to: Layout.self)
        let replacement: @convention(block) (UIView, CALayer) -> Void = { [weak self] view, layer in
            let skip = MainActor.assumeIsolated { self?.skips(view) ?? false }
            if !skip { layout(view, Self.selector, layer) }
        }
        method_setImplementation(method, imp_implementationWithBlock(replacement))
    }

    func stop() {
        guard active else { return }
        active = false
        method_setImplementation(method, original)
    }

    private func skips(_ view: UIView) -> Bool {
        guard active, Self.isGlass(view) else { return false }
        if laidOut.insert(ObjectIdentifier(view)).inserted { return false }
        blocked += 1
        return true
    }

    private static func isGlass(_ view: UIView) -> Bool {
        let name = NSStringFromClass(type(of: view))
        return ["SDFBackdropView", "MaterialDefinitionView", "GlassGroup"].contains { name.contains($0) }
    }
}
