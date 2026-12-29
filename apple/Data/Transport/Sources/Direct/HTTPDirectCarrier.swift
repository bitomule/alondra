// implements: app-resend
// implements: phone-connection/measurements
import Foundation

/// Sealed requests over the Mac's direct HTTP port, on whichever address the router picks.
struct HTTPDirectCarrier: EnvelopeCarrier {
    let router: DirectRouter
    let http: DirectHTTP
    let pause: @Sendable (Duration) async throws -> Void

    /// Up to `attempts` tries, re-picking the route after a network failure or an impostor. A mutation that may have
    /// reached the Mac without an answer is `.unknown`, never silently dropped.
    func deliver(_ bytes: @escaping SealedBytes, open: @escaping @Sendable (Envelope) throws -> APIResponse, mutation: Bool,
                 timeout: Duration, attempts: Int, lifetime: DirectSessionLifetime) async throws -> CarrierAnswer {
        var mayHaveArrived = false
        var routeError = DirectRouteError.unreachable
        for attempt in 0..<attempts {
            try MutationScope.check()
            guard lifetime.isActive else { throw CancellationError() }
            if attempt > 0 { try await pause(.milliseconds(500)) }
            try MutationScope.check()
            let endpoint: DirectEndpoint
            do { endpoint = try await router.endpoint() }
            catch let error as DirectRouteError where mayHaveArrived {
                routeError = error
                break
            }
            try MutationScope.check()
            let context = await router.requestContext()
            try MutationScope.check()
            guard let body = try await bytes(mayHaveArrived) else { return .unknown }
            try MutationScope.check()
            let reply: HTTPReply
            do {
                reply = try await RequestTrace.exchange { try await http.post(endpoint, path: "/direct/request", body: body, timeout: timeout) }
            }
            catch let error as URLError where error.code == .cancelled { throw CancellationError() }
            catch let error as URLError {
                if await http.localNetworkDenied(error, at: endpoint) { routeError = .localNetworkDenied }
                mayHaveArrived = true
                await router.invalidate()
                continue
            }
            try MutationScope.check()
            guard lifetime.isActive else { throw CancellationError() }
            if reply.status == 200 {
                // Only an answer that opens with the pinned keys proves the address is this Mac.
                let opened: (envelope: Envelope, response: APIResponse)? = RequestTrace.measure(.open) {
                    guard let envelope = try? JSONDecoder().decode(Envelope.self, from: reply.body),
                          let response = try? open(envelope) else { return nil }
                    return (envelope, response)
                }
                if let (envelope, response) = opened {
                    await router.proved(endpoint, in: context, response: response, lifetime: lifetime)
                    return .sealed(envelope, response)
                }
                await router.reject(endpoint, in: context)
                continue
            }
            // A late request the Mac refused comes sealed to this device: only that proves it was the Mac.
            if reply.status == 401, let envelope = try? JSONDecoder().decode(Envelope.self, from: reply.body),
               case let .completed(_, refusal)? = try? open(envelope), let late = Self.lateness(refusal) {
                await router.proved(endpoint, in: context, response: .completed(status: 401, body: refusal), lifetime: lifetime)
                // An earlier try may have run it: the Mac has to be asked, not sent new bytes.
                return mutation && mayHaveArrived ? .unknown : .late(macNowMilliseconds: late)
            }
            // A bare status is not signed, so it never says anything about the Mac or this device,
            // not even from an address proved on this network: it only rules out that address.
            await router.reject(endpoint, in: context)
        }
        if mutation && mayHaveArrived { return .unknown }
        throw routeError
    }

    /// The Mac's clock from a sealed `expired` refusal; `.some(nil)` when it gave none.
    private static func lateness(_ body: Data) -> UInt64?? {
        guard let json = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
              json["error"] as? String == "expired" else { return nil }
        return .some((json["mac_now_ms"] as? NSNumber)?.uint64Value)
    }
}
