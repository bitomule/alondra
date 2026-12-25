// implements: spec-map-apps
import AlondraContract

/// Where the reader stands in the map of a task's specs. Every move is made on the map the app
/// already holds, so none asks the daemon for anything.
public struct SpecMapPosition: Equatable, Sendable {
    public struct TreeRow: Equatable, Sendable, Identifiable {
        public let node: MapNode
        public let depth: Int
        public let isExpandable: Bool
        public let isOpen: Bool
        public var id: String { node.id }
    }

    public private(set) var selected: String
    /// From the root down to the parent of the selected node, as the last map held them.
    private var ancestors: [String] = []
    private var opened: Set<String> = []
    private var closed: Set<String> = []

    public init(map: SpecMap, selecting id: String? = nil) {
        selected = map.selected
        settle(on: map)
        if let id { select(id, in: map) }
    }

    /// The nodes the tree shows, in the order the daemon listed them.
    public func rows(in map: SpecMap) -> [TreeRow] {
        let parents = Set(map.nodes.compactMap(\.parent))
        var depthUnder: [String: Int] = [:]
        var rows: [TreeRow] = []
        for node in map.nodes {
            guard let depth = node.parent.map({ depthUnder[$0] }) ?? 0 else { continue }
            let open = isOpen(node)
            if open { depthUnder[node.id] = depth + 1 }
            rows.append(TreeRow(node: node, depth: depth, isExpandable: parents.contains(node.id), isOpen: open))
        }
        return rows
    }

    public func isOpen(_ node: MapNode) -> Bool {
        !closed.contains(node.id) && (opened.contains(node.id) || node.open)
    }

    /// Goes to a node and opens what is above it, so the tree shows it.
    public mutating func select(_ id: String, in map: SpecMap) {
        guard map.node(id) != nil else { return }
        selected = id
        ancestors = map.ancestors(of: id).map(\.id)
        closed.subtract(ancestors)
        opened.formUnion(ancestors)
    }

    public mutating func open(_ id: String) {
        closed.remove(id)
        opened.insert(id)
    }

    /// Closes a node; the selection never stays on a row the tree no longer shows.
    public mutating func close(_ id: String, in map: SpecMap) {
        opened.remove(id)
        closed.insert(id)
        guard ancestors.contains(id) else { return }
        selected = id
        ancestors = map.ancestors(of: id).map(\.id)
    }

    /// A new version of the map arrived: the reader stays on the same node, or on the nearest one
    /// above it that the map still holds.
    public mutating func settle(on map: SpecMap) {
        if map.node(selected) == nil {
            selected = ancestors.last { map.node($0) != nil } ?? map.node(map.selected)?.id ?? map.nodes.first?.id ?? selected
        }
        ancestors = map.ancestors(of: selected).map(\.id)
    }

    /// The screens of the iPhone from the summary to the selected node. A group is a heading of the
    /// summary, not a screen.
    public func screens(in map: SpecMap) -> [MapNode] {
        let root = map.nodes.first { $0.kind == .summary }
        return ([root] + ancestors.map(map.node) + [map.node(selected)])
            .compactMap(\.self)
            .filter { $0.kind != .group }
            .reduce(into: []) { screens, node in if screens.last?.id != node.id { screens.append(node) } }
    }

    /// «billing › Partial refunds»: the titles above the selected node and its own.
    public func path(in map: SpecMap) -> [String] {
        (ancestors.map(map.node) + [map.node(selected)]).compactMap(\.self).filter { $0.kind != .group }.map(\.title)
    }
}
