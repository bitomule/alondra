// implements: phone-connection/saved-data
import AlondraContract
import AlondraFeatures
import AlondraFeed
import AlondraiOSUI
import SwiftUI
import XCTest

/// The same screen read and drawn from saved data and from current data: only the saved one says when it
/// was saved, under `title`, and it keeps less than a quarter of the coloured pixels of the current one.
@MainActor
func assertLooksSaved<Content: View>(under title: String, file: StaticString = #filePath, line: UInt = #line, @ViewBuilder _ content: () -> Content) async throws {
    let reader = try ScreenReader()
    defer { reader.stop() }
    func show(_ connection: ConnectionState, since: Date?) async throws -> (said: [String], coloured: Int) {
        let window = try reader.open(height: 852) {
            content()
                .environment(\.connectionState, connection)
                .environment(\.savedSince, since)
                .environment(\.calendar, SnapshotLanguage.english.calendar)
                .environment(\.timeZone, SnapshotLanguage.english.calendar.timeZone)
        }
        defer { window.isHidden = true }
        let said = try await reader.read(window)
        return (said, try reader.picture(of: window).vivid())
    }
    let saved = try await show(.connecting, since: ScreenFixtures.todayAt844())
    let current = try await show(.connected(.irohRelay), since: nil)
    assertReads(saved.said, [title, "Saved 8:44", "connecting…"], file: file, line: line)
    assertReads(current.said, [title], file: file, line: line)
    assertNeverSays(current.said, ["Saved 8:44", "connecting…"], file: file, line: line)
    XCTAssertGreaterThan(current.coloured, 100, "the current screen has no colour", file: file, line: line)
    XCTAssertLessThan(saved.coloured * 4, current.coloured, "the saved screen is drawn at full strength", file: file, line: line)
}
