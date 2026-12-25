// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// What can be done with a change that waits to be sent, and whether the Mac holds it yet.
struct ChangeRequestControls: View {
    let store: StoreOf<SpecMapFeature>
    let request: ChangeRequest

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if !request.confirmed { SheetSavingView(saving: store.overdue.isEmpty ? .saving : .overdue) }
            if store.canRequest {
                HStack(spacing: 18) {
                    Button { store.send(.editTapped(request)) } label: { target("Edit the request") }
                    Button(role: .destructive) { store.send(.removeTapped(request)) } label: { target("Remove the request") }.foregroundStyle(Palette.rose)
                }
                .font(.footnote.weight(.semibold)).buttonStyle(.borderless).tint(Palette.dawn)
                .padding(.vertical, -10)
            }
        }
    }

    private func target(_ title: LocalizedStringKey) -> some View {
        Text(title).frame(minHeight: 44).contentShape(.rect)
    }
}
