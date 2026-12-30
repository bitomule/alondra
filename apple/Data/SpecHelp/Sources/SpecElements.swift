/// What a project is made of, as an editor of elements shows it: Probata's graph, read whole.
public struct SpecElements: Decodable, Equatable, Sendable {
    public let components: [Component]
    public let rules: [Rule]
    public let machines: [Machine]
    public let events: [Event]
    public let decisions: [Decision]

    public struct Source: Decodable, Equatable, Sendable {
        public let file: String
        /// From one.
        public let line: Int
    }

    public struct Component: Decodable, Equatable, Sendable {
        public let id: String
        public let description: String?
        public let source: Source?
    }

    public struct Rule: Decodable, Equatable, Sendable {
        /// `component/name`, as a problem names its element.
        public let reference: String
        public let component: String
        /// The rule it is under, as `component/name`.
        public let parent: String?
        public let title: String
        public let description: String?
        /// The steps it takes from the rules above it, before its own.
        public let background: [Step]
        public let given: [Step]
        public let when: [String]
        public let then: [String]
        public let examples: Examples?
        /// What proves it: the names of what runs its tests and of its judgments.
        public let provedBy: [String]
        /// The decisions it rests on, as `component/name`.
        public let restsOn: [String]
        public let source: Source
    }

    public struct Step: Decodable, Equatable, Sendable {
        public let text: String
        public let table: [[String]]?
    }

    public struct Examples: Decodable, Equatable, Sendable {
        public let columns: [String]
        public let rows: [[String]]
    }

    public struct Machine: Decodable, Equatable, Sendable {
        public let reference: String
        public let component: String
        public let name: String
        public let states: [State]
        public let source: Source
    }

    public struct State: Decodable, Equatable, Sendable {
        public let name: String
        public let isInitial: Bool
        public let isFinal: Bool
    }

    /// What moves a machine from one state to another.
    public struct Event: Decodable, Equatable, Sendable {
        public let reference: String
        public let component: String
        /// The name of its machine, in the same component.
        public let machine: String
        public let name: String
        public let transitions: [Transition]
    }

    public struct Transition: Decodable, Equatable, Sendable {
        public let from: [String]
        public let to: String
        public let guardLabel: String?
    }

    public struct Decision: Decodable, Equatable, Sendable {
        public let reference: String
        public let component: String
        public let title: String
        public let status: String
        public let body: String
        public let supersedes: String?
        public let supersededBy: String?
        public let source: Source
    }
}

extension SpecElements.Rule {
    private enum CodingKeys: String, CodingKey {
        case reference = "ref", component, parent, title, description, background, given, examples, properties, source
        case restsOn = "rests_on"
    }

    private struct Properties: Decodable {
        let when: OneOrMore?
        let then: OneOrMore?
        let verify: [String]?
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        let properties = try values.decode(Properties.self, forKey: .properties)
        reference = try values.decode(String.self, forKey: .reference)
        component = try values.decode(String.self, forKey: .component)
        parent = try values.decodeIfPresent(String.self, forKey: .parent)
        title = try values.decode(String.self, forKey: .title)
        description = try values.decodeIfPresent(String.self, forKey: .description)
        background = try values.decodeIfPresent([SpecElements.Step].self, forKey: .background) ?? []
        given = try values.decodeIfPresent([SpecElements.Step].self, forKey: .given) ?? []
        when = properties.when?.texts ?? []
        then = properties.then?.texts ?? []
        examples = try values.decodeIfPresent(SpecElements.Examples.self, forKey: .examples)
        provedBy = properties.verify ?? []
        restsOn = try values.decodeIfPresent([String].self, forKey: .restsOn) ?? []
        source = try values.decode(SpecElements.Source.self, forKey: .source)
    }
}

/// Probata gives one step as a text and several as a list.
private struct OneOrMore: Decodable {
    let texts: [String]

    init(from decoder: any Decoder) throws {
        let value = try decoder.singleValueContainer()
        texts = if let text = try? value.decode(String.self) { [text] } else { try value.decode([String].self) }
    }
}

extension SpecElements.Machine {
    private enum CodingKeys: String, CodingKey {
        case reference = "ref", component, name = "id", states, source
    }
}

extension SpecElements.State {
    private enum CodingKeys: String, CodingKey {
        case name = "id", isInitial = "initial", isFinal = "final"
    }
}

extension SpecElements.Event {
    private enum CodingKeys: String, CodingKey {
        case reference = "ref", component, machine, name = "event", transitions
    }
}

extension SpecElements.Transition {
    private enum CodingKeys: String, CodingKey {
        case from, to, guardLabel = "guard"
    }
}

extension SpecElements.Decision {
    private enum CodingKeys: String, CodingKey {
        case reference = "ref", component, title, status, body, supersedes, supersededBy = "superseded_by", source
    }
}
