// implements: phone-connection/measurements
import Foundation
import Synchronization

public struct HTTPReply: Sendable {
    public let status: Int
    public let body: Data
    /// From the first bytes of the answer to the last, when the transport knows it.
    public let download: Duration?

    public init(status: Int, body: Data, download: Duration? = nil) {
        self.status = status; self.body = body; self.download = download
    }
}

public protocol HTTPTransport: Sendable {
    func send(_ request: URLRequest) async throws -> HTTPReply
}

/// URLSession's automatic redirects could forward a bearer token to another origin.
/// Sendable safety: the delegate has no stored mutable state; callbacks only reject redirects.
private final class NoRedirects: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

/// Tells when the first bytes of one answer arrived, and refuses redirects as the session does.
private final class AnswerTiming: NSObject, URLSessionTaskDelegate {
    private let download = Mutex<Duration?>(nil)
    var value: Duration? { download.withLock { $0 } }

    func urlSession(_ session: URLSession, task: URLSessionTask, didFinishCollecting metrics: URLSessionTaskMetrics) {
        guard let answer = metrics.transactionMetrics.last, let first = answer.responseStartDate, let last = answer.responseEndDate,
              last >= first else { return }
        download.withLock { $0 = .seconds(last.timeIntervalSince(first)) }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

actor URLSessionTransport: HTTPTransport {
    private let session: URLSession

    public init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        session = URLSession(configuration: config, delegate: NoRedirects(), delegateQueue: nil)
    }

    public func send(_ request: URLRequest) async throws -> HTTPReply {
        let timing = AnswerTiming()
        let (body, response) = try await session.data(for: request, delegate: timing)
        guard let http = response as? HTTPURLResponse else { throw RelayWireError.invalidResponse }
        return HTTPReply(status: http.statusCode, body: body, download: timing.value)
    }
}
