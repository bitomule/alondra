// implements: spec-map-apps
import AlondraDesign
import ComposableArchitecture
import SwiftUI

/// Every change that waits to be sent, with what it is about, to correct, take back or send them.
public struct ChangeRequestsList: View {
    let store: StoreOf<SpecMapFeature>
    public init(store: StoreOf<SpecMapFeature>) { self.store = store }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(store.shownRequests) { request in row(request) }
                }
                .padding(20)
            }
            .specSheetTitle(Text("Requested changes"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close", systemImage: "xmark") { store.send(.listClosed) } }
            }
            #if os(iOS)
            .safeAreaBar(edge: .bottom) { sendButton.buttonStyle(.glassProminent).padding(.horizontal, 20).padding(.bottom, 12) }
            #else
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: 0) {
                    Divider()
                    sendButton.buttonStyle(.borderedProminent).padding(20)
                }
                .background(.background)
            }
            #endif
        }
    }

    private var sendButton: some View {
        Button { store.send(.sendTapped) } label: { Text("Send the requested changes").frame(maxWidth: .infinity) }
            .controlSize(.large).tint(Palette.advance).disabled(store.shownRequests.isEmpty)
    }

    private func row(_ request: ChangeRequest) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            about(request)
            Text(request.text).font(.body).foregroundStyle(Palette.ink).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            ChangeRequestControls(store: store, request: request)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card, in: .rect(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Palette.hairline))
        .accessibilityElement(children: .contain)
    }

    private func about(_ request: ChangeRequest) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            if case .passage = request.subject { Text("In the plan").font(.caption.weight(.bold)).foregroundStyle(.secondary) }
            Text(store.map.about(request.subject)).font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if case .gone = request.subject {
                Label("its element is gone", systemImage: "questionmark.diamond").font(.caption.weight(.semibold)).foregroundStyle(Palette.gold)
            }
        }
    }
}
