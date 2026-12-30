// implements: card-reading
import AlondraiOSUI
import XCTest

final class ButtonRowTests: XCTestCase {
    private func widths(_ ideal: [CGFloat], largest: [CGFloat]? = nil, sharing available: CGFloat) -> [CGFloat] {
        ButtonRow.widths(ideal: ideal, largest: largest ?? ideal.map { _ in .infinity }, sharing: available)
    }

    func test_buttonsThatFitTheirShareSplitTheRowEvenly() {
        XCTAssertEqual(widths([90, 60, 80], sharing: 300), [100, 100, 100])
    }

    func test_aButtonThatNeedsMoreThanItsShareKeepsItsWordsWhole() {
        XCTAssertEqual(widths([140, 60, 80], sharing: 300), [140, 80, 80])
    }

    func test_theRestShareAgainWhenAnotherOneNeedsMore() {
        XCTAssertEqual(widths([140, 90, 50], sharing: 300), [140, 90, 70])
    }

    func test_aViewThatDoesNotStretchKeepsItsWidth() {
        XCTAssertEqual(widths([60, 60, 40], largest: [.infinity, .infinity, 40], sharing: 300), [130, 130, 40])
    }
}
