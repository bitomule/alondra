// implements: card-reading/huge-content
import SwiftUI

/// A fenced block of a card's text: its language, the code scrolling sideways, selectable, and a
/// button that copies all of it, so a command can go straight to a terminal. A long block shows its
/// start and a button that opens it whole.
public struct CodeBlock: View {
    let source: String
    let language: String?
    @State private var opened = false

    public init(source: String, language: String?) {
        self.source = source
        self.language = language
    }

    public var body: some View {
        let long = LongCode(source)
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                if let language { CodeLanguage(name: language) }
                Spacer(minLength: 8)
                CopyCodeButton(source: source)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HighlightedCode(code: long.preview ?? source, language: isColoured ? language : nil)
                    .font(.mono(.callout))
                    .fixedSize()
                    .textSelection(.enabled)
            }
            if long.preview != nil {
                Button { opened = true } label: {
                    Group {
                        if long.lineCount == 1 {
                            Text("Show the whole line", tableName: "AlondraDesign", bundle: #bundle)
                        } else {
                            Text("Show all \(String(long.lineCount)) lines", tableName: "AlondraDesign", bundle: #bundle)
                        }
                    }
                    .font(.subheadline.weight(.semibold))
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(.rect)
                }
                .buttonStyle(.borderless)
                .accessibilityIdentifier("codeBlock.showAll")
            }
        }
        #if os(iOS)
        .fullScreenCover(isPresented: $opened) { CodeReader(source: source, language: language, lineCount: long.lineCount) }
        #else
        .sheet(isPresented: $opened) { CodeReader(source: source, language: language, lineCount: long.lineCount) }
        #endif
    }

    private var isColoured: Bool { source.utf8.count <= CodeColourKey.colouredBytes }
}

struct CodeLanguage: View {
    let name: String

    var body: some View {
        Text(verbatim: name.uppercased())
            .font(.caption2.weight(.bold))
            .kerning(0.8)
            .foregroundStyle(.tertiary)
    }
}

struct CopyCodeButton: View {
    let source: String
    @State private var copied = false

    var body: some View {
        Button(action: copy) {
            Group {
                if copied {
                    Label("Copied", systemImage: "checkmark")
                } else {
                    Label("Copy", systemImage: "doc.on.doc")
                }
            }
            .font(.caption.weight(.semibold))
        }
        .buttonStyle(.borderless)
        .accessibilityHint(Text("Copies the whole block"))
    }

    private func copy() {
        Clipboard.copy(source)
        withAnimation(.snappy) { copied = true }
        Task {
            try? await Task.sleep(for: .seconds(2))
            withAnimation(.snappy) { copied = false }
        }
    }
}
