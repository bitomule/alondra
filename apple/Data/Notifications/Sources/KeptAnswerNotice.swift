// implements: app-resend
import Foundation

/// The notice that an answer given from a notification is still on this device. It is handed to
/// the system, which shows it even with the app suspended, once the answer has waited `delay`;
/// an answer that arrives withdraws it, so a silent retry is never announced before then.
public struct KeptAnswerNotice: Sendable {
    public static let delay: TimeInterval = 30

    private let schedule: @Sendable (_ id: String, _ delay: TimeInterval) async -> Void
    private let withdraw: @Sendable (_ id: String) async -> Void

    public init(schedule: @escaping @Sendable (String, TimeInterval) async -> Void,
                withdraw: @escaping @Sendable (String) async -> Void) {
        self.schedule = schedule
        self.withdraw = withdraw
    }

    /// Returns once the notice is scheduled; the task it returns ends when the answer does.
    @discardableResult
    public func wait(for id: String, arrival: @escaping @Sendable () async -> Bool) async -> Task<Void, Never> {
        await schedule(id, Self.delay)
        return Task {
            if await arrival() { await withdraw(id) }
        }
    }
}
