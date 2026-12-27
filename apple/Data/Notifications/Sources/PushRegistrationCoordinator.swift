// implements: app-resend
import AlondraTransport
import Foundation

/// One APNs token fans out to every approved binding. A selection change does not
/// replace another Mac's registration; logout cancels the whole generation.
@MainActor
public final class PushRegistrationCoordinator {
    public typealias State = RegistrationState
    public private(set) var state: State = .idle
    public var onChange: (@MainActor (State) -> Void)?
    private let preferences: PushPreferencesLedger
    private var clients: [NotificationPayload.Binding: NotificationClient] = [:]
    private var registered: [NotificationPayload.Binding: String] = [:]
    private var generation = 0
    private var task: Task<Void, Never>?
    private var problems: [NotificationPayload.Binding: RegistrationFailure] = [:]
    private var minimums: [NotificationPayload.Binding: UInt64] = [:]
    private var request: Request?
    private var running = false
    private var askedAgain = false

    private struct Request {
        let clients: [NotificationClient]
        let token: String
        let environment: String
        let quietStart: String?
        let quietEnd: String?
    }

    public init(preferences: PushPreferencesLedger) {
        self.preferences = preferences
    }

    public func update(clients next: [NotificationClient], token: String?, environment: String,
                       quietStart: String?, quietEnd: String?) throws {
        guard Set(next.map(\.binding)).count == next.count,
              Set(next.map(\.identity)).count == next.count else { throw Failure.duplicateIdentity }
        clients = Dictionary(uniqueKeysWithValues: next.map { ($0.binding, $0) })
        registered = registered.filter { clients[$0.key] != nil }
        problems = [:]; minimums = [:]
        request = token.map { Request(clients: next, token: $0, environment: environment,
                                      quietStart: quietStart, quietEnd: quietEnd) }
        send(announced: true)
    }

    /// The Mac answered, the network changed, the app came to the front or a push arrived:
    /// whatever failed in a way that can clear goes again now.
    public func retry() {
        if running { askedAgain = true; return }
        guard problems.values.contains(where: \.retries) else { return }
        send(announced: false)
    }

    /// A try that only repeats a failed one keeps showing the failure until it ends.
    private func send(announced: Bool) {
        generation += 1
        let current = generation
        let previous = task
        previous?.cancel()
        askedAgain = false
        guard let request, !request.clients.isEmpty else { running = false; setState(.idle); return }
        running = true
        task = Task {
            // Keep token upserts ordered even if a transport ignores cancellation.
            await previous?.value
            guard current == generation, !Task.isCancelled else { return }
            if announced { setState(.sending) }
            while true {
                var learned = false
                for client in request.clients {
                    guard current == generation, !Task.isCancelled else { return }
                    if let problem = problems[client.binding], !problem.retries { continue }
                    let fingerprint = "\(client.identity)|\(client.binding.value)|\(request.token)|\(request.environment)|\(request.quietStart ?? "off")|\(request.quietEnd ?? "off")"
                    if registered[client.binding] == fingerprint { continue }
                    do {
                        let revision = try await preferences.reserve(identity: client.identity, binding: client.binding.value,
                            quietStart: request.quietStart, quietEnd: request.quietEnd, newerThan: minimums[client.binding] ?? 0)
                        try Task.checkCancellation()
                        try await client.register(request.token, request.environment, request.quietStart, request.quietEnd, revision)
                        guard current == generation, !Task.isCancelled,
                              clients[client.binding]?.identity == client.identity else { return }
                        registered[client.binding] = fingerprint
                        problems[client.binding] = nil
                    } catch {
                        guard current == generation, !Task.isCancelled else { return }
                        let problem = RegistrationFailure.classify(error, operation: .mac)
                        // The Mac named a newer revision: nothing has to change before going again.
                        if case .stalePreferences(let revision) = problem.reason,
                           revision > (minimums[client.binding] ?? 0) {
                            minimums[client.binding] = revision
                            learned = true
                        }
                        problems[client.binding] = problem
                    }
                }
                guard current == generation, !Task.isCancelled else { return }
                let remaining = request.clients.compactMap { problems[$0.binding] }
                setState(remaining.isEmpty ? .registered : .failed(remaining))
                let again = learned || (askedAgain && remaining.contains(where: \.retries))
                askedAgain = false
                if !again { running = false; return }
            }
        }
    }

    /// The relay drops a registration once APNs calls its token dead, so a registration this
    /// process already sent may no longer exist: the next update sends every binding again.
    public func expireRegistrations() { registered = [:] }

    public func clear() {
        generation += 1
        clients = [:]; registered = [:]; problems = [:]; minimums = [:]
        request = nil; running = false; askedAgain = false
        task?.cancel()
        setState(.idle)
    }

    func waitForPendingRegistration() async { await task?.value }
    private func setState(_ state: State) {
        guard state != self.state else { return }
        self.state = state
        onChange?(state)
    }

    enum Failure: LocalizedError, Equatable {
        case duplicateIdentity
        var errorDescription: String? {
            String(localized: "Two linked Macs look like the same Mac. Remove one in Settings and link it again.")
        }
    }
}
