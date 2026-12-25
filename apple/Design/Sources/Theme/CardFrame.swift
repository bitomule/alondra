// implements: card-reading
import AlondraContract
import Foundation

public extension Card {
    /// Where the line under the title leads: the task it names.
    var subjectLink: AlondraContract.Link? { context.first { $0.text == meta }?.link }

    /// Who sends the card and from which Mac, as the server words it.
    var origin: String? { badges.isEmpty ? nil : badges.map(\.text).joined(separator: " · ") }
}

public func relativeSince(_ raw: String) -> String? {
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    guard let date = fractional.date(from: raw) ?? ISO8601DateFormatter().date(from: raw) else { return nil }
    return relative(Int64(date.timeIntervalSince1970 * 1_000))
}
