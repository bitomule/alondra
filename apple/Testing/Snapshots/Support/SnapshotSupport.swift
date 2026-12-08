import SnapshotTesting
import SwiftUI
import UIKit

/// Every baseline is a function of the code and nothing else: locale, calendar, time zone and the
/// instant relative dates are measured against are pinned here, not read from the simulator.
let snapshotReferenceDate = Date(timeIntervalSince1970: 1_767_225_600)

private let snapshotTimeZone = TimeZone(identifier: "UTC")!

let snapshotLocale = Locale(identifier: "en_US")

let snapshotCalendar: Calendar = {
    var calendar = Calendar(identifier: .gregorian)
    calendar.locale = snapshotLocale
    calendar.timeZone = snapshotTimeZone
    return calendar
}()

/// A view laid out at the width of an iPhone 17 Pro, as tall as its content, rendered in the pinned
/// environment.
@MainActor
func screen<Content: View>(
    width: CGFloat = 393,
    @ViewBuilder _ content: () -> Content
) -> AnyView {
    AnyView(
        content()
            .frame(width: width)
            .environment(\.locale, snapshotLocale)
            .environment(\.calendar, snapshotCalendar)
            .environment(\.timeZone, snapshotTimeZone)
            .dynamicTypeSize(.large)
    )
}

/// perceptualPrecision 0.98 tolerates Apple Silicon anti-aliasing without hiding a real change.
var deviceImage: Snapshotting<AnyView, UIImage> {
    Snapshotting<AnyView, UIImage>.image(
        perceptualPrecision: 0.98,
        layout: .sizeThatFits,
        traits: .init(userInterfaceStyle: .light)
    ).asRecorded
}

extension Snapshotting where Format == UIImage {
    /// A capture is extended sRGB in 16-bit floats and a reference is the Display P3 PNG it was
    /// recorded as, and the perceptual comparison reads both without colour management. Comparing
    /// the capture as the PNG it would be recorded as keeps a one-step difference in a shadow from
    /// failing every saturated pixel on the screen.
    var asRecorded: Self {
        Snapshotting(pathExtension: pathExtension, diffing: diffing) { value in
            snapshot(value).map { image in
                image.pngData().flatMap { UIImage(data: $0, scale: image.scale) } ?? image
            }
        }
    }
}

/// The one baseline of a view: English, light, default text size, named `test_<state>.light.png`.
@MainActor
func assertView<Content: View>(
    file: StaticString = #filePath,
    testName: String = #function,
    line: UInt = #line,
    @ViewBuilder _ content: () -> Content
) {
    assertAppSnapshot(
        of: screen(content),
        as: deviceImage,
        named: "light",
        file: file,
        testName: testName,
        line: line
    )
}
