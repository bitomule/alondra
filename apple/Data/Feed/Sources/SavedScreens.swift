// implements: phone-connection/launch
import AlondraContract
import CryptoKit
import Foundation
import Synchronization

/// The last screens this device got from one paired Mac, on disk, so the app opens with them. They
/// are text the Mac sent, without the attachments of the cards, in a directory of that pairing alone.
/// Reads and writes run one after another away from the screens; a write that fails only leaves a
/// screen to be asked for.
public final class SavedScreens: Sendable {
    /// The form of the files. Any other one is as if nothing had been saved.
    static let form = 1
    /// How many cards and tasks are kept; Waiting for You and Tasks always are.
    static let openedKept = 50

    struct Index: Codable {
        struct Screen: Codable {
            var version: String
            var confirmedAt: Date
            var opened: Int
        }

        var form: Int
        var lang: String
        var offered: [String]?
        var openings = 0
        var screens: [String: Screen] = [:]
    }

    private struct State {
        var index: Index?
        var ended = false
    }

    typealias Write = @Sendable (Data, URL, Data.WritingOptions) throws -> Void

    private let directory: URL
    private let lang: String
    private let write: Write
    private let queue = DispatchQueue(label: "alondra.saved-screens", qos: .userInitiated)
    private let state = Mutex(State())

    public convenience init(directory: URL, lang: String) {
        self.init(directory: directory, lang: lang, write: { try $0.write(to: $1, options: $2) })
    }

    init(directory: URL, lang: String, write: @escaping Write) {
        self.directory = directory
        self.lang = lang
        self.write = write
    }

    /// Removes what was saved of every pairing not in `names`.
    public static func keepOnly(_ names: Set<String>, in root: URL) throws {
        guard FileManager.default.fileExists(atPath: root.path) else { return }
        var failure: (any Error)?
        for name in try FileManager.default.contentsOfDirectory(atPath: root.path) where !names.contains(name) {
            do { try FileManager.default.removeItem(at: root.appending(path: name)) } catch { failure = error }
        }
        if let failure { throw failure }
    }

    /// The saved view of `key`, with the time the Mac last confirmed it.
    func screen(_ key: String) async -> ViewDocument? {
        await read { index in
            guard let screen = index.screens[key] else { return nil }
            guard let data = try? Data(contentsOf: self.file(key)),
                  var document = try? ContractCodec.decode(ViewDocument.self, from: data),
                  document.key == key, document.version == screen.version else {
                self.remove(key, from: &index)
                self.save(index)
                return nil
            }
            document.savedAt = screen.confirmedAt
            return document
        }
    }

    /// What the Mac said it offers, as it was last heard.
    func offered() async -> [String]? { await read { $0.offered } }

    func offers(_ offered: [String]) { change { $0.offered = offered } }

    func opened(_ key: String) {
        change { index in
            guard index.screens[key] != nil else { return }
            index.openings += 1
            index.screens[key]?.opened = index.openings
        }
    }

    func keep(_ document: ViewDocument, at confirmedAt: Date) {
        guard Self.alwaysKept.contains(document.key) || Self.isCardOrTask(document.key) else { return }
        change { index in
            let known = index.screens[document.key]
            if known?.version != document.version {
                do { try self.put(ContractCodec.encode(document), at: self.file(document.key)) }
                catch { return self.remove(document.key, from: &index) }
            }
            if known == nil { index.openings += 1 }
            index.screens[document.key] = .init(version: document.version, confirmedAt: confirmedAt,
                                                opened: known?.opened ?? index.openings)
            let old = index.screens.filter { Self.isCardOrTask($0.key) }.sorted { $0.value.opened > $1.value.opened }
            for (key, _) in old.dropFirst(Self.openedKept) { self.remove(key, from: &index) }
        }
    }

    func confirm(_ versions: [String: String], at confirmedAt: Date) {
        change { index in
            for (key, version) in versions where index.screens[key]?.version == version {
                index.screens[key]?.confirmedAt = confirmedAt
            }
        }
    }

    func forget(_ key: String) { change { self.remove(key, from: &$0) } }

    /// Everything asked for before is done, and nothing is written after.
    public func finish() async {
        await run { $0.ended = true }
    }

    /// Ends too: a Mac that no longer accepts this device sends nothing worth keeping.
    public func erase() async {
        await run { state in
            state.ended = true
            state.index = nil
            try? FileManager.default.removeItem(at: self.directory)
        }
    }

    private static let alwaysKept: Set<String> = [ViewKey.home.rawValue, ViewKey.tasks.rawValue]

    private static func isCardOrTask(_ key: String) -> Bool {
        ["card:", "pull_request:", "task:"].contains { key.hasPrefix($0) }
    }

    private func read<Value: Sendable>(_ body: @escaping @Sendable (inout Index) -> Value?) async -> Value? {
        await run { state in
            guard !state.ended else { return nil }
            var index = self.index(of: &state)
            defer { state.index = index }
            return body(&index)
        }
    }

    private func change(_ body: @escaping @Sendable (inout Index) -> Void) {
        queue.async {
            self.state.withLock { state in
                guard !state.ended else { return }
                var index = self.index(of: &state)
                body(&index)
                state.index = index
                self.save(index)
            }
        }
    }

    private func run<Value: Sendable>(_ body: @escaping @Sendable (inout State) -> Value) async -> Value {
        await withCheckedContinuation { continuation in
            queue.async { continuation.resume(returning: self.state.withLock { body(&$0) }) }
        }
    }

    private func index(of state: inout State) -> Index {
        if let index = state.index { return index }
        if let data = try? Data(contentsOf: indexFile), let index = try? JSONDecoder().decode(Index.self, from: data),
           index.form == Self.form, index.lang == lang { return index }
        try? FileManager.default.removeItem(at: directory)
        return Index(form: Self.form, lang: lang)
    }

    private var indexFile: URL { directory.appending(path: "index.json") }

    private func file(_ key: String) -> URL {
        directory.appending(path: SHA256.hash(data: Data(key.utf8)).map { String(format: "%02x", $0) }.joined() + ".json")
    }

    private func remove(_ key: String, from index: inout Index) {
        guard index.screens.removeValue(forKey: key) != nil else { return }
        try? FileManager.default.removeItem(at: file(key))
    }

    private func save(_ index: Index) {
        try? put(JSONEncoder().encode(index), at: indexFile)
    }

    private func put(_ data: Data, at file: URL) throws {
        if !FileManager.default.fileExists(atPath: directory.path) {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            var values = URLResourceValues(), excluded = directory
            values.isExcludedFromBackup = true
            try excluded.setResourceValues(values)
        }
        try write(data, file, [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
