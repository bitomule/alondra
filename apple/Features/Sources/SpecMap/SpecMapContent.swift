// implements: spec-map-apps
import AlondraContract

/// What the screen of a node holds.
public struct SpecMapContent: Equatable, Sendable {
    public struct Group: Equatable, Sendable, Identifiable {
        public let id: String
        public let title: String?
        public let nodes: [MapNode]
    }

    public var blocks: [MapBlock]
    /// The nodes under this one that none of its blocks leads to.
    public var groups: [Group]
}

public extension SpecMap {
    /// The summary leads to every group of the map with its nodes, so the lines that would list the
    /// same nodes, or the changes the bar already counts, are left out.
    func content(of node: MapNode) -> SpecMapContent {
        guard node.kind != .summary else {
            let blocks = node.blocks.filter { block in
                switch block {
                case .requested: false
                case .lines(_, let lines): !lines.allSatisfy { $0.node.flatMap(self.node) != nil || $0.detail != nil }
                default: true
                }
            }
            let groups = nodes.filter { $0.kind == .group }.map { SpecMapContent.Group(id: $0.id, title: $0.title, nodes: children(of: $0.id)) }
            return SpecMapContent(blocks: blocks, groups: groups.filter { !$0.nodes.isEmpty })
        }
        let blocks = node.blocks.filter { if case .requested = $0 { false } else { true } }
        let linked = Set(blocks.flatMap { block -> [String] in
            switch block {
            case .lines(_, let lines): lines.compactMap(\.node)
            case .facts(let facts): facts.compactMap(\.node)
            default: []
            }
        })
        let rest = children(of: node.id).filter { !linked.contains($0.id) }
        return SpecMapContent(blocks: blocks, groups: rest.isEmpty ? [] : [SpecMapContent.Group(id: node.id, title: nil, nodes: rest)])
    }
}
