// implements: card-reading/huge-content/the-reader-draws-the-whole-block-of-code
import SwiftUI

/// A whole block of code on its own, scrolling both ways. Only the lines near the screen are built,
/// and a very long line only near the part of it on the screen.
public struct CodeReader: View {
    let source: String
    let language: String?
    let lineCount: Int
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var rows: [CodeRow]?
    @State private var characterWidth: CGFloat = 0

    public init(source: String, language: String?, lineCount: Int) {
        self.source = source
        self.language = language
        self.lineCount = lineCount
    }

    public var body: some View {
        VStack(spacing: 0) {
            bar
            Divider()
            if let rows, characterWidth > 0 {
                code(rows)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .foregroundStyle(Palette.ink)
        .background(Palette.card)
        .background(alignment: .topLeading) { ruler }
        .task(id: scheme) { await load() }
        #if os(macOS)
        .frame(minWidth: 900, idealWidth: 1000, minHeight: 640, idealHeight: 720)
        #endif
    }

    private var bar: some View {
        HStack(spacing: 12) {
            Button { dismiss() } label: {
                Label { Text("Close", tableName: "AlondraDesign", bundle: #bundle) } icon: { Image(systemName: "xmark") }
                    .labelStyle(.iconOnly).font(.headline)
                    .frame(width: 44, height: 44)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .keyboardShortcut(.cancelAction)
            .accessibilityIdentifier("codeReader.close")
            VStack(spacing: 2) {
                if let language { CodeLanguage(name: language) }
                Group {
                    if lineCount == 1 {
                        Text("1 line", tableName: "AlondraDesign", bundle: #bundle)
                    } else {
                        Text("\(String(lineCount)) lines", tableName: "AlondraDesign", bundle: #bundle)
                    }
                }
                .font(.subheadline.weight(.semibold))
            }
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .combine)
            CopyCodeButton(source: source)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
    }

    private func code(_ rows: [CodeRow]) -> some View {
        ScrollView([.horizontal, .vertical]) {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(rows) { row in
                    if row.pieces.count == 1 {
                        text(row.pieces[0])
                    } else {
                        LazyHStack(alignment: .firstTextBaseline, spacing: 0) {
                            ForEach(row.pieces.indices, id: \.self) { text(row.pieces[$0]) }
                        }
                    }
                }
            }
            .frame(width: characterWidth * CGFloat(rows.map(\.columns).max() ?? 0), alignment: .leading)
            .padding(16)
        }
        .defaultScrollAnchor(.topLeading)
        .accessibilityIdentifier("codeReader.code")
    }

    private func text(_ piece: AttributedString) -> some View {
        Text(piece).font(.mono(.callout)).fixedSize().textSelection(.enabled)
    }

    private var ruler: some View {
        Text(verbatim: String(repeating: "0", count: Self.rulerCharacters))
            .font(.mono(.callout))
            .fixedSize()
            .hidden()
            .accessibilityHidden(true)
            .onGeometryChange(for: CGFloat.self) { $0.size.width / CGFloat(Self.rulerCharacters) } action: { characterWidth = $0 }
    }

    private nonisolated static let rulerCharacters = 100

    private func load() async {
        if let key = CodeColourKey(code: source, fence: language, dark: scheme == .dark) {
            rows = await CodeRow.rows(of: CodeHighlighter.colour(key))
        } else if rows == nil {
            rows = await CodeRow.rows(of: AttributedString(source))
        }
    }
}
