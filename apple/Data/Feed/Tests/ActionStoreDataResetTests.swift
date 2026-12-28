@testable import AlondraFeed
import AlondraContract
import AlondraTransport
import AlondraTestSupport
import Foundation
import Testing

private actor RecreatablePeer: ViewTransport {
    private(set) var posts: [ActionRequest] = []
    private var epoch = "old-data"
    private var generation: UInt64
    private var answering = false
    private let posted: AsyncStream<Void>.Continuation
    nonisolated let submissions: AsyncStream<Void>

    init(generation: UInt64) {
        self.generation = generation
        (submissions, posted) = AsyncStream.makeStream()
    }

    func recreate(generation: UInt64) {
        epoch = "new-data"; self.generation = generation; answering = true
    }

    func actionJournal(dataEpoch: String) async throws -> ActionJournalState? {
        guard dataEpoch == epoch else { throw OperationError.invalidEndpoint }
        return try JSONDecoder().decode(ActionJournalState.self, from: Data("""
            {"protocol":1,"data_epoch":"\(epoch)","generation":\(generation),"max_pending":128,"max_ranges":129,"max_sequence":9007199254740991}
            """.utf8))
    }
    func acknowledgeActions(_ acknowledgment: ActionJournalAcknowledgment) async throws {}
    func fetchView(key: String, client: ViewClient, lang: String, known: String?) async throws -> ViewFetch { throw FeedError.unknownCommand }
    func fetchChanges(client: ViewClient, lang: String, wait: UInt, cursor: String?, views: [OpenViewVersion]) async throws -> ViewFeed { throw FeedError.unknownCommand }
    func submitAction(_ request: ActionRequest, body: Data) async throws -> ActionResponse {
        posts.append(request)
        posted.yield()
        guard answering, request.dataEpoch == epoch else { throw OperationError.outcomeUnknown }
        return try ContractCodec.decode(ActionResponse.self,
            from: Data(#"{"protocol":1,"outcome":"applied","stamp":"Applied","revision":2}"#.utf8))
    }
}

@Suite(.temporaryFiles) struct ActionStoreDataResetTests {
    private let material = Data(repeating: 7, count: 32)
    private let scope = ActionIntentScope(service: "http://127.0.0.1:4141", device: "this-mac", credentialRevision: "key")

    private func request(_ nonce: Int, epoch: String) -> ActionRequest {
        ActionRequest(commandId: "00000000-0000-4000-8000-00000000000\(nonce)", dataEpoch: epoch, client: .mac, lang: "en",
            actionId: "ans:question@\(nonce)", optionId: "yes", input: ActionInput(), resolvesCard: true)
    }
    private func store(_ directory: URL) async throws -> ViewActionIntentStore {
        try await ViewActionIntentStore(directory: directory, keyMaterial: material, scope: scope)
    }

    @Test(arguments: [(UInt64(1), UInt64(1)), (3, 1), (1, 2)])
    func aMacRecreatedAtTheSameAddressTakesNewActionsAndNeverTheOldOnes(before: UInt64, after: UInt64) async throws {
        let directory = try TestFiles.directory()
        let peer = RecreatablePeer(generation: before)
        let first = ViewActionSender(transport: peer, intents: try await store(directory))
        let old = try await first.prepare(request(1, epoch: "old-data"))
        await #expect(throws: OperationError.outcomeUnknown) { try await first.send(old) }
        await peer.recreate(generation: after)

        let relaunched = ViewActionSender(transport: peer, intents: try await store(directory))
        await relaunched.reconcilePending(dataEpoch: "new-data")
        await relaunched.resumeDeliveries(dataEpoch: "new-data")
        let new = try await relaunched.prepare(request(2, epoch: "new-data"))
        #expect(try await relaunched.deliver(new).stamp == "Applied")

        #expect(await peer.posts.map(\.commandId) == [old.commandId, new.commandId])
        #expect(await relaunched.unresolvedCommandIDs().isEmpty)
        #expect(try await store(directory).restored.isEmpty)
    }

    @Test func aNotificationAnswerReachesTheRecreatedMac() async throws {
        let directory = try TestFiles.directory()
        let peer = RecreatablePeer(generation: 3)
        let first = ViewActionSender(transport: peer, intents: try await store(directory))
        let old = try await first.prepare(request(1, epoch: "old-data"))
        await #expect(throws: OperationError.outcomeUnknown) { try await first.send(old) }
        await peer.recreate(generation: 1)

        let notification = ViewActionSender(transport: peer, intents: try await store(directory))
        #expect(try await notification.sendNow(request(2, epoch: "new-data")).stamp == "Applied")
        #expect(await peer.posts.map(\.dataEpoch) == ["old-data", "new-data"])
    }

    @Test(arguments: [(UInt64(1), UInt64(1)), (3, 1), (1, 2)])
    func aDeliveryStillWaitingWhenTheMacIsRecreatedEndsAsResetWithoutAnotherPost(before: UInt64, after: UInt64) async throws {
        let directory = try TestFiles.directory()
        let peer = RecreatablePeer(generation: before)
        let sender = ViewActionSender(transport: peer, intents: try await store(directory))
        let old = try await sender.prepare(request(1, epoch: "old-data"))
        let waiting = Task { try await sender.deliver(old) }
        for await _ in peer.submissions { break }
        await peer.recreate(generation: after)
        let new = try await sender.prepare(request(2, epoch: "new-data"))
        await sender.retryNow()
        await #expect(throws: ActionDeliveryError.dataReset) { try await waiting.value }
        #expect(await peer.posts.map(\.commandId) == [old.commandId])
        #expect(try await sender.send(new).stamp == "Applied")
    }

    @Test func aScreenStillShowingTheDeletedDataCannotTakeTheStoreBack() async throws {
        let directory = try TestFiles.directory()
        let peer = RecreatablePeer(generation: 3)
        let sender = ViewActionSender(transport: peer, intents: try await store(directory))
        _ = try await sender.prepare(request(1, epoch: "old-data"))
        await peer.recreate(generation: 1)
        let new = try await sender.prepare(request(2, epoch: "new-data"))
        await #expect(throws: OperationError.invalidEndpoint) { try await sender.prepare(request(3, epoch: "old-data")) }
        #expect(try await store(directory).restored.map(\.request.commandId) == [new.commandId])
    }
}
