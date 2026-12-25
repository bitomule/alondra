// implements: card-reading
import AlondraContract
import AlondraFeatures
import SwiftUI

struct MacCardButtonStyle: ButtonStyle {
    let role: ActionRole
    var family: (fill: Color, text: Color)?
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        configuration.label
            .foregroundStyle(isEnabled ? foreground : Color.secondary)
            .background(fill.opacity(isEnabled ? 1 : 0.3), in: shape)
            .overlay(shape.strokeBorder(role == .neutral && family == nil ? MacCardPalette.neutralBorder : .clear))
            .contentShape(shape)
            .opacity(configuration.isPressed ? 0.8 : 1)
    }

    private var fill: Color {
        if let family { return family.fill }
        return switch role {
        case .advance: MacCardPalette.advance
        case .risk: MacCardPalette.risk
        case .neutral: .clear
        }
    }

    private var foreground: Color {
        if let family { return family.text }
        return switch role {
        case .advance: MacCardPalette.onAdvance
        case .risk: MacCardPalette.onRisk
        case .neutral: .primary
        }
    }
}
