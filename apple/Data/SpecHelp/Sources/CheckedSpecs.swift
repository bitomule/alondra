import AlondraSpecHelpC
import Foundation

/// The specs of a project, checked by the Probata the app carries. It never changes: a new version of
/// a text is another check. Its memory goes back when nobody holds it.
struct CheckedSpecs: Sendable {
    let problems: [SpecProblem]
    private let project: Project

    /// Works on the thread that calls it for as long as the check takes.
    init(_ files: [SpecFile], language: SpecLanguage) throws(SpecHelpFailure) {
        let request = CheckRequest(language: language, files: files)
        try self.init(Project(withJSON(request, alondra_spec_help_check)))
    }

    /// What the app gets when Probata stops halfway through a check.
    init(failing: Void) throws(SpecHelpFailure) {
        try self.init(Project(alondra_spec_help_failing_check()))
    }

    private init(_ project: Project) throws(SpecHelpFailure) {
        self.project = project
        problems = try project.answer(alondra_spec_help_problems)
    }

    static func probataVersion() throws(SpecHelpFailure) -> String {
        try decoded(alondra_spec_help_version())
    }

    /// The checked projects the library still holds.
    static var openProjects: Int { alondra_spec_help_open_projects() }

    /// Whether a file declares something: one that cannot be read does not.
    func knows(_ path: String) -> Bool {
        (try? withJSON(path) { project.knows($0, $1) }) ?? false
    }

    func offers(at cursor: SpecCursor) throws(SpecHelpFailure) -> [SpecOffer] {
        try project.answer(cursor, alondra_spec_help_offers)
    }

    func name(at cursor: SpecCursor) throws(SpecHelpFailure) -> SpecName? {
        let found: Found = try project.answer(cursor, alondra_spec_help_name)
        return found.name
    }

    func elements() throws(SpecHelpFailure) -> SpecElements {
        try project.answer(alondra_spec_help_elements)
    }

    private struct CheckRequest: Encodable {
        let language: SpecLanguage
        let files: [SpecFile]
    }

    private struct Found: Decodable {
        let name: SpecName?
    }
}

public enum SpecHelpFailure: Error {
    /// Probata stopped with a failure of its own.
    case probataFailed
    /// The app and the library it carries do not understand each other.
    case unreadable
}

/// Rust owns the project and only reads it once checked, so any thread may ask.
private final class Project: @unchecked Sendable {
    private let handle: OpaquePointer

    init(_ handle: OpaquePointer?) throws(SpecHelpFailure) {
        guard let handle else { throw .probataFailed }
        self.handle = handle
    }

    deinit {
        alondra_spec_help_close(handle)
    }

    func knows(_ path: UnsafePointer<UInt8>, _ length: Int) -> Bool {
        alondra_spec_help_knows(handle, path, length)
    }

    func answer<Value: Decodable>(_ ask: (OpaquePointer) -> AlondraSpecHelpAnswer) throws(SpecHelpFailure) -> Value {
        try decoded(ask(handle))
    }

    func answer<Value: Decodable>(
        _ request: some Encodable, _ ask: (OpaquePointer, UnsafePointer<UInt8>, Int) -> AlondraSpecHelpAnswer
    ) throws(SpecHelpFailure) -> Value {
        try decoded(try withJSON(request) { ask(handle, $0, $1) })
    }
}

private func withJSON<Answer>(
    _ request: some Encodable, _ ask: (UnsafePointer<UInt8>, Int) -> Answer
) throws(SpecHelpFailure) -> Answer {
    guard let json = try? JSONEncoder().encode(request) else { throw .unreadable }
    return Array(json).withUnsafeBufferPointer { bytes in
        ask(bytes.baseAddress!, bytes.count)
    }
}

private func decoded<Value: Decodable>(_ answer: AlondraSpecHelpAnswer) throws(SpecHelpFailure) -> Value {
    guard let bytes = answer.bytes else { throw .probataFailed }
    defer { alondra_spec_help_free(answer) }
    guard let value = try? JSONDecoder().decode(Value.self, from: Data(bytes: bytes, count: answer.length)) else {
        throw .unreadable
    }
    return value
}
