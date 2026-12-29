@testable import AlondraFeed
import AlondraContract
import AlondraTransport
import AlondraTestSupport
import Foundation
import Testing

/// What one send meets on its way to the Mac and back.
private enum Leg: Sendable {
    /// Lost before the Mac: nothing ran.
    case lost
    /// The Mac ran it and its reply was lost.
    case replyLost
    case delivered
    /// The sealed bytes are too old for the relay and the Mac.
    case expired
    case running
}

/// A Mac behind an unreliable network. Like the daemon it records every answer by its ID and
/// replies to a repeat with what it already did; `applied` counts what really ran.
private actor UnreliableMac: ViewTransport {
    private var submits: [Leg]
    private var resends: [Leg]
    private var lookupsReachable: [Bool]
    private var records: [String: ActionResponse] = [:]
    private(set) var applied: [ActionRequest] = []
    private(set) var sent: [ActionRequest] = []
    private var refusal: (any Error)?
    private var runningLookups: Int
    private let runningLookupError: APIError
    private let onSend: @Sendable (Int) -> Void
    private var journalErrors: [any Error]
    private var reportErrors: [any Error]
    private let reply: String
    private(set) var reports: [DeliveryFailure] = []
    private(set) var journalReads = 0

    init(submits: [Leg] = [.delivered], resends: [Leg] = [], lookupsReachable: [Bool] = [],
         refusal: (any Error)? = nil, runningLookups: Int = 0, runningLookupError: APIError = .inProgress,
         journalErrors: [any Error] = [], reportErrors: [any Error] = [],
         reply: String = #"{"protocol":1,"outcome":"applied","stamp":"Answered","revision":2}"#,
         onSend: @escaping @Sendable (Int) -> Void = { _ in }) {
        self.journalErrors = journalErrors; self.reportErrors = reportErrors; self.reply = reply
        self.submits = submits; self.resends = resends; self.lookupsReachable = lookupsReachable
        self.refusal = refusal; self.onSend = onSend
        self.runningLookups = runningLookups
        self.runningLookupError = runningLookupError
    }

    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch { throw FeedError.unknownCommand }
    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed {
        throw FeedError.unknownCommand
    }
    func reportDeliveryFailure(_ failure: DeliveryFailure) async throws {
        if !reportErrors.isEmpty { throw reportErrors.removeFirst() }
        reports.append(failure)
    }
    func actionJournal(dataEpoch: String) async throws -> ActionJournalState? {
        journalReads += 1
        if !journalErrors.isEmpty { throw journalErrors.removeFirst() }
        return try JSONDecoder().decode(ActionJournalState.self, from: Data(
            #"{"protocol":1,"data_epoch":"\#(dataEpoch)","generation":1,"max_pending":128,"max_ranges":129,"max_sequence":9007199254740991}"#.utf8))
    }
    func acknowledgeActions(_ acknowledgment: ActionJournalAcknowledgment) async throws {}

    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        try await travel(request, body: body, leg: submits.isEmpty ? .delivered : submits.removeFirst())
    }

    func resendAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse? {
        try await travel(request, body: body, leg: resends.isEmpty ? .delivered : resends.removeFirst())
    }

    func lookupAction(_ request: ActionRequest, body: Data) async throws -> Recorded<ActionResponse> {
        if runningLookups > 0 {
            runningLookups -= 1
            throw runningLookupError
        }
        let reachable = lookupsReachable.isEmpty ? true : lookupsReachable.removeFirst()
        guard reachable else { throw URLError(.networkConnectionLost) }
        return records[request.commandId].map(Recorded.answered) ?? .absent
    }

    private func travel(_ request: ActionRequest, body: Data, leg: Leg) async throws -> ActionResponse {
        #expect(try ContractCodec.encode(request) == body)
        sent.append(request)
        onSend(sent.count)
        if let refusal { self.refusal = nil; throw refusal }
        switch leg {
        case .running:
            _ = try run(request)
            throw APIError.inProgress
        case .lost: throw URLError(.networkConnectionLost)
        case .expired: throw OperationError.sealExpired
        case .replyLost:
            _ = try run(request)
            throw OperationError.outcomeUnknown
        case .delivered:
            return try run(request)
        }
    }

    private func run(_ request: ActionRequest) throws -> ActionResponse {
        if let recorded = records[request.commandId] { return recorded }
        applied.append(request)
        let response = try ContractCodec.decode(ActionResponse.self, from: Data(reply.utf8))
        records[request.commandId] = response
        return response
    }
}

@Suite(.temporaryFiles) struct AnswerDeliveryTests {
    private let material = Data(repeating: 9, count: 32)
    private let scope = ActionIntentScope(service: "paired-mac", device: "phone", credentialRevision: "credential")
    private func answer(_ nonce: String = "10000000-0000-4000-8000-000000000001") -> ActionRequest {
        ActionRequest(commandId: nonce, dataEpoch: "epoch", client: .ios, lang: "en",
            actionId: "ans:question-1@4", optionId: "yes", input: ActionInput(text: "Ship it"), resolvesCard: true)
    }

    private func store(_ directory: URL) async throws -> ViewActionIntentStore {
        try await ViewActionIntentStore(directory: directory, keyMaterial: material, scope: scope)
    }

    /// The store is written by deliveries and their cleanup; both end before the test's files go.
    private func settle(_ sender: ViewActionSender) async {
        await sender.drainDeliveries()
        await sender.drainRetirement()
    }

    /// What wakes a waiting delivery in the app, again and again, while `work` runs.
    private func woken<T: Sendable>(_ sender: ViewActionSender, _ work: @Sendable () async throws -> T) async rethrows -> T {
        let events = Task {
            while !Task.isCancelled {
                await sender.retryNow()
                await Task.yield()
            }
        }
        defer { events.cancel() }
        return try await work()
    }

    @Test(arguments: [401, 403, 404, 409, 410, 422, 503])
    func typedUnknownIsFinalButRunningAndLegacyUnknownKeepRetrying(status: Int) {
        let running = APIError.from(status: status, body: Data(#"{"kind":"in_progress","error":"in_progress"}"#.utf8))
        let unknown = APIError.from(status: status, body: Data(#"{"kind":"outcome_unknown","reason":"interrupted","error":"outcome_unknown"}"#.utf8))
        let legacy = APIError.from(status: status, body: Data(#"{"kind":"outcome_unknown","error":"outcome_unknown"}"#.utf8))
        #expect(ActionDeliveryDisposition(running) == .retry)
        #expect(ActionDeliveryDisposition(unknown) == .final)
        #expect(ActionDeliveryDisposition(legacy) == .retry)
        let beforeKind = APIError.from(status: status, body: Data(#"{"error":"outcome_unknown"}"#.utf8))
        #expect(ActionDeliveryDisposition(beforeKind) == .retry)
    }

    @Test(arguments: [false, true])
    func aRunningActionWithAnExpiredSealWaitsForItsOriginalResult(legacy: Bool) async throws {
        let mac = UnreliableMac(submits: [.running], resends: [.expired], runningLookups: 2,
            runningLookupError: legacy ? .outcomeUnknown(reason: nil) : .inProgress)
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())
        let response = try await woken(sender) { try await sender.deliver(prepared) }
        #expect(response.outcome == .applied)
        let sent = await mac.sent.map(\.commandId)
        #expect(sent == Array(repeating: prepared.commandId, count: legacy ? 3 : 1),
            "running waits for its result; legacy unknown may resend the same bytes but never replaces the ID")
        #expect(await mac.applied.map(\.commandId) == [prepared.commandId])
        #expect(await sender.unresolvedCommandIDs().isEmpty)
        await settle(sender)
    }

    @Test(arguments: [401, 403, 404, 409, 410, 422, 503])
    func aTypedUnknownEndsDeliveryAndClearsTheQueue(status: Int) async throws {
        let error = APIError.from(status: status, body: Data(#"{"kind":"outcome_unknown","reason":"unrecorded"}"#.utf8))
        let mac = UnreliableMac(refusal: error)
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())
        await #expect(throws: error) { try await woken(sender) { try await sender.deliver(prepared) } }
        #expect(await mac.sent.map(\.commandId) == [prepared.commandId])
        #expect(await sender.unresolvedCommandIDs().isEmpty)
        #expect(sender.undelivered.current.isEmpty)
        await settle(sender)
    }

    @Test func aLostReplyIsReadFromTheMacsRecordAndTheAnswerRunsOnce() async throws {
        let mac = UnreliableMac(submits: [.replyLost])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())

        let response = try await woken(sender) { try await sender.deliver(prepared) }

        #expect(response.outcome == .applied)
        #expect(await mac.applied.map(\.commandId) == [prepared.commandId])
        #expect(await mac.sent.count == 1, "the record answered it; nothing went again")
        #expect(await sender.unresolvedCommandIDs().isEmpty)
        await settle(sender)
    }

    @Test func anAnswerLostOnTheWayGoesAgainAsTheSameCommandUntilItArrives() async throws {
        let mac = UnreliableMac(submits: [.lost], resends: [.lost, .lost, .delivered])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())

        let response = try await woken(sender) { try await sender.deliver(prepared) }

        #expect(response.outcome == .applied)
        #expect(await mac.sent.map(\.commandId) == Array(repeating: prepared.commandId, count: 4))
        #expect(await mac.applied.count == 1)
        await settle(sender)
    }

    @Test func duplicatesThatReachTheMacAreAnsweredFromItsRecordNeverRunTwice() async throws {
        let mac = UnreliableMac(submits: [.replyLost], resends: [.replyLost, .delivered], lookupsReachable: [false, false])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())

        let response = try await woken(sender) { try await sender.deliver(prepared) }

        #expect(response.outcome == .applied)
        #expect(await mac.sent.count == 3, "the Mac received the answer three times")
        #expect(await mac.applied.count == 1, "and ran it once")
        await settle(sender)
    }

    // spec: app-resend/delivery/retries-on-events [unit]
    @Test func retryNowSendsAWaitingAnswerAtOnce() async throws {
        let firstTry = AsyncStream<Void>.makeStream()
        let mac = UnreliableMac(submits: [.lost], lookupsReachable: [false], onSend: { _ in firstTry.continuation.yield() })
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())

        let delivery = Task { try await sender.deliver(prepared) }
        for await _ in firstTry.stream { break }
        for _ in 0..<200 { await Task.yield() }
        #expect(await mac.sent.count == 1, "nothing but an event makes it go again")
        await sender.retryNow()
        let response = try await delivery.value

        #expect(response.outcome == .applied)
        #expect(await mac.applied.count == 1)
        await settle(sender)
    }

    @Test func expiredBytesBecomeANewIDOnlyOnceTheMacSaysItNeverFinishedTheOld() async throws {
        let mac = UnreliableMac(submits: [.lost, .delivered], resends: [.expired, .expired], lookupsReachable: [false, true])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())

        let response = try await woken(sender) { try await sender.deliver(prepared) }

        #expect(response.outcome == .applied)
        let sent = await mac.sent.map(\.commandId)
        #expect(sent.count == 4)
        #expect(Array(sent.prefix(3)) == Array(repeating: prepared.commandId, count: 3),
                "while the Mac could not be asked, the old ID is never replaced")
        let old = try #require(ActionOperationID(rawValue: prepared.commandId))
        let last = try #require(sent.last)
        let new = try #require(ActionOperationID(rawValue: last))
        #expect(new.generation == old.generation && new.sequence == old.sequence + 1 && new.nonce == old.nonce)
        #expect(await mac.applied.map(\.commandId) == [new.rawValue])
        #expect(await mac.applied.first?.input == prepared.input)
        #expect(await sender.unresolvedCommandIDs().isEmpty)
        await settle(sender)
    }

    @Test func aConflictIsRetriedByItsKindNeverByTheWordsBesideIt() {
        func disposition(_ body: String) -> ActionDeliveryDisposition {
            ActionDeliveryDisposition(APIError.from(status: 409, body: Data(body.utf8)))
        }
        #expect(disposition(#"{"error":"The Mac could not tell","kind":"outcome_unknown"}"#) == .retry)
        #expect(disposition(#"{"error":"outcome_unknown"}"#) == .retry, "a daemon from before kind sends the code alone")
        #expect(disposition(#"{"error":"outcome_unknown","kind":"operation_conflict"}"#) == .final)
        #expect(disposition(#"{"error":"The command conflicts with another"}"#) == .final)
    }

    @Test func aRefusalFromTheMacEndsTheDeliveryAndLeavesNothingQueued() async throws {
        let mac = UnreliableMac(refusal: APIError.forbidden(kind: "device_revoked", detail: nil, reasons: []))
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())

        await #expect(throws: APIError.forbidden(kind: "device_revoked", detail: nil, reasons: [])) {
            try await woken(sender) { try await sender.deliver(prepared) }
        }
        #expect(await mac.sent.count == 1)
        #expect(await sender.unresolvedCommandIDs().isEmpty)
        #expect(sender.undelivered.current.isEmpty)
        await settle(sender)
    }

    @Test func anAnswerForDataTheMacResetCanNeverBeDelivered() async throws {
        let mac = UnreliableMac(submits: [.lost], lookupsReachable: [false])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let prepared = try await sender.prepare(answer())
        await sender.resumeDeliveries(dataEpoch: "another-epoch")

        await #expect(throws: ActionDeliveryError.dataReset) { try await woken(sender) { try await sender.deliver(prepared) } }
        #expect(await mac.applied.isEmpty)
        await settle(sender)
    }

    @Test func anAnswerLeftByAnEarlierLaunchIsDeliveredOnItsOwnAndItsCardStaysOutUntilThen() async throws {
        let directory = try TestFiles.directory()
        let gone = UnreliableMac(submits: [.lost], lookupsReachable: [false])
        let first = ViewActionSender(transport: gone, intents: try await store(directory))
        let prepared = try await first.prepare(answer())
        let tried = Task { try await first.deliver(prepared) }
        while await gone.sent.isEmpty { await Task.yield() }
        await first.stop()
        _ = await tried.result
        #expect(first.undelivered.current == ["question-1"])

        let mac = UnreliableMac()
        let relaunched = ViewActionSender(transport: mac, intents: try await store(directory))
        #expect(relaunched.undelivered.current == ["question-1"], "the queue drawn after the relaunch keeps the card out")
        await relaunched.resumeDeliveries(dataEpoch: "epoch")
        await woken(relaunched) { await relaunched.drainDeliveries() }

        #expect(await mac.applied.map(\.commandId) == [prepared.commandId])
        #expect(await relaunched.unresolvedCommandIDs().isEmpty)
        #expect(relaunched.undelivered.current.isEmpty)
        await settle(first)
        await settle(relaunched)
    }

    // spec: app-resend/delivery/a-connection-cut-while-an-answer-is-prepared-waits-for-the-next-event [unit]
    @Test func aCutWhileTheAnswerIsPreparedWaitsAndTheAnswerGoesOnce() async throws {
        let mac = UnreliableMac(journalErrors: [CancellationError(), URLError(.cancelled)])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))

        let response = try await woken(sender) {
            try await sender.deliver(try await sender.prepare(answer()))
        }

        #expect(response.outcome == .applied)
        #expect(await mac.journalReads == 3)
        #expect(await mac.applied.map(\.input.text) == ["Ship it"])
        await sender.drainFailureReports()
        #expect(await mac.reports.isEmpty, "a cut that was waited out is not a failure")
        await settle(sender)
    }

    @Test func anAnswerThePersonCancelsWhileItIsPreparedIsNotSentNorReported() async throws {
        let mac = UnreliableMac(journalErrors: Array(repeating: URLError(.notConnectedToInternet), count: 1_000))
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        let preparation = Task { try await sender.prepare(answer()) }
        while await mac.journalReads == 0 { await Task.yield() }
        preparation.cancel()
        await #expect(throws: CancellationError.self) { try await preparation.value }
        #expect(await mac.sent.isEmpty)
        #expect(await mac.reports.isEmpty)
        await settle(sender)
    }

    // spec: app-resend/delivery/the-mac-s-log-says-why-an-app-could-not-deliver-an-answer [unit]
    @Test func whyAnAnswerFailedReachesTheMacOnceItAnswersAndHoldsNothingThePersonWrote() async throws {
        let refused = APIError.forbidden(kind: nil, detail: "Ship it", reasons: [])
        let mac = UnreliableMac(refusal: refused, journalErrors: [ViewActionIntentError.unreadableStore],
                                reportErrors: [URLError(.notConnectedToInternet), URLError(.notConnectedToInternet)])
        let sender = ViewActionSender(transport: mac, intents: try await store(TestFiles.directory()))
        await #expect(throws: ViewActionIntentError.unreadableStore) { try await sender.prepare(answer()) }
        await sender.drainFailureReports()
        let prepared = try await sender.prepare(answer())
        await #expect(throws: refused) { try await sender.deliver(prepared) }
        await sender.drainFailureReports()
        #expect(await mac.reports.isEmpty, "the Mac was out of reach")

        await sender.retryNow()
        await sender.drainFailureReports()

        let reports = await mac.reports
        #expect(reports.map(\.stage) == [.prepare, .send])
        #expect(reports.map(\.client) == [.ios, .ios])
        #expect(reports.map(\.cause) == ["AlondraFeed.ViewActionIntentError", "AlondraTransport.APIError"])
        await settle(sender)
    }

    @Test func onlyTheLatestFailuresWaitAndAMacThatTakesNoneEndsThem() async throws {
        let unreadable = Array(repeating: ViewActionIntentError.unreadableStore, count: 25)
        let away = UnreliableMac(journalErrors: unreadable, reportErrors: Array(repeating: URLError(.notConnectedToInternet), count: 25))
        let sender = ViewActionSender(transport: away, intents: try await store(TestFiles.directory()))
        for _ in unreadable {
            _ = try? await sender.prepare(answer())
            await sender.drainFailureReports()
        }
        await sender.retryNow()
        await sender.drainFailureReports()
        #expect(await away.reports.count == 20)
        await settle(sender)

        let older = UnreliableMac(journalErrors: [ViewActionIntentError.unreadableStore], reportErrors: [APIError.unexpected(status: 404)])
        let second = ViewActionSender(transport: older, intents: try await store(TestFiles.directory()))
        _ = try? await second.prepare(answer())
        await second.drainFailureReports()
        await second.retryNow()
        await second.drainFailureReports()
        #expect(await older.reports.isEmpty)
        await settle(second)
    }

    // spec: app-resend/delivery/the-text-of-an-answer-to-a-card-that-is-no-longer-open-is-not-lost [unit]
    @Test(arguments: [true, false])
    func onlyAnAnswerNoScreenFollowsGivesItsTextBackHere(followed: Bool) async throws {
        let directory = try TestFiles.directory()
        let gone = #"{"protocol":1,"outcome":"no_longer_available","replaced_by":"question-2"}"#
        let mac = UnreliableMac(reply: gone)
        let sender = ViewActionSender(transport: mac, intents: try await store(directory))
        let prepared = try await sender.prepare(answer())
        if followed {
            _ = try await sender.deliver(prepared)
        } else {
            await sender.resumeDeliveries(dataEpoch: "epoch")
            await woken(sender) { await sender.drainDeliveries() }
        }
        let marker = ReturnedAnswer(request: answer("20000000-0000-4000-8000-000000000001"), ending: .undelivered(URLError(.cancelled)))
        sender.returned.add(marker)
        var back = sender.returned.stream().makeAsyncIterator()
        let first = try #require(await back.next())
        if followed {
            #expect(first == marker, "the screen that sent it heard it")
        } else {
            #expect(first.request.input.text == "Ship it")
            guard case .replied(let reply) = first.ending else { Issue.record("the Mac answered"); return }
            #expect(reply.replacedBy == "question-2")
        }
        await settle(sender)
    }
}
