import AlondraAccount
import AlondraTransport
import Foundation
import Synchronization

/// The servers of the account, the one it signs in with and the relay, which answer nothing while silent.
final class AccountServers: AuthHTTPTransport, HTTPTransport {
    enum Answer: Equatable, Sendable { case silent, account(String), expired }

    private struct State {
        var answer: Answer
        var asked: [String] = []
        var nonce: String?
        var waiting: [CheckedContinuation<Void, Never>] = []
    }

    private let state: Mutex<State>

    init(_ answer: Answer) { state = Mutex(State(answer: answer)) }

    var current: Answer { state.withLock { $0.answer } }
    var asked: [String] { state.withLock { $0.asked } }

    func answer(_ answer: Answer) {
        let waiting = state.withLock { state in
            state.answer = answer
            defer { state.waiting = [] }
            return state.waiting
        }
        waiting.forEach { $0.resume() }
    }

    /// Someone signs in at the browser: the next token says so.
    func signIn(nonce: String) { state.withLock { $0.nonce = nonce } }

    func forgetRequests() { state.withLock { $0.asked = [] } }

    private func heard(_ request: URLRequest) async -> (path: String, answer: Answer) {
        let path = request.url!.path
        await withCheckedContinuation { continuation in
            let answers = state.withLock { state in
                state.asked.append(path)
                guard state.answer == .silent else { return true }
                state.waiting.append(continuation)
                return false
            }
            if answers { continuation.resume() }
        }
        return (path, state.withLock { $0.answer })
    }

    func send(_ request: URLRequest) async throws -> AuthHTTPResponse {
        let (path, answer) = await heard(request)
        let realm = "https://auth.getalondra.com/realms/alondra"
        let connect = realm + "/protocol/openid-connect"
        func reply(_ status: Int, _ body: [String: Any]) throws -> AuthHTTPResponse {
            AuthHTTPResponse(status: status, body: try JSONSerialization.data(withJSONObject: body))
        }
        if answer == .silent { throw URLError(.timedOut) }
        if path.hasSuffix("openid-configuration") {
            return try reply(200, ["issuer": realm, "authorization_endpoint": connect + "/auth", "token_endpoint": connect + "/token",
                                   "revocation_endpoint": connect + "/revoke", "userinfo_endpoint": connect + "/userinfo"])
        }
        guard case .account(let owner) = answer else { return try reply(400, ["error": "invalid_grant"]) }
        if path.hasSuffix("/token") {
            var token: [String: Any] = ["access_token": "access", "refresh_token": "refresh", "token_type": "Bearer", "expires_in": 300]
            if let nonce = state.withLock({ $0.nonce }) {
                let claims = try JSONSerialization.data(withJSONObject: ["iss": realm, "aud": "alondra-ios", "nonce": nonce,
                                                                         "exp": Int(Date().timeIntervalSince1970) + 3_600])
                token["id_token"] = "eyJhbGciOiJSUzI1NiJ9." + claims.base64EncodedString()
                    .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "") + ".signature"
            }
            return try reply(200, token)
        }
        return try reply(200, ["sub": owner])
    }

    func send(_ request: URLRequest) async throws -> HTTPReply {
        let (path, answer) = await heard(request)
        switch (path, answer) {
        case (_, .silent): throw URLError(.timedOut)
        case ("/v1/bootstrap", _):
            return HTTPReply(status: 200, body: Data(#"{"protocol":1,"epoch":"BwcHBwcHBwcHBwcHBwcHBw","iroh_relay":"https://iroh.example.com"}"#.utf8))
        case ("/v1/iroh-node", _): return HTTPReply(status: 204, body: Data())
        case ("/v1/account/devices", _): return HTTPReply(status: 200, body: Data(#"{"macs":[]}"#.utf8))
        default: return HTTPReply(status: 404, body: Data())
        }
    }
}
