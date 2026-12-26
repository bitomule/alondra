// implements: spec-map-apps
import AlondraContract
import ComposableArchitecture

/// How the nodes of a map stand on a stack of the iPhone: over the screen that loads the map, each
/// with that screen's map, and only while the map still holds them.
enum SpecMapStack {
    typealias Path = StackState<DetailRoute.State>

    /// The screen that loads the map the element `id` shows.
    static func host(of id: StackElementID, in path: Path) -> StackElementID? {
        guard let index = path.ids.firstIndex(of: id) else { return nil }
        return path.ids[...index].last { path[id: $0]?.isSpecNode == false }
    }

    /// Opens a node from the element `id`: from the screen of the map, or the card it belongs to,
    /// with everything above it on the back stack, and from another node over the one that led to it.
    /// The screen of the map is its summary already; a card is not.
    static func open(_ node: String, from id: StackElementID, in path: inout Path) {
        guard let host = host(of: id, in: path), let specs = path[id: host]?.specs, specs.map.node(node) != nil else { return }
        if id == host {
            path.pop(to: host)
            let screens = specs.map.screens(to: node), isSummary = if case .legacy = path[id: host] { true } else { false }
            for screen in isSummary ? screens.dropFirst() : screens[...] { path.append(.specNode(SpecNodeFeature.State(node: screen.id, specs: specs))) }
            return
        }
        guard case .specNode(let current) = path[id: id], current.node != node else { return }
        path.pop(to: id)
        let chain = specs.map.screens(to: node).map(\.id)
        let below = chain.firstIndex(of: current.node).map { chain[($0 + 1)...] } ?? [node]
        for screen in below { path.append(.specNode(SpecNodeFeature.State(node: screen, specs: specs))) }
    }

    /// Hands every node the map its screen holds now; one that is gone leaves with what stood over it.
    static func settle(_ path: inout Path) {
        var specs: SpecMapFeature.State?
        for id in path.ids {
            guard case .specNode(var node) = path[id: id] else {
                let next = path.ids.firstIndex(of: id).map { path.ids.index(after: $0) }
                let covered = next.map { $0 < path.ids.endIndex && path[id: path.ids[$0]]?.isSpecNode == true } ?? false
                path[id: id]?.cover(covered)
                specs = path[id: id]?.specs
                continue
            }
            guard let specs, specs.map.node(node.node) != nil else {
                path.pop(from: id)
                return settle(&path)
            }
            let isOnTop = id == path.ids.last
            guard node.specs != specs || node.isOnTop != isOnTop else { continue }
            node.specs = specs
            node.isOnTop = isOnTop
            path[id: id] = .specNode(node)
        }
    }
}
