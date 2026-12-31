// implements: card-reading
import AlondraContract
import AlondraDesign
import AlondraFeatures
import SwiftUI

/// One card as the Mac shows it, drawn from what the server sends: the kind, what is needed, why,
/// one line of content, what it holds back, the buttons in a column and a reply field. Everything
/// longer is in the detail below it.
struct MacCardView: View {
    let card: Card
    var excludedActionIDs: Set<String> = []
    /// Why the card is back: the last answer to it did not go through.
    var returnReason: String?
    /// What was written in an answer that did not go: it is in the field again.
    var returnedText: ReturnedText?
    var onAction: (AlondraContract.Action) -> Void
    var onReply: (AlondraContract.Action, String) -> Void
    var onLink: (AlondraContract.Link) -> Void
    /// Told while the reply is written, so no single key does anything else.
    var typing: (Bool) -> Void = { _ in }
    var onFilledForm: (AlondraContract.Action, RequestedForm, [String: JSONValue]) -> Void = { _, _, _ in }

    @State private var reply = ""
    @State private var moreOpen = false
    /// What the person changed in the card's form; until then the form shows its defaults.
    @State private var formValues: [String: JSONValue]?
    @State private var formProblem: String?
    @FocusState private var replyFocused: Bool

    private var buttons: MacCardButtons { MacCardButtons(card, excluding: excludedActionIDs) }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            MacCardHeader(card: card)
            Text(MarkdownBlock.line(card.title)).font(.title2.weight(.semibold)).fixedSize(horizontal: false, vertical: true)
            if let meta = card.meta { subject(meta) }
            if let need = card.need, need != card.title {
                Text(MarkdownBlock.line(need)).font(.body.weight(.medium)).fixedSize(horizontal: false, vertical: true)
            }
            if let why = card.why {
                if card.detail == .included {
                    MarkdownView(markdown: Markdown(text: why)).fixedSize(horizontal: false, vertical: true)
                } else {
                    Text(MarkdownBlock.line(why)).font(.body).fixedSize(horizontal: false, vertical: true)
                }
            }
            if let chosen = card.chosen {
                Text(MarkdownBlock.line(chosen)).font(.callout.weight(.medium)).fixedSize(horizontal: false, vertical: true)
            }
            if !card.attachments.isEmpty { CardAttachmentGallery(attachments: card.attachments) }
            if !card.blocks.isEmpty || !card.blockedBy.isEmpty { MacBlockChips(card: card, open: onLink) }
            if let form = card.form {
                RequestedFormView(form: form, values: Binding(get: { formValues ?? form.initialValues }, set: { formValues = $0; formProblem = nil }))
                    .onChange(of: form) { formValues = nil; formProblem = nil }
                if let formProblem {
                    Text(formProblem).font(.callout).foregroundStyle(MacCardPalette.risk).fixedSize(horizontal: false, vertical: true)
                }
            }
            MacActionColumn(buttons: buttons, moreOpen: $moreOpen, family: MacCardPalette.family(card.kind), onAction: press)
            if let returnReason {
                Text(returnReason).font(.callout).foregroundStyle(MacCardPalette.risk).fixedSize(horizontal: false, vertical: true)
            }
            if let action = card.reply {
                MacReplyField(action: action, tint: MacCardPalette.kind(card.kind), text: $reply, focus: $replyFocused) {
                    send(action)
                }
            }
        }
        .padding(18)
        .frame(maxWidth: 640, alignment: .leading)
        .background(MacCardPalette.surface, in: .rect(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(MacCardPalette.hairline))
        .background {
            if card.detail == .included {
                MacShortcuts(buttons: buttons, moreOpen: $moreOpen, onAction: press, reply: card.reply != nil ? { replyFocused = true } : nil)
                    .disabled(replyFocused)
            }
        }
        .onChange(of: returnedText, initial: true) { _, returned in
            if let returned { reply = UnsentTexts.adding(returned.text, to: reply) }
        }
        .onChange(of: replyFocused) { _, focused in typing(focused) }
        .onDisappear { typing(false) }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private func subject(_ meta: String) -> some View {
        let text = Text(meta).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.leading)
        if let link = card.subjectLink {
            Button { onLink(link) } label: { text.underline().fixedSize(horizontal: false, vertical: true) }
                .buttonStyle(.plain).pointerStyle(.link)
        } else {
            text.fixedSize(horizontal: false, vertical: true)
        }
    }

    /// An option answers at once; what the person already wrote in the card's field goes with it.
    private func press(_ action: AlondraContract.Action) {
        if let form = card.form, form.isFilled(by: action) {
            let values = formValues ?? form.initialValues
            formProblem = form.problem(values)
            if formProblem == nil { onFilledForm(action, form, values) }
            return
        }
        guard let words = action.carrying(reply) else { return onAction(action) }
        reply = ""
        onReply(action, words)
    }

    private func send(_ action: AlondraContract.Action) {
        let text = reply.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty || action.comments != nil else { return }
        reply = ""
        onReply(action, text)
    }
}
