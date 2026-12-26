// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// A change the reader asked for, on its node, with the ways to correct it or take it back.
struct ChangeRequestCard: View {
    let store: StoreOf<SpecMapFeature>
    let request: ChangeRequest

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("Your request", systemImage: "text.bubble.fill").font(.caption.weight(.bold)).foregroundStyle(Palette.dawn)
            Text(request.text).font(.subheadline).foregroundStyle(Palette.ink).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            ChangeRequestControls(store: store, request: request)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.dawn.opacity(0.10), in: .rect(cornerRadius: 14, style: .continuous))
    }
}
