// implements: app-resend
import AlondraDesign
import AlondraAttachments
import AlondraContract
import AlondraFeatures
import AlondraMacWorkspace
import AlondraAccount
import AlondraDemo
import AlondraNetworkReachability
import AlondraFeed
import ComposableArchitecture
import Observation
import SwiftUI

struct MacServiceRoot: View {
    let owner: MacWorkspaceOwner
    let notices: MacLocalNotices
    @Environment(\.openWindow) private var openWindow
    @Environment(\.scenePhase) private var phase
    @State private var connectingRemote = false
    @State private var demoSession: UUID?
    private var account: AccountSession { owner.account }
    var body: some View {
        Group {
            if let demoSession {
                MacViewsDemoScene(reset: { self.demoSession = UUID() }, exit: { self.demoSession = nil })
                    .id(demoSession)
            } else {
            switch owner.route {
            case .searching:
                ProgressView("Looking for Alondra on this Mac…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .local:
                if let services = owner.services {
                    MacServiceWindow(services: services, account: owner.showsThisMac ? nil : account,
                                     workspace: owner, notices: notices)
                        .id(ObjectIdentifier(services))
                }
            case .remote:
                LaunchGate(store: account.store, hasServices: account.services != nil) {
                    if let services = account.services {
                        MacServiceWindow(services: services, account: account, workspace: owner, notices: notices)
                            .id(ObjectIdentifier(services))
                    }
                } restoring: {
                    RestoreConnectionView(store: account.store, networkChanges: { NetworkReachability.shared.changes() },
                                      hints: { NetworkReachability.shared.retryHints() })
                } onboarding: {
                    if connectingRemote || account.store.phase != .signedOut {
                        MacServicePairingScreen(store: account.store)
                            .safeAreaInset(edge: .bottom) {
                                if account.store.phase == .signedOut { demoButton }
                            }
                    } else {
                        MacLocalDaemonMissingView(connectToAnotherMac: { connectingRemote = true },
                                                  exploreDemo: { demoSession = UUID() })
                    }
                }
            }
            }
        }
        .task { await owner.run() }
        .onAppear { notices.openWindow = openWindow }
        .onChange(of: phase, initial: true) { _, phase in
            switch phase {
            case .active: Task { await account.goLive() }
            case .background: Task { await account.goIdle(pausingUpdates: false) }
            default: break
            }
        }
        .sheet(item: Binding(get: { notices.shownPairing }, set: { shown in
            if shown == nil, let id = notices.shownPairing?.id { notices.dismissedPairings.insert(id) }
        })) { request in
            MacPairingRequestSheet(request: request, error: notices.pairingError) { allow in
                Task { await notices.decide(request.id, allow: allow) }
            }
        }
    }

    private var demoButton: some View {
        Button("Explore the demo") { demoSession = UUID() }
            .accessibilityIdentifier("demo.enter")
            .padding()
    }
}

private struct MacViewsDemoScene: View {
    let reset: () -> Void
    let exit: () -> Void
    @State private var store = Store(initialState: MacAppFeature.State()) {
        MacAppFeature()
    } withDependencies: {
        $0.viewsClient = ViewsClient.demoInDeviceLanguage()
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Label("Demo · Sample data", systemImage: "sparkles")
                Spacer()
                Button("Reset demo", action: reset).accessibilityIdentifier("demo.reset")
                Button("Exit demo", action: exit).accessibilityIdentifier("demo.exit")
            }
            .font(.callout).padding().background(.thinMaterial)
            MacServiceWorkspace(store: store, accountContent: DemoAccountView())
        }
        .environment(\.openURL, OpenURLAction { _ in .discarded })
    }
}

private struct DemoAccountView: View {
    var body: some View {
        ContentUnavailableView("Demo workspace", systemImage: "sparkles",
            description: Text("Everything here is sample data. Actions stay in memory and never reach a real account."))
    }
}

/// The captures of the sandbox open a row, and press a button of it, at launch, because driving the window needs an accessibility grant.
@MainActor
private enum SandboxCapture {
    static func show(in store: StoreOf<MacAppFeature>) {
        let environment = ProcessInfo.processInfo.environment
        guard environment["ALONDRA_SANDBOX"] == "1", let title = environment["ALONDRA_SHOW_ROW"],
              let document = store.macPresentation.sidebarDocument,
              let key = key(ofRowTitled: title, in: rows(in: document)) else { return }
        if let label = environment["ALONDRA_PRESS"], !pressed {
            pressed = true
            press(label, in: store)
        }
        guard store.macPresentation.selection != .viewKey(key) else { return }
        NSApplication.shared.windows.first(where: \.isVisible)?.setFrame(NSRect(x: 40, y: 40, width: 1400, height: 900), display: true)
        store.send(.macPresentation(.select(.viewKey(key))))
        FileHandle.standardOutput.write(Data("\(shownMark)\n".utf8))
    }

