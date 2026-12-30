import AlondraContract
import AlondraFeatures
import XCTest

/// Every connection indicator comes out of one value, so none can contradict another.
final class ConnectionIndicatorsTests: XCTestCase {
    private static let states: [ConnectionState] = [
        .connecting,
        .connected(.thisMac), .connected(.localNetwork), .connected(.tailscale), .connected(.irohRelay),
        .unreachable(.noInternet), .unreachable(.serverUnreachable), .unreachable(.macNotAnswering),
        .unreachable(.alondraNotRunning), .unreachable(.sessionExpired), .unreachable(.accessNotConfirmed),
        .unreachable(.deviceRevoked(macName: "Studio")), .unreachable(.macNotOnNetwork),
        .unreachable(.macChangedIdentity), .unreachable(.localNetworkDenied), .unreachable(.unexpected),
    ]

    func testAScreenWithNoDataOnlySaysItConnectsWhileTheMacHasNotAnswered() {
        for state in Self.states {
            let shown = ConnectionIndicators(state, hasSavedData: false)
            XCTAssertEqual(shown.wait, state.isConnected ? .data : .mac, "\(state)")
        }
    }

    func testNoStateShowsTwoThingsAtOnce() {
        for state in Self.states {
            for hasSavedData in [true, false] {
                let shown = ConnectionIndicators(state, hasSavedData: hasSavedData)
                let context = "\(state), saved data: \(hasSavedData)"
                switch shown.light {
                case .live:
                    XCTAssertEqual(shown.line, .summary, context)
                    XCTAssertEqual(shown.cover, .none, context)
                    XCTAssertTrue(shown.figuresLive, context)
                case .connecting:
                    XCTAssertTrue(shown.line == .connecting || shown.cover == .connecting, context)
                    XCTAssertFalse(shown.figuresLive, context)
                case .down:
                    XCTAssertTrue(shown.line == .savedData(state.problem!, since: nil) || shown.cover == .lost(state.problem!), context)
                    XCTAssertFalse(shown.figuresLive, context)
                }
                XCTAssertFalse(shown.line != .summary && shown.cover != .none,
                               "\(context): a header over saved data and a cover in its place")
                if hasSavedData { XCTAssertEqual(shown.cover, .none, "\(context): saved data stays visible") }
            }
        }
    }

    /// 14 Oct, 08:58: a failed reload of Waiting for You while the Mac answered. The header reads
    /// only the connection state, which says the Mac is answering.
    func testSavedDataIsNeverSaidWhileTheMacAnswers() {
        for route in [ConnectionRoute.thisMac, .localNetwork, .tailscale, .irohRelay] {
            let shown = ConnectionIndicators(.connected(route), hasSavedData: true)
            XCTAssertEqual(shown.light, .live)
            XCTAssertEqual(shown.line, .summary)
        }
    }

    // spec: phone-connection/saved-data/saved-line
    func testSavedDataSaysSinceWhenUntilTheMacConfirmsIt() {
        let since = Date(timeIntervalSince1970: 100)
        let connecting = ConnectionIndicators(.connecting, hasSavedData: true, savedSince: since)
        XCTAssertEqual(connecting.line, .saved(since, .connecting))
        XCTAssertTrue(connecting.showsSavedData)
        let updating = ConnectionIndicators(.connected(.irohRelay), hasSavedData: true, savedSince: since)
        XCTAssertEqual(updating.line, .saved(since, .updating))
        XCTAssertEqual(updating.light, .live)
        XCTAssertTrue(updating.showsSavedData)
        let current = ConnectionIndicators(.connected(.irohRelay), hasSavedData: true)
        XCTAssertEqual(current.line, .summary)
        XCTAssertFalse(current.showsSavedData)
        XCTAssertEqual(ConnectionIndicators(.connected(.irohRelay), hasSavedData: false, savedSince: since).line, .summary)
    }

    // spec: phone-connection/launch/the-app-opens-with-its-saved-screens
    func testSavedDataKeepsItsTimeWhileNothingAnswers() {
        let since = Date(timeIntervalSince1970: 100)
        let shown = ConnectionIndicators(.unreachable(.noInternet), hasSavedData: true, savedSince: since)
        XCTAssertEqual(shown.line, .savedData(.noInternet, since: since))
        XCTAssertTrue(shown.showsSavedData)
    }

    func testTheWindowSubtitleSaysTheSameAsTheHeader() {
        XCTAssertEqual(ConnectionIndicators(.connected(.thisMac), hasSavedData: true).subtitle(summary: "2 nodes working"),
                       "2 nodes working")
        XCTAssertEqual(ConnectionIndicators(.connecting, hasSavedData: true).subtitle(summary: "2 nodes working"),
                       "Connecting…")
        XCTAssertEqual(ConnectionIndicators(.unreachable(.alondraNotRunning), hasSavedData: true).subtitle(summary: "2 nodes working"),
                       "saved data · Alondra isn’t running")
    }

    func testTheMacNotAnsweringWithSavedDataSaysWhyOverIt() {
        let shown = ConnectionIndicators(.unreachable(.macNotAnswering), hasSavedData: true)
        XCTAssertEqual(shown, ConnectionIndicators(.unreachable(.macNotAnswering), hasSavedData: true))
        XCTAssertEqual(shown.light, .down)
        XCTAssertEqual(shown.line, .savedData(.macNotAnswering, since: nil))
        XCTAssertEqual(shown.cover, .none)
    }
}
