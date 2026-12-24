import Foundation
import Synchronization

/// How far one Mac's clock is from this device's, as that Mac last reported it: requests are
/// sealed to expire on the Mac's time, not on this device's.
final class MacClock: Sendable {
    /// A difference beyond this is a wrong clock worth telling the person about.
    static let notableSkewMilliseconds: Int64 = 5_000

    private let offset = Mutex<Int64>(0)
    private let local: @Sendable () -> UInt64

    init(local: @escaping @Sendable () -> UInt64) { self.local = local }

    var now: UInt64 { UInt64(max(0, Int64(clamping: local()) &+ offset.withLock { $0 })) }

    /// The Mac's clock minus this device's, once it is far enough to tell.
    var notableSkew: Int64? {
        let value = offset.withLock { $0 }
        return abs(value) >= Self.notableSkewMilliseconds ? value : nil
    }

    func learn(macNowMilliseconds: UInt64) {
        offset.withLock { $0 = Int64(clamping: macNowMilliseconds) &- Int64(clamping: local()) }
    }
}
