// implements: phone-connection/launch
import SwiftUI

/// Tells the app coming back from the app opening, which passes through the same phases: opening
/// already asks for everything, and trying again would ask for it twice.
struct ForegroundReturns {
    private var wasActive: Bool?

    mutating func isBack(from old: ScenePhase, to new: ScenePhase) -> Bool {
        let before = wasActive ?? (old == .active)
        wasActive = before || new == .active
        return before && new == .active
    }
}
