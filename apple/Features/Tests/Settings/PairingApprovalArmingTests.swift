import AlondraFeatures
import Foundation
import Testing

struct PairingApprovalArmingTests {
    private let shownAt = Date(timeIntervalSinceReferenceDate: 800_000_000)

    @Test func allowWaitsForTheRequestToBeOnScreenForAMoment() {
        let arming = PairingApprovalArming(shownAt: shownAt)
        #expect(!arming.canAllow(at: shownAt))
        #expect(!arming.canAllow(at: shownAt.addingTimeInterval(1.499)))
        #expect(arming.canAllow(at: shownAt.addingTimeInterval(1.5)))
        #expect(arming.canAllow(at: shownAt.addingTimeInterval(60)))
    }
}
