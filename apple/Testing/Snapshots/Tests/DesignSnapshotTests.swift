import AlondraContract
import AlondraDesign
import AlondraFeatures
import SwiftUI
import UIKit
import XCTest

/// The shared pieces every screen is built from, in the three variants each baseline is recorded in.
@MainActor
final class DesignSnapshotTests: XCTestCase {
    func test_palette() {
        assertVariants { PaletteSwatches().padding() }
    }

    func test_glyphSizes() {
        assertVariants {
            HStack(spacing: 16) {
                Glyph(symbol: "hand.point.right", tint: Palette.ember)
                Glyph(symbol: "questionmark.bubble", tint: Palette.dawn, size: .small)
                Glyph(symbol: "checkmark", tint: Palette.sage, size: .tiny)
                Glyph(symbol: "xmark", tint: Palette.rose)
            }
            .padding()
        }
    }

    func test_buttonStyles() {
        assertVariants {
            VStack(spacing: 12) {
                Button("Approve") {}
                    .buttonStyle(FilledStyle(tint: Palette.sage))
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)
                Button("Leave a comment") {}
                    .buttonStyle(PressStyle())
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)
            }
            .padding()
        }
    }

    func test_dawnBackground() {
        assertVariants {
            DawnBackground().frame(height: 220)
        }
    }

    func test_markdownBlocks() {
        assertVariants {
            MarkdownSample().padding()
        }
    }

    func test_markdownReadme() {
        assertVariants {
            ReadmeSample().padding()
        }
    }

    func test_markdownStoredImage() async throws {
        let png = StoredImageSample.png
        let files = StoredFiles { _ in png }
        _ = try await files.fetch(try XCTUnwrap(StoredImage.attachment(StoredImageSample.url)))
        assertVariants {
            StoredImageSample().padding().environment(\.storedFiles, files)
        }
    }

    // spec: node-content/apps/images
    func test_markdownRemoteImage() {
        assertAppSnapshot(of: screen { RemoteImageSample().padding() }, as: deviceImage(.light), named: SnapshotVariant.light.suffix)
    }

    // spec: node-content/apps/an-image-in-a-table-is-drawn-in-its-cell
    func test_markdownTableImages() async throws {
        let captures = [TableImagesSample.before: TableImagesSample.png(.systemOrange), TableImagesSample.after: TableImagesSample.png(.systemTeal)]
        let files = StoredFiles { try XCTUnwrap(captures[$0.fetch]) }
        for reference in captures.keys {
            _ = try await files.fetch(try stored(reference))
        }
        let sample = try TableImagesSample()
        assertAppSnapshot(of: screen { sample.padding().environment(\.storedFiles, files) }, as: deviceImage(.light), named: SnapshotVariant.light.suffix)
    }

    // spec: node-content/apps/an-image-that-could-not-be-loaded-says-why
    func test_markdownImagesNotLoaded() async throws {
        let gone = FailedImagesSample.gone
        let unreadable = FailedImagesSample.unreadable
        let files = StoredFiles(fetch: { attachment in
            guard attachment.fetch != unreadable else { return Data("not an image".utf8) }
            throw attachment.fetch == gone ? URLError(.fileDoesNotExist) : URLError(.timedOut)
        }, isGone: { ($0 as? URLError)?.code == .fileDoesNotExist })
        for reference in [gone, FailedImagesSample.unanswered, unreadable] {
            _ = try? await files.fetch(try stored(reference))
        }
        let sample = try FailedImagesSample()
        assertAppSnapshot(of: screen { sample.padding().environment(\.storedFiles, files) }, as: deviceImage(.light), named: SnapshotVariant.light.suffix)
    }

    private func stored(_ reference: String) throws -> Attachment {
        try XCTUnwrap(StoredImage.attachment(try XCTUnwrap(URL(string: "/files?path=\(reference)"))))
    }

    func test_mermaidBlocks() async {
        await MermaidSample.prepare()
        assertVariants {
            MermaidSample().padding()
        }
    }

    /// Card bodies, task details and documents draw their Markdown through the views' own renderer.
    func test_mermaidBlockInViews() async throws {
        let source = "sequenceDiagram\n    App->>Daemon: Open card\n    Daemon-->>App: Card"
        let markdown = try JSONDecoder().decode(
            Markdown.self,
            from: JSONSerialization.data(withJSONObject: ["text": "```mermaid\n\(source)\n```", "truncated": false, "commentable": false])
        )
        await MermaidSample.prepare(sources: [source])
        assertVariants {
            MarkdownView(markdown: markdown).padding()
        }
    }
}

