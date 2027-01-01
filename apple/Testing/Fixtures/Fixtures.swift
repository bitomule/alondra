// implements: spec-summaries
import AlondraContract
import Foundation
import XCTest

/// The daemon's own rendered views, read from the shared fixtures.
enum Fixtures {
    static func directory() throws -> URL {
        let environment = ProcessInfo.processInfo.environment
        return URL(fileURLWithPath: try XCTUnwrap(environment["TEST_SRCDIR"]))
            .appendingPathComponent(environment["TEST_WORKSPACE"] ?? "_main")
            .appendingPathComponent("fixtures/views/cards")
    }

    static func urls() throws -> [URL] {
        try FileManager.default.contentsOfDirectory(at: directory(), includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "json" && $0.lastPathComponent != "push-payloads.json" }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    /// A card as a daemon newer than the app sends it: kinds of links, items, fields and values the app does not know.
    static func newerDaemonCard(spanish: Bool = false) throws -> ViewDocument {
        let url = try directory().deletingLastPathComponent()
            .appendingPathComponent("newer-daemon/\(spanish ? "card-es" : "card").json")
        return try ContractCodec.decode(ViewDocument.self, from: Data(contentsOf: url))
    }

    /// A plan, its specs, a plan without specs and a result, each opening with its summary, as the daemon serves them to `client`.
    static func summaries(_ client: String) throws -> [(name: String, document: ViewDocument)] {
        try catalog("visual-summaries-\(client)").map { ($0.name, $0.document) }
    }

    /// The cards of the catalog in its order, as the gallery of `client` draws them.
    static func gallery(_ client: String, _ code: String) throws -> [(name: String, document: ViewDocument)] {
        try catalog("card-catalog-\(client)-\(code)").map { ($0.name, $0.document) }
    }

    /// When the daemon rendered the screens of `clientScreen`.
    static let clientScreensDate = Date(timeIntervalSince1970: 1_796_032_800)

    /// A screen with the same invented world in every client, as the daemon serves it to `client`.
    static func clientScreen(_ client: String, _ name: String, _ code: String) throws -> ViewDocument {
        let screens = try catalog("client-screens-\(client)")
        return try XCTUnwrap(screens.first { $0.name == name && $0.language == code }, "\(name) (\(code)) is not rendered for \(client)").document
    }

    private static func catalog(_ file: String) throws -> [(name: String, language: String?, document: ViewDocument)] {
        let url = try directory().deletingLastPathComponent().appendingPathComponent("card-catalog/\(file).json")
        let entries = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [[String: Any]])
        return try entries.map { entry in
            let view = try JSONSerialization.data(withJSONObject: XCTUnwrap(entry["view"]))
            return (try XCTUnwrap(entry["name"] as? String), entry["lang"] as? String, try ContractCodec.decode(ViewDocument.self, from: view))
        }
    }

    /// The Mermaid sources a card's texts and the summary of its map hold.
    static func diagrams(of document: ViewDocument) -> [String] {
        func fenced(_ text: String) -> [String] {
            text.components(separatedBy: "```mermaid\n").dropFirst().compactMap { $0.components(separatedBy: "\n```").first }
        }
        return document.sections.flatMap(\.items).flatMap { item -> [String] in
            switch item {
            case .markdown(let markdown): fenced(markdown.text)
            case .specMap(let map): map.nodes.flatMap(\.blocks).flatMap { block -> [String] in
                if case .text(let text, mark: _) = block { fenced(text) } else { [] }
            }
            default: []
            }
        }
    }

    /// A fixture view, optionally pretending to be a later version of itself.
    static func document(_ name: String, version: String? = nil) throws -> ViewDocument {
        let data = try Data(contentsOf: directory().appendingPathComponent("\(name).json"))
        guard let version else { return try ContractCodec.decode(ViewDocument.self, from: data) }
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        object["version"] = version
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: object))
    }

    /// Every key a view in the iPhone fixtures links to, including the "show more" pages.
    static func linkedKeys() throws -> Set<String> {
        var keys = Set<String>()
        func walk(_ value: Any) {
            if let object = value as? [String: Any] {
                if object["kind"] as? String == "view", let key = object["key"] as? String { keys.insert(key) }
                if let more = object["more"] as? [String: Any], let key = more["key"] as? String { keys.insert(key) }
                object.values.forEach(walk)
            } else if let array = value as? [Any] {
                array.forEach(walk)
            }
        }
        for url in try urls() where !url.lastPathComponent.hasSuffix("-tui.json") && !url.lastPathComponent.hasSuffix("-mac.json") {
            let fixture = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
            walk(fixture)
        }
        return keys
    }
}
