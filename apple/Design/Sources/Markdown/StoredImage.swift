import AlondraContract
import SwiftUI
import Synchronization

/// Reads a file the daemon stores, the way a card's attachment is read, and keeps the last ones it
/// read and why the others failed: a document's images come back on screen as it scrolls.
public final class StoredFiles: Sendable {
    private struct Kept {
        var read: [String: Data] = [:]
        var failed: [String: CardAttachmentFiles.Failure] = [:]
    }

    private static let most = 24
    private let load: @Sendable (Attachment) async throws -> Data
    private let isGone: @Sendable (Error) -> Bool
    private let kept = Mutex(Kept())

    public init(fetch: @escaping @Sendable (Attachment) async throws -> Data,
                isGone: @escaping @Sendable (Error) -> Bool = { _ in false }) {
        load = fetch
        self.isGone = isGone
    }

    public func cached(_ attachment: Attachment) -> Data? {
        kept.withLock { $0.read[attachment.fetch] }
    }

    public func failure(_ attachment: Attachment) -> CardAttachmentFiles.Failure? {
        kept.withLock { $0.failed[attachment.fetch] }
    }

    public func fetch(_ attachment: Attachment) async throws -> Data {
        if let data = cached(attachment) { return data }
        do {
            let data = try await load(attachment)
            kept.withLock { kept in
                if kept.read.count >= Self.most { kept.read.removeAll() }
                kept.read[attachment.fetch] = data
                kept.failed[attachment.fetch] = nil
            }
            return data
        } catch {
            if !Task.isCancelled {
                let failure: CardAttachmentFiles.Failure = isGone(error) ? .gone : .unreachable
                kept.withLock { $0.failed[attachment.fetch] = failure }
            }
            throw error
        }
    }
}

public extension EnvironmentValues {
    @Entry var storedFiles: StoredFiles?
}

/// An image the document's author had in their worktree: Alondra copied it into its files folder by
/// its SHA256 and the document names that copy by the daemon's route.
public enum StoredImage {
    static let route = "/files?path="
    static let extensions: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "heic", "svg"]

    public static func attachment(_ url: URL) -> Attachment? {
        let written = url.absoluteString
        guard written.hasPrefix(route) else { return nil }
        let reference = String(written.dropFirst(route.count))
        let parts = reference.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0] == "files", parts[1] == "images" else { return nil }
        let name = parts[2].split(separator: ".", omittingEmptySubsequences: false)
        guard name.count == 2, extensions.contains(String(name[1])), name[0].count == 64,
              name[0].allSatisfy({ $0.isHexDigit && !$0.isUppercase }) else { return nil }
        return Attachment(id: String(name[0]), name: String(parts[2]), kind: .image, size: 0,
                          fetch: reference, digest: String(name[0]))
    }
}

struct StoredImageView: View {
    let attachment: Attachment
    let files: StoredFiles
    let label: String
    let alignment: HorizontalAlignment
    @State private var phase: Phase
    @State private var attempt = 0

    init(attachment: Attachment, files: StoredFiles, label: String, alignment: HorizontalAlignment) {
        self.attachment = attachment
        self.files = files
        self.label = label
        self.alignment = alignment
        _phase = State(initialValue: Self.kept(attachment, in: files))
    }

    private enum Phase {
        case loading, loaded(Image, CGSize), failed(ImageFailure)
    }

    private struct Request: Equatable {
        let fetch: String
        let attempt: Int
    }

    var body: some View {
        Group {
            switch phase {
            case .loading:
                ProgressView().frame(maxWidth: .infinity, minHeight: 60)
                    .describedAsImage(label)
            case .loaded(let image, let size):
                image.resizable().scaledToFit()
                    .frame(maxWidth: size.width, maxHeight: size.height, alignment: Alignment(horizontal: alignment, vertical: .center))
                    .describedAsImage(label)
            case .failed(let failure):
                ImageFailureBox(label: label, failure: failure) {
                    phase = .loading
                    attempt += 1
                }
            }
        }
        .task(id: Request(fetch: attachment.fetch, attempt: attempt)) {
            if case .loaded = phase { return }
            do {
                phase = Self.read(try await files.fetch(attachment))
            } catch {
                guard !Task.isCancelled else { return }
                phase = .failed(.stored(files.failure(attachment) ?? .unreachable))
            }
        }
    }

    private static func kept(_ attachment: Attachment, in files: StoredFiles) -> Phase {
        if let data = files.cached(attachment) { return read(data) }
        return files.failure(attachment).map { .failed(.stored($0)) } ?? .loading
    }

    private static func read(_ data: Data) -> Phase {
        #if canImport(UIKit)
        UIImage(data: data).map { .loaded(Image(uiImage: $0), $0.size) } ?? .failed(.unreadable)
        #else
        NSImage(data: data).map { .loaded(Image(nsImage: $0), $0.size) } ?? .failed(.unreadable)
        #endif
    }
}
