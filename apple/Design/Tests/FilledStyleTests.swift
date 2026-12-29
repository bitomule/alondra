import AlondraDesign
import SwiftUI
import XCTest

@MainActor
final class FilledStyleTests: XCTestCase {
    private func pixels(disabled: Bool) throws -> Data {
        let button = Button("Update") {}.buttonStyle(FilledStyle(tint: .orange)).disabled(disabled).padding()
        let image = try XCTUnwrap(ImageRenderer(content: button).cgImage)
        return try XCTUnwrap(image.dataProvider?.data) as Data
    }

    func testAButtonThatCannotBePressedLooksDifferent() throws {
        XCTAssertEqual(try pixels(disabled: false), try pixels(disabled: false))
        XCTAssertNotEqual(try pixels(disabled: true), try pixels(disabled: false))
    }
}
