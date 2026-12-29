// implements: app-resend
import AlondraDesign
import SwiftUI
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

/// Stays until the person closes it: the only place left for what they wrote on a card that is gone.
public struct UnsentTextBanner: View {
    let text: String
    let close: () -> Void
    @State private var copied = false

    public init(text: String, close: @escaping () -> Void) {
        self.text = text; self.close = close
    }

    public var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: "text.badge.xmark")
                .foregroundStyle(Palette.rose)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 8) {
                Text(OutcomeStyle.cardGoneWithText)
                    .font(.footnote)
                    .foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
                Button(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc", action: copy)
                    .font(.footnote.weight(.semibold))
                    .buttonStyle(.borderless)
                    .tint(Palette.dawn)
                    .accessibilityIdentifier("unsent.copy")
            }
            Spacer(minLength: 0)
            Button("OK", action: close)
                .font(.footnote.weight(.semibold))
                .buttonStyle(.borderless)
                .tint(Palette.dawn)
                .accessibilityHint("Hides this notice")
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .modifier(BannerBackground())
        .sensoryFeedback(.success, trigger: copied)
        .accessibilityElement(children: .contain)
    }

    private func copy() {
        Self.copy(text)
        withAnimation(.snappy) { copied = true }
    }

    static func copy(_ text: String) {
        #if canImport(UIKit)
        UIPasteboard.general.string = text
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
    }
}
