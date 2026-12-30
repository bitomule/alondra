import AlondraContract
@testable import AlondraTransport
@testable import AlondraFeed
import Foundation
import XCTest

final class ConnectionMonitorTests: XCTestCase {
    private let request = try! APIRequest(endpoint: Endpoint<Data>.data(.get, path: ["capabilities"]), operationID: "read-1")

    /// 15 Oct, iPhone Settings: «Your Mac didn’t accept this device’s alerts». The monitor hid the
    /// relay's push registration, so every registration failed before it was sent.
    func testPushRegistrationGoesThroughTheMonitorToTheRelayAndTheMac() async throws {
        let inner = PushRecordingOperations()
        let monitored = MonitoredOperations(inner, monitor: ConnectionMonitor { _ in .unexpected }) { .irohRelay }
        let api = AlondraAPIClient(serviceURL: URL(string: "https://example.test")!, deviceID: "phone-1", operations: monitored)
        try await api.registerServicePush(token: "abcd", environment: "sandbox", binding: String(repeating: "A", count: 43),
                                          preferencesRevision: 1)
        let registered = await inner.registered
        let paths = await inner.paths
        XCTAssertEqual(registered, ["abcd"])
        XCTAssertEqual(paths, ["/device/push-binding"])
    }

    func testAnyAnswerFromTheMacMeansItIsAnswering() async throws {
        let (monitor, operations) = make(answers: [.success(.completed(status: 404, body: Data()))])
        _ = try await operations.perform(request)
        let state = await monitor.state
        XCTAssertEqual(state, .connected(.tailscale))
    }

    func testAReadTheRelayCouldNotGetAnsweredCountsAsTheMacNotAnswering() async throws {
        let (monitor, operations) = make(answers: [.success(.unknown)])
        _ = try await operations.perform(request)
        await monitor.handle(.noticeDue)
        let state = await monitor.state
        XCTAssertEqual(state, .unreachable(.macNotAnswering))
    }

    func testTheCauseIsNotToldUntilThirtySecondsWithoutTheMac() async throws {
        let clock = ManualClock()
        let monitor = ConnectionMonitor(clock: clock) { _ in .macNotAnswering }
        let operations = MonitoredOperations(ScriptedOperations([.success(.unknown)]), monitor: monitor) { .tailscale }
        _ = try await operations.perform(request)
        let before = await monitor.state
        XCTAssertEqual(before, .connecting)
        let asked = await clock.waitForSleep()
        XCTAssertEqual(asked, ConnectionMachine.noticeAfter)

        await clock.fire()
        try await Task.sleep(for: .milliseconds(50))
        let after = await monitor.state
        XCTAssertEqual(after, .unreachable(.macNotAnswering))
    }

    func testAnAnswerCancelsTheNotice() async throws {
        let clock = ManualClock()
        let monitor = ConnectionMonitor(clock: clock) { _ in .macNotAnswering }
        await monitor.handle(.transportLost)
        await monitor.handle(.answered(.tailscale))
        await clock.fire()
        try await Task.sleep(for: .milliseconds(50))
        let state = await monitor.state
        XCTAssertEqual(state, .connected(.tailscale))
    }

    func testAnErrorIsClassifiedOnce() async throws {
        let (monitor, operations) = make(answers: [.failure(URLError(.notConnectedToInternet))], problem: .noInternet)
        _ = try? await operations.perform(request)
        let state = await monitor.state
        XCTAssertEqual(state, .unreachable(.noInternet))
        XCTAssertEqual(monitor.problem(for: URLError(.notConnectedToInternet)), .noInternet)
    }

    func testACancelledRequestSaysNothingAboutTheMac() async throws {
        let (monitor, operations) = make(answers: [.failure(CancellationError())], problem: .sessionExpired)
        _ = try? await operations.perform(request)
        let state = await monitor.state
        XCTAssertEqual(state, .connecting)
    }

