// implements: iphone-duo
import AlondraContract
import AlondraDesign
import AlondraFeatures
import ComposableArchitecture
import SwiftUI

/// The task a card comes from, under the card: how it stands and the last thing it said.
struct AskingTaskPanel: View {
    let store: StoreOf<CardDetailFeature>
    let task: ViewKey

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let detail = store.askingTaskDetail {
                Text("Task").font(.footnote.weight(.bold)).textCase(.uppercase).kerning(0.6).foregroundStyle(.secondary)
                    .accessibilityAddTraits(.isHeader)
                Button { store.send(.opened(task)) } label: { summary(detail) }
                    .buttonStyle(PressStyle())
                    .accessibilityIdentifier("cardDetail.task")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .mutedWhileSaved()
        .task(id: task) { store.send(.askingTaskShown) }
    }

    private func summary(_ detail: TaskDetail) -> some View {
        let tint = TaskStyle.tint(tone: detail.stateTone)
        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Glyph(symbol: TaskStyle.symbol(tone: detail.stateTone), tint: tint)
                VStack(alignment: .leading, spacing: 2) {
                    Text(MarkdownBlock.line(detail.title)).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                    if let state = detail.state {
                        Text(MarkdownBlock.line(state)).font(.caption.weight(.semibold)).foregroundStyle(tint)
                    }
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right").font(.caption.weight(.bold)).foregroundStyle(.tertiary).accessibilityHidden(true)
            }
            if let message = detail.lastMessage { MarkdownView(markdown: message.markdown) }
        }
        .multilineTextAlignment(.leading)
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card.opacity(0.85), in: .rect(cornerRadius: 24, style: .continuous))
        .contentShape(.rect)
    }
}
