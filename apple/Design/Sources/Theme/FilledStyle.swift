import SwiftUI

public struct FilledStyle: ButtonStyle {
    public let tint: Color

    public init(tint: Color) { self.tint = tint }

    public func makeBody(configuration: Configuration) -> some View {
        Face(tint: tint, configuration: configuration)
    }

    private struct Face: View {
        @Environment(\.isEnabled) private var isEnabled
        let tint: Color
        let configuration: Configuration

        var body: some View {
            configuration.label
                .foregroundStyle(Palette.onAccent)
                .background(tint, in: .rect(cornerRadius: 18, style: .continuous))
                .opacity(isEnabled ? 1 : 0.4)
                .scaleEffect(configuration.isPressed ? 0.97 : 1)
                .animation(.spring(duration: 0.25, bounce: 0.4), value: configuration.isPressed)
        }
    }
}
