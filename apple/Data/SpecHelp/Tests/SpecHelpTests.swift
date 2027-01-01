import Foundation
import Testing
@testable import AlondraSpecHelp

/// One at a time: a test counts the projects the library holds, and all of them share it.
@Suite(.serialized) struct SpecHelpTests {}

/// The projects the terminal is tested with, and what it says of them.
struct SharedProjects: Decodable {
    let project: [SpecFile]
    /// Each is one file laid over the project that leaves something wrong in it.
    let broken: [SpecFile]
    /// Texts of a file of the project, each with ▮ where the cursor is.
    let cursors: [SpecFile]

    struct Said: Decodable {
        let probata: String
        let en: InALanguage
        let es: InALanguage

        subscript(language: SpecLanguage) -> InALanguage {
            switch language {
            case .english: en
            case .spanish: es
            }
        }
    }

    struct InALanguage: Decodable {
        let problems: [[SpecProblem]]
        let offers: [[SpecOffer]]
        let names: [SpecName?]
    }

    static func read() throws -> (projects: Self, said: Said) {
        (try decoded("projects.json5"), try decoded("said.json5"))
    }

    private static func decoded<Value: Decodable>(_ name: String) throws -> Value {
        let environment = ProcessInfo.processInfo.environment
        let root = URL(filePath: try #require(environment["TEST_SRCDIR"])).appending(path: environment["TEST_WORKSPACE"] ?? "_main")
        let decoder = JSONDecoder()
        decoder.allowsJSON5 = true
        return try decoder.decode(Value.self, from: Data(contentsOf: root.appending(path: "fixtures/spec-help/\(name)")))
    }
}

extension [SpecFile] {
    func with(_ path: String, _ text: String) -> [SpecFile] {
        guard contains(where: { $0.path == path }) else { return self + [SpecFile(path: path, text: text)] }
        return map { $0.path == path ? SpecFile(path: path, text: text) : $0 }
    }

    func replacing(_ old: String, with new: String, in path: String) throws -> [SpecFile] {
        let text = try #require(first { $0.path == path }?.text)
        #expect(text.contains(old))
        return with(path, text.replacing(old, with: new))
    }
}

extension SpecCursor {
    /// The cursor is where the text has a ▮, which is not part of it.
    init(_ marked: SpecFile) throws {
        let mark = try #require(marked.text.firstIndex(of: "▮"))
        let before = String(marked.text[..<mark])
        let text = before + marked.text[marked.text.index(after: mark)...]
        self.init(path: marked.path, text: text, at: text.unicodeScalars.index(text.startIndex, offsetBy: before.unicodeScalars.count))
    }
}

extension SpecHelp {
    /// The help of a project whose first check ended.
    static func checked(_ files: [SpecFile], _ language: SpecLanguage = .english) async -> SpecHelp {
        let help = SpecHelp(language: language)
        await help.check(files, onScreen: files[0].path)
        _ = await help.results.first { _ in true }
        return help
    }
}
