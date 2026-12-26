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

    public enum Move: Equatable, Sendable { case up, down, left, right }

    /// The arrow keys: up and down go through the rows shown; right opens a node, or goes into an
    /// open one, and left closes it, or goes to what holds it.
    public mutating func move(_ move: Move, in map: SpecMap) {
        let rows = rows(in: map)
        guard let index = rows.firstIndex(where: { $0.id == selected }) else { return }
        let row = rows[index]
        switch move {
        case .up: if index > 0 { select(rows[index - 1].id, in: map) }
        case .down: if index + 1 < rows.count { select(rows[index + 1].id, in: map) }
        case .right:
            guard row.isExpandable else { return }
            if row.isOpen { select(rows[index + 1].id, in: map) } else { open(row.id) }
        case .left:
            if row.isExpandable, row.isOpen { close(row.id, in: map) }
            else if let parent = row.node.parent { select(parent, in: map) }
        }
    }

    /// A new version of the map arrived: the reader stays on the same node, or on the nearest one
    /// above it that the map still holds.
    public mutating func settle(on map: SpecMap) {
        if map.node(selected) == nil {
            selected = ancestors.last { map.node($0) != nil } ?? map.node(map.selected)?.id ?? map.nodes.first?.id ?? selected
        }
        ancestors = map.ancestors(of: selected).map(\.id)
    }
}