    func testNothingToRecoverSaysNothingAboutTheMac() async throws {
        let (monitor, operations) = make(answers: [.success(.unknown)], problem: .sessionExpired)
        _ = try await operations.recover(request)
        let state = await monitor.state
        XCTAssertEqual(state, .connecting)
    }

    func testARefusalIsToldEvenWhenTheMacAnsweredSomethingNewerMeanwhile() async {
        let monitor = ConnectionMonitor { _ in .deviceRevoked(macName: nil) }
        let refusals = await monitor.refusals()
        let longPoll = await monitor.begin()
        await monitor.handle(.answered(.tailscale))
        await monitor.failed(DirectSessionError.deviceRevoked, ticket: longPoll)
        let later = await monitor.refusals()
        await monitor.stop()

        var told = [0, 0]
        for await _ in refusals { told[0] += 1 }
        for await _ in later { told[1] += 1 }
        XCTAssertEqual(told, [1, 1])
    }

    func testEveryWatcherEndsOnTheSameState() async throws {
        let (monitor, operations) = make(answers: [.success(.completed(status: 200, body: Data()))])
        let first = await monitor.states()
        let second = await monitor.states()
        _ = try await operations.perform(request)
        await monitor.handle(.networkLost)
        await monitor.stop()
        var seen: [[ConnectionState]] = []
        for stream in [first, second] {
            var states: [ConnectionState] = []
            for await state in stream { states.append(state) }
            seen.append(states)
        }
        XCTAssertEqual(seen[0].last, .unreachable(.noInternet))
        XCTAssertEqual(seen[1].last, .unreachable(.noInternet))
    }

    private func make(answers: [Result<APIResponse, any Error>],
                      problem: ConnectionProblem = .macNotAnswering) -> (ConnectionMonitor, MonitoredOperations) {
        let monitor = ConnectionMonitor { _ in problem }
        return (monitor, MonitoredOperations(ScriptedOperations(answers), monitor: monitor) { .tailscale })
    }
}

private actor ScriptedOperations: OperationAPI {
    private var answers: [Result<APIResponse, any Error>]
    init(_ answers: [Result<APIResponse, any Error>]) { self.answers = answers }

    func perform(_ request: APIRequest) async throws -> APIResponse { try answers.removeFirst().get() }
    func recover(_ request: APIRequest) async throws -> APIResponse { try answers.removeFirst().get() }
}

private actor PushRecordingOperations: OperationAPI, PushRegistrationAPI {
    private(set) var registered: [String] = []
    private(set) var paths: [String] = []

    func perform(_ request: APIRequest) async throws -> APIResponse {
        paths.append(request.path)
        return .completed(status: 204, body: Data())
    }

    func registerServicePush(token: String, environment: String, binding: String) async throws {
        registered.append(token)
    }
}

/// A clock that only moves when a test says so: the one sleeper wakes on `fire()`.
private final class ManualClock: Clock, @unchecked Sendable {
    struct Instant: InstantProtocol {
        var offset: Duration
        func advanced(by duration: Duration) -> Instant { Instant(offset: offset + duration) }
        func duration(to other: Instant) -> Duration { other.offset - offset }
        static func < (lhs: Instant, rhs: Instant) -> Bool { lhs.offset < rhs.offset }
    }

    private let lock = NSLock()
    private var sleepers: [(Duration, CheckedContinuation<Void, any Error>)] = []
    var now: Instant { Instant(offset: .zero) }
    var minimumResolution: Duration { .zero }

    func sleep(until deadline: Instant, tolerance: Duration?) async throws {
        try await withCheckedThrowingContinuation { continuation in
            lock.withLock { sleepers.append((deadline.offset, continuation)) }
        }
    }

    func waitForSleep() async -> Duration {
        while true {
            if let asked = lock.withLock({ sleepers.first?.0 }) { return asked }
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    func fire() async {
        let woken = lock.withLock { let all = sleepers; sleepers = []; return all }
        for (_, continuation) in woken { continuation.resume() }
    }
}