private struct PaletteSwatches: View {
    private let swatches: [(String, Color)] = [
        ("dawn", Palette.dawn), ("ember", Palette.ember), ("sky", Palette.sky), ("sage", Palette.sage),
        ("rose", Palette.rose), ("slate", Palette.slate), ("night", Palette.night), ("dusk", Palette.dusk),
        ("card", Palette.card), ("cardRaised", Palette.cardRaised), ("ink", Palette.ink),
        ("onAccent", Palette.onAccent), ("sageDeep", Palette.sageDeep), ("skyDeep", Palette.skyDeep),
    ]

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 110), spacing: 12)], spacing: 12) {
            ForEach(swatches, id: \.0) { name, color in
                VStack(spacing: 4) {
                    RoundedRectangle(cornerRadius: 10)
                        .fill(color)
                        .frame(height: 44)
                        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Palette.hairline))
                    Text(name).font(.caption2)
                }
            }
        }
    }
}

private struct MarkdownSample: View {
    private let segments = MarkdownParser.segments(from: """
    ## Beta candidate ready

    - Restored the native review layouts
    - Kept swipe navigation between cards

    Verified the **ARM** simulator build with `make simulator`.

    | Step | Result |
    | --- | --- |
    | Build | Passed |
    | Tests | Passed |
    """)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(segments) { MarkdownSegmentView(segment: $0) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct ReadmeSample: View {
    private let segments = MarkdownParser.segments(from: """
    <h1 align=center>Alondra</h1>

    <p align="center">
      <a href="https://alondra.dev/docs">Docs</a> ·
      <a href='https://github.com/example/alondra'>Code</a><br>
      Made for <b>people</b> &amp; agents
    </p>

    Read [the install guide](https://alondra.dev/install) first.

    <img src="docs/shot.png" alt="Local shot">
    """)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(segments) { MarkdownSegmentView(segment: $0) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A document with one diagram of each kind and each block that stays code with its notice. The
/// diagrams are laid out before the capture, so it shows them and not the code they start as.
private struct MermaidSample: View {
    private static let markdown = """
    ## How a card reaches you

    ```mermaid
    flowchart LR
        A[Card arrives] --> B{Needs you?}
        B -->|yes| C[Ask Alice]
        B -->|no| D[Run node]
    ```

    ```mermaid
    sequenceDiagram
        App->>Daemon: Open card
        Daemon-->>App: Card
    ```

    ```mermaid
    stateDiagram-v2
        [*] --> Waiting
        Waiting --> Working: start
        Working --> [*]
    ```

    ```mermaid
    classDiagram
        Task <|-- Request
        Task *-- Node
    ```

    These stay code:

    ```mermaid
    flowchart TD
        A --> B
        B -->
    ```

    ```mermaid
    pie title Pets
        "Dogs" : 3
    ```

    ```mermaid
    flowchart LR
        \((0...100).map { "N\($0)" }.joined(separator: " --> "))
    ```
    """

    private static let segments = MarkdownParser.segments(from: markdown)

    static func prepare() async {
        await prepare(sources: segments.compactMap { segment in
            guard case .block(let block) = segment, case .code(let language) = block.kind,
                  MermaidBlockView.handles(language: language) else { return nil }
            return block.plainText
        })
    }

    static func prepare(sources: [String]) async {
        let sizes = [UIContentSizeCategory.large, .accessibilityExtraLarge].map { category in
            UIFontMetrics(forTextStyle: .subheadline)
                .scaledValue(for: 14, compatibleWith: UITraitCollection(preferredContentSizeCategory: category))
                .rounded()
        }
        for source in sources {
            for size in sizes {
                _ = await MermaidRenderCache.shared.rendering(.init(source: source, size: size))
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Self.segments) { MarkdownSegmentView(segment: $0) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct RemoteImageSample: View {
    private let segments = MarkdownParser.segments(from: """
    The build, from the CI page:

    ![Build status](https://ci.example.com/badge/main.png)
    """)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(segments) { MarkdownSegmentView(segment: $0) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct StoredImageSample: View {
    static let url = URL(string: "/files?path=files/images/\(String(repeating: "c", count: 64)).png")!
    static let png: Data = UIGraphicsImageRenderer(size: CGSize(width: 320, height: 160)).pngData { context in
        UIColor.systemTeal.setFill()
        context.fill(CGRect(x: 0, y: 0, width: 320, height: 160))
        UIColor.white.setFill()
        context.fill(CGRect(x: 24, y: 24, width: 120, height: 112))
        context.fill(CGRect(x: 168, y: 24, width: 128, height: 20))
        context.fill(CGRect(x: 168, y: 60, width: 96, height: 20))
    }
    private let segments = MarkdownParser.segments(from: """
    ## Screens

    The main screen, from the worktree:

    ![Main screen](\(url.absoluteString))

    ![Missing](docs/missing.png)
    """)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(segments) { MarkdownSegmentView(segment: $0) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Tables with captures in their cells, as the pull request's screen and as a card's passages draw
/// them: side by side, and as a card per row where the columns do not fit.
private struct TableImagesSample: View {
    static let before = "files/images/\(String(repeating: "b", count: 64)).png"
    static let after = "files/images/\(String(repeating: "a", count: 64)).png"
    private static let source = """
    | Before | After |
    |---|---|
    | ![before.png](/files?path=\(before)) | ![after.png](/files?path=\(after)) |
    | Dark ![before.png](/files?path=\(before)) | ![badge.png](https://ci.example.com/badge.png) |
    """
    private static let wide = """
    | Before | After, in both sizes | Checked on the smallest iPhone |
    |---|---|---|
    | ![before.png](/files?path=\(before)) | ![after.png](/files?path=\(after)) ![before.png](/files?path=\(before)) | Yes |
    """
    private let markdown: Markdown

    init() throws {
        markdown = try JSONDecoder().decode(
            Markdown.self, from: JSONSerialization.data(withJSONObject: ["text": Self.source, "truncated": false, "commentable": false]))
    }

    static func png(_ button: UIColor) -> Data {
        UIGraphicsImageRenderer(size: CGSize(width: 393, height: 852)).pngData { context in
            UIColor.darkGray.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 393, height: 852))
            button.setFill()
            context.fill(CGRect(x: 24, y: 740, width: 345, height: 64))
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            MarkdownView(markdown: markdown)
            PassageText(blocks: MarkdownParser.blocks(from: Self.source), tint: Palette.dawn, purpose: .comment, written: { _ in nil }) { _ in }
            PassageText(blocks: MarkdownParser.blocks(from: Self.wide), tint: Palette.dawn, purpose: .comment, written: { _ in nil }) { _ in }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct FailedImagesSample: View {
    static let gone = "files/images/\(String(repeating: "d", count: 64)).png"
    static let unanswered = "files/images/\(String(repeating: "e", count: 64)).png"
    static let unreadable = "files/images/\(String(repeating: "f", count: 64)).png"
    private let onGitHub: URL
    private let stored: URL
    private let segments = MarkdownParser.segments(from: """
    ![after.png](/files?path=\(unanswered))

    ![after.png](/files?path=\(gone))

    | Before | After |
    |---|---|
    | ![before.png](/files?path=\(unanswered)) | ![after.png](/files?path=\(gone)) |
    """)

    init() throws {
        onGitHub = try XCTUnwrap(URL(string: "https://github.com/user-attachments/assets/1"))
        stored = try XCTUnwrap(URL(string: "/files?path=\(Self.unreadable)"))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(segments) { MarkdownSegmentView(segment: $0) }
            WebImagePhase(phase: .failure(URLError(.fileDoesNotExist)), url: onGitHub, label: "after.png")
            MarkdownImage(url: stored, alt: "after.png")
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
