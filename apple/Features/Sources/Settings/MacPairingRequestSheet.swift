import SwiftUI

/// Allow answers only once the request has been on screen for a moment, so a key already on its
/// way when the sheet appears cannot approve a device nobody has read.
public struct PairingApprovalArming: Equatable, Sendable {
    public static let delay: TimeInterval = 1.5

    public let shownAt: Date

    public init(shownAt: Date) {
        self.shownAt = shownAt
    }

    public var armsAt: Date { shownAt.addingTimeInterval(Self.delay) }

    public func canAllow(at now: Date) -> Bool { now >= armsAt }
}

/// A device on this network asks to use this Mac. Allow it only when its screen shows the
/// same code; the first answer here, in the notification or in the TUI decides.
public struct MacPairingRequestSheet: View {
    let request: PairingRequest
    let error: String?
    let now: () -> Date
    let decide: (Bool) -> Void
    @State private var arming: PairingApprovalArming
    @State private var armed: Bool
    @State private var armedFor: String

    public init(request: PairingRequest, error: String?, now: @escaping () -> Date = Date.init,
                decide: @escaping (Bool) -> Void) {
        self.request = request
        self.error = error
        self.now = now
        self.decide = decide
        let arming = PairingApprovalArming(shownAt: now())
        _arming = State(initialValue: arming)
        _armed = State(initialValue: arming.canAllow(at: now()))
        _armedFor = State(initialValue: request.id)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Label("A device wants to use Alondra", systemImage: "lock.shield").font(.title2.bold())
            Text("Allow “\(request.name)” only if its screen shows this same code.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Text(verbatim: request.code)
                .font(.system(size: 40, weight: .bold, design: .monospaced))
                .tracking(4)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
                .background(.quaternary, in: .rect(cornerRadius: 12))
                .accessibilityIdentifier("pairingRequest.code")
            if let error { Text(error).foregroundStyle(.red) }
            HStack {
                Button("Deny", role: .destructive) { decide(false) }
                    .accessibilityIdentifier("pairingRequest.deny")
                Spacer()
                Button("Allow") { if arming.canAllow(at: now()) { decide(true) } }
                    .buttonStyle(.borderedProminent)
                    .disabled(!armed)
                    .accessibilityIdentifier("pairingRequest.allow")
            }
            .controlSize(.large)
        }
        .padding(28)
        .frame(idealWidth: 440, maxWidth: 440)
        .task(id: request.id) { await arm() }
    }

    private func arm() async {
        if armedFor != request.id {
            armedFor = request.id
            arming = PairingApprovalArming(shownAt: now())
            armed = false
        }
        while !Task.isCancelled && !arming.canAllow(at: now()) {
            try? await Task.sleep(for: .seconds(arming.armsAt.timeIntervalSince(now())))
        }
        armed = !Task.isCancelled
    }
}