    private static func press(_ label: String, in store: StoreOf<MacAppFeature>) {
        Task {
            try? await Task.sleep(for: .seconds(6))
            let items = store.macPresentation.detailDocument?.sections.flatMap(\.items) ?? []
            let buttons = items.flatMap { item -> [AlondraContract.Action] in if case .actions(let bar) = item { bar.actions } else { [] } }
            guard let action = buttons.first(where: { $0.label == label }) else { return }
            store.send(.macPresentation(.beginViewAction(action)))
            guard action.confirm != nil else { return }
            try? await Task.sleep(for: .seconds(2))
            store.send(.macPresentation(.action(.submit)))
        }
    }

    private static let shownMark = "ALONDRA_ROW_SHOWN"
    private static var pressed = false

    private static func rows(in document: ViewDocument) -> [Row] {
        document.sections.flatMap(\.items).compactMap { if case .row(let row) = $0 { row } else { nil } }
    }

    private static func key(ofRowTitled title: String, in rows: [Row]) -> String? {
        for row in rows {
            if ([row.title] + row.badges.map(\.text)).contains(where: { $0.contains(title) }), case .view(let key)? = row.link { return key }
            if let key = key(ofRowTitled: title, in: row.children) { return key }
        }
        return nil
    }
}

/// Scene dependency assembly; authentication and I/O are process-owned by the account.
@MainActor @Observable
private final class MacServiceWindowContext {
    let settings = MacSettingsContext()
    private(set) var storedFiles: StoredFiles?
    private(set) var attachmentFiles: CardAttachmentFiles?
    private(set) var store: StoreOf<MacAppFeature>?
    func connect(_ services: Connection) async {
        guard store == nil else { return }
        let viewsFeed = await services.viewsFeed
        let viewActionSender = await services.viewActionSender
        guard !Task.isCancelled else { return }
        storedFiles = StoredFiles { try await viewsFeed.fetchAttachment($0) }
        attachmentFiles = CardAttachmentFiles(directory: CardAttachmentFiles.defaultDirectory, download: { attachment, file, progress in
            try await viewsFeed.downloadAttachment(attachment, to: file, progress: progress)
        }, isGone: FeedError.attachmentIsGone)
        store = Store(initialState: MacAppFeature.State()) { MacAppFeature() } withDependencies: {
            $0.viewsClient = ViewsClient.live(session: viewsFeed, sender: viewActionSender, monitor: services.monitor)
            $0.mcpSignIn = services.mcpSignInClient(browser: McpSignInBrowser())
            $0.attachmentImport = Connection.attachmentImportClient()
            $0.attachmentUpload = AttachmentUploadClient(uploadWithProgress: { draft, progress in
                try await services.uploadAttachment(draft.data, name: draft.name, transferID: draft.id, progress: progress)
            })
        }
    }
}

private struct MacServiceWindow: View {
    let services: Connection
    let account: AccountSession?
    let workspace: MacWorkspaceOwner
    let notices: MacLocalNotices
    @State private var context = MacServiceWindowContext()
    var body: some View {
        Group {
            if let store = context.store {
                MacServiceWorkspace(store: store, accountContent: MacServiceSettingsScene(services: services, owner: account,
                                                                                         workspace: workspace, context: context.settings))
                    .connectionLostOverlay(account?.shownConnection(store.connection, for: services) ?? store.connection,
                                           hasSavedData: store.macPresentation.sidebarDocument != nil && account?.needsSignIn(for: services) != true,
                                           retry: retry,
                                           signIn: account.map { account in { account.store.send(.reauthenticate) } },
                                           settings: { store.send(.settingsPresented(true)) },
                                           pairAgain: account.flatMap { account in
                                               account.pairAgainAction(for: services) {
                                                   context.settings.requestLinkMac(unopened: { account.pairAgain(macID: nil) })
                                                   store.send(.settingsPresented(true))
                                               }
                                           },
                                           localNetworkSettings: account.map { account in { account.openLocalNetworkSettings() } })
                    .environment(\.storedFiles, context.storedFiles)
                    .environment(\.cardAttachmentFiles, context.attachmentFiles)
                    .environment(\.connectionState, store.connection)
                    .environment(\.connectionRecovery, ConnectionRecovery(retry: retry,
                        localNetworkSettings: account.map { account in { account.openLocalNetworkSettings() } }))
                    .onChange(of: notices.openedCard, initial: true) { _, card in
                        guard let card else { return }
                        store.send(.macPresentation(.select(.viewKey("card:\(card)"))))
                        notices.openedCard = nil
                    }
                    .onChange(of: store.macPresentation.sidebarDocument?.version, initial: true) {
                        SandboxCapture.show(in: store)
                    }
            } else {
                ProgressView("Opening workspace…")
            }
        }
        .task { await context.connect(services) }
        .retriesConnection(networkChanges: { NetworkReachability.shared.changes() },
                           hints: { NetworkReachability.shared.retryHints() }) {
            retry()
            account?.store.send(.retryNow)
        }
    }

    private func retry() {
        Task { await services.retryViewsConnection() }
    }
}
