// implements: card-reading
import AlondraMermaid
import Foundation
import SwiftUI

/// A ` ```mermaid ` block drawn as a diagram. Until it is laid out, and whenever it cannot be drawn,
/// it shows the code block it has always been, the latter with a notice saying why. A diagram that
/// comes with a list saying the same shows it in place of the code, which is then never seen.
public struct MermaidBlockView: View {
    public static func handles(language: String?) -> Bool {
        language?.lowercased() == "mermaid"
    }

    let source: String
    let list: [String]
    @Environment(\.opensDiagramsAsLists) private var opensAsList
    @ScaledMetric(relativeTo: .subheadline) private var textSize: CGFloat = 14
    @State private var finished: (key: MermaidRenderCache.Key, rendering: MermaidRendering)?
    @State private var chosenText: Bool?
    @State private var width: CGFloat?

    public init(source: String, list: [String] = []) { self.source = source; self.list = list }

    private var showsText: Bool { chosenText ?? (opensAsList && !list.isEmpty) }

    public var body: some View {
        let key = MermaidRenderCache.Key(source: source, size: textSize.rounded())
        let rendering = finished?.key == key ? finished?.rendering : MermaidRenderCache.shared.cached(key)
        Group {
            switch rendering {
            case .diagram(let layout, let summary) where !showsText:
                diagram(layout, summary: summary, size: key.size)
            case .diagram:
                if list.isEmpty { code { toggle } } else { card { trailingToggle; MermaidListView(lines: list) } }
            case .notice(let notice):
                if list.isEmpty {
                    code { NoticeLine(phrase: notice.phrase) }
                } else {
                    card { NoticeLine(phrase: notice.phraseOverList); MermaidListView(lines: list) }
                }
            case nil:
                if list.isEmpty { code { EmptyView() } } else { card { ProgressView().frame(maxWidth: .infinity, minHeight: 120) } }
            }
        }
        .task(id: key) {
            if finished?.key == key { return }
            let rendering = await MermaidRenderCache.shared.rendering(key)
            finished = (key, rendering)
        }
    }

    private func diagram(_ layout: MermaidLayout, summary: MermaidSummary, size: CGFloat) -> some View {
        let words = MermaidWords.app
        let speech = MermaidSpeech(summary, words: words)
        let scale = MermaidScale.fitting(layout.size.width, in: width, textSize: size)
        let overflows = width.map { layout.size.width * scale > $0 } ?? false
        return card {
            trailingToggle
            ScrollView(.horizontal) {
                MermaidCanvas(layout: layout, theme: .alondra(size: size))
                    .scaleEffect(scale, anchor: .topLeading)
                    .frame(width: layout.size.width * scale, height: layout.size.height * scale, alignment: .topLeading)
            }
            .scrollDisabled(!overflows)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: speech.label))
            .accessibilityValue(Text(verbatim: speech.value))
            .accessibilityActions {
                if list.isEmpty {
                    Button(words(.showCode)) { chosenText = true }
                    Button(words(.copyCode), action: copy)
                }
            }
        }
        .contextMenu {
            if list.isEmpty {
                Button { chosenText = true } label: { Label(words(.showCode), systemImage: "chevron.left.forwardslash.chevron.right") }
                Button(action: copy) { Label(words(.copyCode), systemImage: "doc.on.doc") }
            }
        }
    }

    private func card(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6, content: content)
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.card, in: .rect(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Palette.hairline))
    }

    private var trailingToggle: some View {
        HStack {
            Spacer(minLength: 8)
            toggle
        }
    }

    private var toggle: some View {
        Button { chosenText = !showsText } label: {
            Group {
                if showsText {
                    toggleLabel(.diagram, systemImage: "point.3.connected.trianglepath.dotted")
                } else if !list.isEmpty {
                    toggleLabel(.list, systemImage: "list.bullet")
                } else {
                    toggleLabel(.code, systemImage: "chevron.left.forwardslash.chevron.right")
                }
            }
            .font(.caption.weight(.semibold))
        }
        .buttonStyle(.borderless)
    }

    private func toggleLabel(_ phrase: MermaidPhrase, systemImage: String) -> some View {
        Label {
            PhraseText(phrase: phrase)
        } icon: {
            Image(systemName: systemImage)
        }
    }

    private func code(@ViewBuilder header: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            header()
            CodeBlock(source: source, language: "mermaid")
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.night.opacity(0.7), in: .rect(cornerRadius: 12))
    }

    private func copy() { Clipboard.copy(source) }
}

private struct NoticeLine: View {
    let phrase: MermaidPhrase

    var body: some View {
        Label { PhraseText(phrase: phrase) } icon: { Image(systemName: "exclamationmark.triangle") }
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct PhraseText: View {
    let phrase: MermaidPhrase

    var body: some View {
        if phrase.arguments.isEmpty {
            Text(LocalizedStringKey(phrase.key), tableName: "AlondraDesign", bundle: #bundle)
        } else {
            Text(verbatim: MermaidWords.app(phrase))
        }
    }
}

extension EnvironmentValues {
    /// Diagrams that come with a list open on it, until the reader chooses the drawing.
    @Entry public var opensDiagramsAsLists = false
}
