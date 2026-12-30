@testable import AlondraFeatures
import SwiftUI
import Testing

struct ForegroundReturnsTests {
    private func returns(_ phases: [ScenePhase]) -> [Bool] {
        var returns = ForegroundReturns()
        return zip(phases, phases.dropFirst()).map { returns.isBack(from: $0, to: $1) }
    }

    // spec: phone-connection/launch/opening-a-screen-asks-the-mac-for-it-once
    @Test func openingTheAppIsNotComingBackToIt() {
        #expect(returns([.background, .inactive, .active]) == [false, false])
        #expect(returns([.inactive, .active]) == [false])
    }

    @Test func everyReturnAfterwardsIs() {
        #expect(returns([.inactive, .active, .inactive, .background, .inactive, .active]) == [false, false, false, false, true])
        #expect(returns([.active, .inactive, .active]) == [false, true], "a scene that was already active when first seen")
    }
}
