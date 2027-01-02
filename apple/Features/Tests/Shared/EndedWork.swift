import AlondraContract
import AlondraFeed
import ComposableArchitecture
import Foundation

/// A Mac with `count` delivered requests: the list brings them folded, and their group is asked for
/// 20 at a time, each part with a version that changes only when its own rows do.
final class EndedWork: Sendable {
    private struct Held {
        var ended: [String]
        var partsSent = 0
        var failing = false
    }

    private static let part = 20
    private let held: LockIsolated<Held>

    init(count: Int) {
        held = LockIsolated(Held(ended: (0 ..< count).map { "r-\($0)" }))
    }

    /// The parts the Mac sent whole, instead of saying they are as they were.
    var partsSent: Int { held.value.partsSent }

    func end(_ id: String) { held.withValue { $0.ended.insert(id, at: 0) } }
    func fail(_ failing: Bool) { held.withValue { $0.failing = failing } }

    func list(version: String, client: String = "ios") throws -> ViewDocument {
        let count = held.value.ended.count
        return try Self.document(key: "tasks", version: version, client: client, sections: """
        {"id":"active","title":"Active","collapsed":false,"count":1,"items":[\(Self.row("t-active", "State \(version)"))]},
        {"id":"finished","title":"Delivered","collapsed":true,"count":\(count),"items":[]\(Self.more(after: 0, of: count))}
        """)
    }

    func answer(_ key: ViewKey, known: String?) throws -> ViewFetch {
        try held.withValue { held in
            if held.failing { throw URLError(.timedOut) }
            guard let after = key.rawValue.split(separator: "=").last.flatMap({ Int($0) }) else { throw ViewsClientError.missingView }
            let rows = held.ended.dropFirst(after).prefix(Self.part)
            let version = "\(rows.joined(separator: ","))/\(held.ended.count)"
            if known == version { return .unchanged(cursor: "c") }
            held.partsSent += 1
            return .document(try Self.document(key: key.rawValue, version: version, client: "ios", sections: """
            {"id":"finished","title":"Delivered","collapsed":false,"count":\(held.ended.count),
            "items":[\(rows.map { Self.row($0, "Delivered") }.joined(separator: ","))]\(Self.more(after: after + Self.part, of: held.ended.count))}
            """))
        }
    }

    private static func more(after: Int, of count: Int) -> String {
        count > after ? #","more":{"key":"tasks?section=finished&after=\#(after)","remaining":\#(count - after)}"# : ""
    }

    private static func row(_ id: String, _ state: String) -> String {
        #"{"type":"row","id":"\#(id)","icon":"mission","title":"Request \#(id)","subtitle":"\#(state)","depth":0,"struck":false}"#
    }

    private static func document(key: String, version: String, client: String, sections: String) throws -> ViewDocument {
        let status = #"{"version":"s","summary":"Ready","badge":0,"counts":[],"gauges":[],"orchestrator":{"text":"idle","tone":"neutral"}}"#
        return try ContractCodec.decode(ViewDocument.self, from: Data("""
        {"protocol":1,"view":"tasks","key":"\(key)","client":"\(client)","version":"\(version)","cursor":"c","data_epoch":"e",
        "title":"Tasks","status":\(status),"sections":[\(sections)]}
        """.utf8))
    }
}
