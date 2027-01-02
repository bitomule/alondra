// implements: phone-connection
import AlondraContract
import AlondraFeed
import AlondraiOSUI
import ComposableArchitecture
import Foundation
import SnapshotTesting
import SwiftUI
import UIKit
import XCTest

/// The instant relative times in screen snapshots are measured from: two minutes after the
/// latest timestamp in the shared fixtures.
let screenReferenceDate = Date(timeIntervalSince1970: 1_790_762_400)

/// The daemon's own rendered views, read from the shared fixtures.
enum ScreenFixtures {
    static func document(_ name: String, editing edit: (inout [String: Any]) -> Void = { _ in }) throws -> ViewDocument {
        let environment = ProcessInfo.processInfo.environment
        let root = try XCTUnwrap(environment["TEST_SRCDIR"])
        let url = URL(fileURLWithPath: root).appendingPathComponent("_main/fixtures/views/cards/\(name).json")
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        edit(&object)
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: object))
    }

    /// Today, so a line that says when the data was saved draws only the time.
    static func todayAt844() throws -> Date {
        try XCTUnwrap(SnapshotLanguage.english.calendar.date(bySettingHour: 8, minute: 44, second: 0, of: Date()))
    }
}

/// An idle feed: the screen starts observing on appear and nothing arrives, so the state the test
/// built is the state captured.
func idleViewsClient(_ client: inout ViewsClient) {
    client.observe = { _ in AsyncThrowingStream { _ in } }
    client.fetchContent = { _ in "" }
}

/// The one capture of a whole screen on an iPhone 17 Pro, inside the navigation stack it is pushed
/// in: English, light and the default text size.
@MainActor
func assertDeviceScreen<Content: View>(
    inNavigationStack: Bool = true,
    file: StaticString = #filePath,
    testName: String = #function,
    line: UInt = #line,
    @ViewBuilder _ content: () -> Content
) {
    let view = content()
    let screen = AnyView(
        Group { if inNavigationStack { NavigationStack { view } } else { view } }
            .environment(\.locale, SnapshotLanguage.english.locale)
            .environment(\.calendar, SnapshotLanguage.english.calendar)
            .environment(\.referenceDate, screenReferenceDate)
            .dynamicTypeSize(.large)
    )
    assertAppSnapshot(
        of: screen,
        as: Snapshotting<AnyView, UIImage>.windowImage(
            perceptualPrecision: 0.98,
            size: CGSize(width: 393, height: 852),
            traits: .init(userInterfaceStyle: .light)
        ).asRecorded,
        named: "light",
        file: file,
        testName: testName,
        line: line
    )
}
