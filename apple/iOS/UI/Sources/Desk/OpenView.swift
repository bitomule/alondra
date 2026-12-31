// implements: iphone-duo
import AlondraContract
import AlondraDesign
import AlondraFeatures
import SwiftUI

extension EnvironmentValues {
    /// What is open beside the list, so its row shows it. Nil where a list opens screens over itself.
    @Entry var openView: ViewKey?
}

extension View {
    /// Marks the row whose link is open beside the list.
    func marksOpen(_ link: AlondraContract.Link?, cornerRadius: CGFloat) -> some View {
        modifier(OpenMark(link: link, cornerRadius: cornerRadius))
    }
}

private struct OpenMark: ViewModifier {
    let link: AlondraContract.Link?
    let cornerRadius: CGFloat
    @Environment(\.openView) private var openView

    private var isOpen: Bool {
        guard let openView, case .view(let key)? = link else { return false }
        return key == openView.rawValue
    }

    func body(content: Content) -> some View {
        content
            .overlay {
                if isOpen {
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .strokeBorder(Palette.dawn.opacity(0.7), lineWidth: 1.5)
                }
            }
            .accessibilityAddTraits(isOpen ? .isSelected : [])
    }
}
