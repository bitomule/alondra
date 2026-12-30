// implements: iphone-duo
import AlondraContract
import AlondraDesign
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI

/// The list and what is open, both at once: side by side, one on each page of a half-open phone, or
/// what is read above the fold and what is touched below it.
///
/// The panes are laid out here and not by a system split view, which covers one with the other when
/// the open phone stands upright. Their sizes come from the reader around them, never from a measure of
/// the panes themselves: that one changes with what it sizes, and the layout never ends.
struct DeskView: View {
    let store: StoreOf<AppFeature>
    let room: Room
    @State private var list = CGRect.zero

    var body: some View {
        NavigationStack {
            GeometryReader { proxy in
                let pane = proxy.frame(in: .global)
                Group {
                    if store.arrangement == .laptop, let crease = room.crease { laptop(crease, in: pane) } else { columns(in: pane) }
                }
                .frame(width: pane.width, height: pane.height, alignment: .top)
            }
            .environment(\.sharesBackground, true)
            .background(DawnBackground())
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { controls }
        }
        .overlay { notice }
    }

    /// Over the foot of the list, where it covers no answer, or over the text while a reply takes the
    /// place of the list. It stays out of the stack: glass drawn there beside the card's own buttons
    /// is lost, and theirs with it.
    private var notice: some View {
        GeometryReader { proxy in
            let whole = proxy.frame(in: .global)
            let place = list.isEmpty ? whole : list
            NoticeToast(store: store)
                .frame(width: place.width, height: place.height, alignment: list.isEmpty ? .top : .bottom)
                .offset(x: place.minX - whole.minX, y: place.minY - whole.minY)
        }
    }

    private var waiting: some View {
        DeskList(store: store)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { list = $0 }
    }

    private func columns(in pane: CGRect) -> some View {
        HStack(spacing: 0) {
            waiting
                .frame(width: listWidth(in: pane))
                .overlay(alignment: .trailing) {
                    if room.crease == nil { Palette.hairline.frame(width: 1).ignoresSafeArea() }
                }
            if let crease = room.crease { Color.clear.frame(width: crease.frame.width) }
            opened(as: .desk).frame(maxWidth: .infinity)
        }
    }

    private func listWidth(in pane: CGRect) -> CGFloat {
        guard let crease = room.crease else { return pane.width * 2 / 5 }
        return max(room.origin.x + crease.frame.minX - pane.minX, 0)
    }

    /// The keyboard takes the whole page below the fold, so what is being written rises over it, under
    /// the text it answers. The panes keep their places in the hierarchy, or the field would lose the focus.
    private func laptop(_ crease: Crease, in pane: CGRect) -> some View {
        let isWriting = pane.maxY - room.origin.y - crease.frame.maxY < Self.leastPage
        let answers = openRoute?.state.takesAnswers == true
        return VStack(spacing: 0) {
            opened(as: .reading)
                .frame(height: isWriting ? nil : max(room.origin.y + crease.frame.minY - pane.minY, 0))
            Color.clear.frame(height: isWriting ? 0 : crease.frame.height)
            HStack(alignment: .top, spacing: 0) {
                if let route = openRoute, answers {
                    ZStack(alignment: .top) {
                        Color.clear.frame(height: 0)
                        RouteView(route: route, part: isWriting ? .replying : .answering, openView: openView)
                            .id(store.openScreen)
                    }
                    .frame(width: pane.width * (isWriting ? 1 : 0.55))
                }
                waiting
                    .frame(width: isWriting ? 0 : pane.width * (answers ? 0.45 : 1), height: isWriting ? 0 : nil)
                    .opacity(isWriting ? 0 : 1)
                    .accessibilityHidden(isWriting)
            }
            .frame(maxHeight: isWriting ? nil : .infinity)
        }
    }

    private static let leastPage: CGFloat = 120

    @ViewBuilder private func opened(as part: CardPart) -> some View {
        if store.tab == .newRequest, store.openScreen == nil {
            newRequest
        } else if let route = openRoute {
            RouteView(route: route, part: part, openView: openView)
                .id(store.openScreen)
        } else if store.deskIsLoading {
            ProgressView().controlSize(.large).tint(Palette.dawn)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            newRequest
        }
    }

    private var newRequest: some View {
        NewRequestView(store: store.scope(state: \.newRequest, action: \.newRequest))
    }

    private var openRoute: StoreOf<DetailRoute>? {
        guard let id = store.openScreen else { return nil }
        return switch store.tab {
        case .inbox: store.scope(state: \.inboxPath[id: id], action: \.inboxPath[id: id])
        case .tasks: store.scope(state: \.tasksPath[id: id], action: \.tasksPath[id: id])
        case .newRequest: store.scope(state: \.newRequestPath[id: id], action: \.newRequestPath[id: id])
        }
    }

    private func openView(_ key: ViewKey) { store.send(.open(store.tab, key)) }

    @ToolbarContentBuilder private var controls: some ToolbarContent {
        if store.canGoBack {
            ToolbarItem(placement: .topBarLeading) {
                Button("Back", systemImage: "chevron.backward") { store.send(.deskBack) }
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Button("Settings", systemImage: "gearshape") { store.send(.settingsPresented(true)) }
        }
        ToolbarItem(placement: .topBarTrailing) {
            MachineStatus(store: store.scope(state: \.triage, action: \.triage))
        }
        ToolbarItem(placement: room.size.width > room.size.height ? .bottomBar : .topBarTrailing) {
            Button("New", systemImage: "plus.bubble") { store.send(.deskOpened(ViewKey(rawValue: "new_request"))) }
        }
    }
}
