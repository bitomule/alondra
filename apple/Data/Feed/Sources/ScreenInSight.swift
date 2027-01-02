// implements: phone-connection/ahead
import AlondraContract

/// A row in sight that leads to a screen, which can be asked for before the row is tapped.
public struct ScreenInSight: Hashable, Sendable {
    public let key: ViewKey
    /// What the row says of its screen: another mark means the Mac said the row changed.
    public let mark: String

    public init(key: ViewKey, mark: String) {
        self.key = key
        self.mark = mark
    }

    /// Nil for a link that leads somewhere else than a card, a task or its specs.
    public init?(_ link: Link?, mark: String) {
        guard case .view(let key)? = link,
              ["card:", "pull_request:", "task:", "task_specs:"].contains(where: key.hasPrefix) else { return nil }
        self.init(key: ViewKey(rawValue: key), mark: mark)
    }
}
