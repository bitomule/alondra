// implements: app-resend
import AlondraContract
import AlondraTransport
import Foundation

extension DeliveryFailure {
    /// The error's kind and code, never its description, which can quote the person or name a file.
    init?(_ error: any Error, client: ViewClient, stage: Stage) {
        let reporter: Client
        switch client {
        case .ios: reporter = .ios
        case .mac: reporter = .mac
        case .tui: return nil
        }
        let described = error as NSError
        self.init(client: reporter, stage: stage, cause: described.domain, code: described.code)
    }
}
