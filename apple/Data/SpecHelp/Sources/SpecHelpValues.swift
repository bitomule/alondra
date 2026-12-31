public enum SpecLanguage: String, Codable, Sendable {
    case english = "en"
    case spanish = "es"
}

public struct SpecFile: Codable, Equatable, Sendable {
    public let path: String
    public let text: String

    public init(path: String, text: String) {
        self.path = path
        self.text = text
    }
}

/// Something wrong in the specs, in the user's language.
public struct SpecProblem: Decodable, Equatable, Sendable {
    public let path: String
    /// From one.
    public let line: Int
    /// Probata's fixed name for this kind of problem: what an action to put it right hangs from.
    public let code: String
    public let message: String
    /// The element it belongs to, as `component/name`, or nil when it belongs to none.
    public let element: String?
}

/// Something that can be written at a place.
public struct SpecOffer: Codable, Equatable, Sendable {
    public let label: String
    /// What it is, in the user's language, or empty when Alondra has no words for it.
    public let detail: String
}

public struct SpecPlace: Codable, Equatable, Sendable {
    public let path: String
    /// From one.
    public let line: Int
}

public struct SpecName: Codable, Equatable, Sendable {
    /// Markdown in the user's language, or nil when Alondra has no words for it.
    public let explanation: String?
    /// Nil for what no file declares.
    public let declared: SpecPlace?
}

/// A place in the text on screen.
public struct SpecCursor: Encodable, Equatable, Sendable {
    let path: String
    let text: String
    let line: Int
    let column: Int

    /// Probata counts lines and columns from one, and a column in Unicode scalars: an emoji a person
    /// sees as one can be several.
    public init(path: String, text: String, at index: String.Index) {
        let before = text.unicodeScalars[..<index]
        let lineStart = before.lastIndex(of: "\n").map(before.index(after:)) ?? before.startIndex
        self.path = path
        self.text = text
        line = before.count { $0 == "\n" } + 1
        column = before[lineStart...].count + 1
    }
}
