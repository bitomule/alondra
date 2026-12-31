// implements: app-resend
import AlondraLiveActivity
import AlondraNotifications
import AlondraTransport
import Foundation
import os
import UIKit

/// Owns the app's Live Activity controller for the whole process, wakes it when a Mac's grace
/// after reaching zero runs out, and keeps the relay told of this phone's tokens.
@MainActor final class LiveActivityRuntime {
    private static let log = Logger(subsystem: "com.bitomule.alondra", category: "live-activity")
    private var wakeTask: Task<Void, Never>?
    private var startedTask: Task<Void, Never>?
    private var registrationTask: Task<Void, Never>?
    private let keys = ActivityKeyFile()
    var onRegistrationChange: (@MainActor ([RegistrationFailure]) -> Void)?
    /// Reads the saved pairings when iOS starts the app with no window.
    var readPairings: (@MainActor () async throws -> Void)?
    private var keyStorageFailure: RegistrationFailure?

    private func registrationChanged() {
        onRegistrationChange?((registrar?.relayState.failures ?? []) + (registrar?.keyState.failures ?? [])
            + [keyStorageFailure].compactMap { $0 })
    }
    private(set) lazy var controller = LiveActivityController(host: ActivityKitHost(), open: { [keys] in keys?.opened($0) ?? [] }) { [weak self] date in
        self?.wake(at: date)
    }
    private lazy var registrar: ActivityRegistrar? = {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "AlondraPushKeychainAccessGroup") as? String,
              !group.isEmpty, !group.contains("$(") else { return nil }
        let identity = ActivityPhoneIdentity(accessGroup: group)
        let registrar = ActivityRegistrar(phoneID: { try identity.id() }, forgetPhoneID: { try? identity.forget() },
                                 environment: PushCenter.environment.rawValue)
        registrar.onChange = { [weak self] in self?.registrationChanged() }
        registrar.readPairings = { [weak self] in try await self?.readPairings?() }
        return registrar
    }()

    /// Listens first thing at launch, so an activity iOS started while the app was closed is seen
    /// and its token reaches the relay.
    func start() {
        startedTask = Task { [weak self] in
            for await _ in ActivityKitHost.started() { self?.controller.reconcile() }
        }
        registrationTask = Task { [weak self] in
            for await event in ActivityKitHost.registrationEvents() { self?.heard(event) }
        }
    }

    /// iOS wakes the app for a few seconds to hand over a token: it stays awake until the relay has it.
    private func heard(_ event: ActivityRegistrationEvent) {
        guard let registrar else { return }
        guard case .updateToken = event else { return registrar.handle(event) }
        let awake = BackgroundTime(name: "alondra.activity-token", in: .shared)
        registrar.handle(event)
        Task {
            await registrar.settled()
            awake.end()
        }
    }

    func retry() { registrar?.retry() }

    func enteredForeground() {
        controller.enteredForeground()
        registrar?.retry()
    }

    func relayPairings(_ clients: [NotificationClient], _ contexts: [NotificationDecryptionContext]) {
        var publicKeys: [String: String] = [:]
        keyStorageFailure = nil
        do {
            publicKeys = try keys?.update(contexts) ?? [:]
            if clients.contains(where: { publicKeys[$0.binding.value] == nil }) {
                keyStorageFailure = RegistrationFailure(operation: .activityKey, reason: .local)
            }
        } catch {
            if !clients.isEmpty { keyStorageFailure = RegistrationFailure(operation: .activityKey, reason: .local) }
            Self.log.error("the Live Activity keys cannot be saved: \((error as NSError).code, privacy: .public)")
        }
        if !clients.isEmpty, registrar == nil {
            keyStorageFailure = RegistrationFailure(operation: .activityKey, reason: .local)
        }
        registrar?.set(clients.map {
            ActivityRelayPairing(id: $0.identity, register: $0.registerActivity, unregister: $0.unregisterActivity,
                                 publicKey: publicKeys[$0.binding.value], giveKey: $0.giveActivityKey)
        })
        registrationChanged()
    }

    private func wake(at date: Date) {
        wakeTask?.cancel()
        wakeTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(max(0, date.timeIntervalSinceNow)))
            guard !Task.isCancelled else { return }
            self?.controller.reconcile()
        }
    }
}
