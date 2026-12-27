// implements: diagram-marks
/// What VoiceOver reads for a diagram, as data: the app turns it into translated sentences.
public struct MermaidSummary: Sendable, Equatable {
    public enum Kind: Sendable, Equatable {
        case flowchart, sequence, state, classDiagram
    }

    public enum Endpoint: Sendable, Equatable {
        case node(String)
        /// A box the diagram marks as added, changed or removed, its text without the symbol.
        case marked(String, ChangeMark)
        /// A state diagram's `[*]` as a source.
        case start
        /// A state diagram's `[*]` as a target.
        case end
    }

    /// An edge, transition, relation or message, with the labels of its ends.
    public struct Connection: Sendable, Equatable {
        public var from: Endpoint
        public var to: Endpoint
        public var label: String?
        public var mark: ChangeMark?

        public init(from: Endpoint, to: Endpoint, label: String?, mark: ChangeMark? = nil) {
            self.from = from
            self.to = to
            self.label = label
            self.mark = mark
        }
    }

    public var kind: Kind
    public var title: String?
    public var description: String?
    /// Nodes, participants, states or classes.
    public var nodeCount: Int
    /// In the order the diagram declares them; messages in the order they are sent.
    public var connections: [Connection]
    /// The marked boxes no connection names.
    public var unconnected: [Endpoint]

    public init(
        kind: Kind, title: String?, description: String?, nodeCount: Int, connections: [Connection], unconnected: [Endpoint] = []
    ) {
        self.kind = kind
        self.title = title
        self.description = description
        self.nodeCount = nodeCount
        self.connections = connections
        self.unconnected = unconnected
    }
}

extension Diagram {
    public var summary: MermaidSummary {
        func spoken(_ text: String) -> String {
            text.split(separator: "\n").joined(separator: " ")
        }
        func optional(_ text: String?) -> String? {
            guard let text, !text.isEmpty else { return nil }
            return spoken(text)
        }
        func box(_ label: String, _ mark: ChangeMark?) -> MermaidSummary.Endpoint {
            guard let mark else { return .node(spoken(label)) }
            return .marked(spoken(mark.stripping(label)), mark)
        }
        func connection(
            _ from: MermaidSummary.Endpoint, _ to: MermaidSummary.Endpoint, _ label: String?, _ mark: ChangeMark?
        ) -> MermaidSummary.Connection {
            .init(from: from, to: to, label: optional(mark.map { $0.stripping(label ?? "") } ?? label), mark: mark)
        }
        let accessibility = self.accessibility
        func summary(
            _ kind: MermaidSummary.Kind, nodeCount: Int, _ connections: [MermaidSummary.Connection],
            marked: [MermaidSummary.Endpoint] = []
        ) -> MermaidSummary {
            let connected = connections.flatMap { [$0.from, $0.to] }
            return MermaidSummary(
                kind: kind, title: accessibility.title, description: accessibility.description, nodeCount: nodeCount,
                connections: connections, unconnected: marked.filter { !connected.contains($0) }
            )
        }
        switch self {
        case .flowchart(let chart):
            var names = Dictionary(uniqueKeysWithValues: chart.subgraphs.map { ($0.id, MermaidSummary.Endpoint.node(spoken($0.title))) })
            for node in chart.nodes { names[node.id] = box(node.label, node.mark) }
            return summary(
                .flowchart, nodeCount: chart.nodes.count,
                chart.edges.map { edge in
                    connection(names[edge.from] ?? .node(spoken(edge.from)), names[edge.to] ?? .node(spoken(edge.to)),
                               edge.label, edge.mark)
                },
                marked: chart.nodes.filter { $0.mark != nil }.compactMap { names[$0.id] }
            )
        case .sequence(let sequence):
            let names = Dictionary(uniqueKeysWithValues: sequence.participants.map { ($0.id, $0.label) })
            return summary(
                .sequence, nodeCount: sequence.participants.count,
                sequence.messages.map { message in
                    connection(.node(spoken(names[message.from] ?? message.from)), .node(spoken(names[message.to] ?? message.to)),
                               message.text, ChangeMark.prefix(of: message.text)?.mark)
                }
            )
        case .state(let diagram):
            var names = Dictionary(uniqueKeysWithValues: diagram.composites.map { ($0.id, MermaidSummary.Endpoint.node(spoken($0.label))) })
            for state in diagram.states {
                switch state.kind {
                case .start: names[state.id] = .start
                case .end: names[state.id] = .end
                default: names[state.id] = box(state.label.isEmpty ? state.id : state.label, state.mark)
                }
            }
            let real = diagram.states.filter { $0.kind != .start && $0.kind != .end }.count
            return summary(
                .state, nodeCount: real + diagram.composites.count,
                diagram.transitions.map { transition in
                    connection(names[transition.from] ?? .node(spoken(transition.from)),
                               names[transition.to] ?? .node(spoken(transition.to)), transition.label, transition.mark)
                },
                marked: diagram.states.filter { $0.mark != nil }.compactMap { names[$0.id] }
            )
        case .classDiagram(let diagram):
            let names = Dictionary(uniqueKeysWithValues: diagram.classes.map { ($0.id, box($0.label, $0.mark)) })
            return summary(
                .classDiagram, nodeCount: diagram.classes.count,
                diagram.relations.map { relation in
                    connection(names[relation.from] ?? .node(relation.from), names[relation.to] ?? .node(relation.to),
                               relation.label, relation.mark)
                },
                marked: diagram.classes.filter { $0.mark != nil }.compactMap { names[$0.id] }
            )
        }
    }
}
