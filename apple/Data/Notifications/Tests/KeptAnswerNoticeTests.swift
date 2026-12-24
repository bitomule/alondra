import AlondraNotifications
import Foundation
import Testing

/// The system's pending notifications on a clock the test moves.
private actor VirtualCenter {
    private var now: TimeInterval = 0
    private var scheduled: [String: TimeInterval] = [:]
    private(set) var shown: [String] = []

    func schedule(_ id: String, after delay: TimeInterval) { scheduled[id] = now + delay }
    func withdraw(_ id: String) {
        scheduled[id] = nil
        shown.removeAll { $0 == id }
    }
    func advance(_ seconds: TimeInterval) {
        now += seconds
        for (id, due) in scheduled where due <= now {
            shown.append(id)
            scheduled[id] = nil
        }
    }

    nonisolated var notice: KeptAnswerNotice {
        KeptAnswerNotice(schedule: { await self.schedule($0, after: $1) }, withdraw: { await self.withdraw($0) })
    }
}

@Suite struct KeptAnswerNoticeTests {
    // spec: app-resend/delivery/kept-notice [unit]
    @Test func anAnswerStillWaitingIsOnlyAnnouncedAfterThirtySeconds() async {
        let center = VirtualCenter()
        let waiting = await center.notice.wait(for: "kept") { false }
        await waiting.value
        await center.advance(29)
        #expect(await center.shown.isEmpty)
        await center.advance(1)
        #expect(await center.shown == ["kept"])
    }

    // spec: app-resend/delivery/kept-notice [unit]
    @Test func anAnswerThatArrivesBeforeThenIsNeverAnnounced() async {
        let center = VirtualCenter()
        let waiting = await center.notice.wait(for: "kept") { true }
        await waiting.value
        await center.advance(60)
        #expect(await center.shown.isEmpty)
    }
}
