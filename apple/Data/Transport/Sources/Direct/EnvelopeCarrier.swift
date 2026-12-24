// implements: app-resend
import Foundation

/// What came back for one sealed request.
enum CarrierAnswer: Sendable {
    /// The Mac's sealed answer, already opened with the pinned keys.
    case sealed(Envelope, APIResponse)
    /// A refusal the carrier trusts as the Mac's own, with no sealed answer.
    case plain(APIResponse)
    /// A mutation that may have reached the Mac without an answer.
    case unknown
    /// The Mac got the request after it expired and ran nothing, leaving its ID free; it says what
    /// its clock read then, when it could.
    case late(macNowMilliseconds: UInt64?)
}

/// The bytes of one sealed request, asked for before every send, so none the Mac would refuse as
/// expired leaves this device. Nil when they are too old and cannot be sealed again, because an
/// earlier send may already have run the operation they carry.
typealias SealedBytes = @Sendable (_ mayHaveArrived: Bool) async throws -> Data?

/// How a sealed request reaches one Mac and its sealed answer comes back. `open` accepts only an
/// answer sealed with the pinned keys for this request.
protocol EnvelopeCarrier: Sendable {
    func deliver(_ bytes: @escaping SealedBytes, open: @escaping @Sendable (Envelope) throws -> APIResponse, mutation: Bool,
                 timeout: Duration, attempts: Int, lifetime: DirectSessionLifetime) async throws -> CarrierAnswer
}
