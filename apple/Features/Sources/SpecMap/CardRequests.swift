// implements: spec-map-apps
import AlondraContract
import Foundation

/// What a card that waits says of the changes asked of the agent: which can be asked for and sent,
/// how many wait, and the view its map is in.
public struct CardRequests: Equatable, Sendable {
    public static let sectionID = "requests"

    let map: ViewKey
    let actions: [WireAction]
    let line: String?

    init?(_ document: ViewDocument) {
        guard let section = document.sections.first(where: { $0.id == Self.sectionID }), let map = document.specsKey else { return nil }
        self.map = map
        actions = section.items.flatMap { item -> [WireAction] in if case .actions(let bar) = item { bar.actions } else { [] } }
        line = section.items.lazy.compactMap { item -> String? in if case .notice(let notice) = item { notice.text } else { nil } }.first
        guard !actions.isEmpty else { return nil }
    }

    /// A map with nothing in it but what the card allows.
    var unread: SpecMap { SpecMap(stage: "", summary: "", nodes: [], selected: "", actions: actions) }
}

public extension ViewDocument {
    /// The view of the specs one of its buttons opens.
    var specsKey: ViewKey? {
        sections.lazy.flatMap(\.items).flatMap { item -> [WireAction] in
            switch item {
            case .card(let card): card.actions + card.more
            case .actions(let bar): bar.actions
            default: []
            }
        }.compactMap { action -> ViewKey? in
            guard case .view(let key)? = action.link, DetailRoute.Kind(key: ViewKey(rawValue: key)) == .taskSpecs else { return nil }
            return ViewKey(rawValue: key)
        }.first
    }
}
