import AlondraDesign
import Foundation
import Synchronization
import Testing

@Suite struct StoredImageTests {
    static let digest = String(repeating: "a", count: 64)

    @Test func anImageAlondraCopiedIsReadAsAnAttachmentOfTheDaemon() throws {
        let blocks = MarkdownParser.blocks(from: "![Main screen](/files?path=files/images/\(Self.digest).png)")
        guard case .image(let url, let alt) = try #require(blocks.first).kind else {
            Issue.record("not an image block: \(blocks)")
            return
        }
        #expect(alt == "Main screen")
        let attachment = try #require(StoredImage.attachment(url))
        #expect(attachment.fetch == "files/images/\(Self.digest).png")
        #expect(attachment.digest == Self.digest)
        #expect(attachment.kind == .image)
    }

    @Test(arguments: [
        "/files?path=/etc/hosts", "/files?path=files/images/../x.png", "/files?path=files/uploads/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png",
        "/files?path=files/images/abc.png", "/files?path=files/images/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.exe", "docs/shot.png", "https://a.dev/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png",
    ])
    func anythingElseIsNot(_ written: String) throws {
        #expect(StoredImage.attachment(try #require(URL(string: written))) == nil)
    }

    // spec: node-content/apps/an-image-that-could-not-be-loaded-says-why
    @Test func aFileThatDidNotComeIsKeptWithWhyUntilItComes() async throws {
        let attachment = try #require(URL(string: "/files?path=files/images/\(Self.digest).png").flatMap(StoredImage.attachment))
        let answers = Mutex<[Result<Data, URLError>]>([.failure(URLError(.timedOut)), .failure(URLError(.fileDoesNotExist)), .success(Data([1]))])
        let files = StoredFiles(fetch: { _ in try answers.withLock { $0.removeFirst() }.get() },
                                isGone: { ($0 as? URLError)?.code == .fileDoesNotExist })
        #expect(files.failure(attachment) == nil)
        await #expect(throws: URLError.self) { try await files.fetch(attachment) }
        #expect(files.failure(attachment) == .unreachable)
        await #expect(throws: URLError.self) { try await files.fetch(attachment) }
        #expect(files.failure(attachment) == .gone)
        #expect(try await files.fetch(attachment) == Data([1]))
        #expect(files.failure(attachment) == nil)
    }
}
