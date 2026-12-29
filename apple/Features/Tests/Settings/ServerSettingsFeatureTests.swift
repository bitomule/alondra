import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

@MainActor
final class ServerSettingsFeatureTests: XCTestCase {
    private func store(reconnected: LockIsolated<[String]> = LockIsolated([]),
                       reply: @escaping @Sendable () async throws -> ActionResponse = { try Responses.applied() }) -> TestStoreOf<ServerSettingsFeature> {
        let store = TestStore(initialState: ServerSettingsFeature.State(key: .mcpServers, client: .ios, lang: "es")) { ServerSettingsFeature() } withDependencies: {
            $0.uuid = .incrementing
            $0.mcpSignIn.reconnect = { target in reconnected.withValue { $0.append(target) } }
            $0.viewsClient.perform = { _ in try await reply() }
        }
        store.exhaustivity = .off
        return store
    }

    private func row(_ document: ViewDocument, _ section: String, _ title: String) throws -> AlondraContract.Row {
        let items = try XCTUnwrap(document.sections.first { $0.id == section }).items
        return try XCTUnwrap(items.compactMap { item -> AlondraContract.Row? in if case .row(let row) = item { row } else { nil } }.first { $0.title == title })
    }

    func testTheDaemonsViewIsShownAsItComesAndItsActionsGoThroughTheGenericActions() async throws {
        let document = try Fixtures.document("mcp-servers-ios-es")
        let store = store()
        await store.send(.loaded(document))
        XCTAssertEqual(store.state.document, document)
        XCTAssertEqual(store.state.actions.dataEpoch, document.dataEpoch)
        let signOut = try XCTUnwrap(try row(document, "yours", "github").actions.first { $0.confirm != nil })
        await store.send(.perform(signOut))
        await store.receive(\.actions.present)
        await store.receive(\.actions.submit)
        XCTAssertEqual(store.state.actions.confirmation, signOut.confirm, "the daemon's confirmation is asked before anything is sent")
    }

    func testConnectOpensTheSignInHereAndReconnectAsksTheMac() async throws {
        let document = try Fixtures.document("mcp-servers-ios-es")
        let reconnected = LockIsolated<[String]>([])
        let store = store(reconnected: reconnected)
        await store.send(.loaded(document))
        let linear = try row(document, "yours", "linear")
        let connect = try XCTUnwrap(linear.actions.first?.link)
        await store.send(.follow(connect))
        XCTAssertEqual(store.state.signIn?.card, linear.id, "the sign-in opens in Settings, on the server's target")
        let reconnect = try XCTUnwrap(try row(document, "yours", "github").actions.first?.link)
        await store.send(.follow(reconnect))
        await store.receive(\.reconnected)
        XCTAssertEqual(reconnected.value.count, 1)
        XCTAssertNotNil(store.state.notice)
    }

    private func programs(reply: @escaping @Sendable () async throws -> ActionResponse,
                          after: ViewDocument,
                          unreadable: Bool = false) throws -> (ViewDocument, TestStoreOf<ServerSettingsFeature>) {
        let store = TestStore(initialState: ServerSettingsFeature.State(key: .programs)) { ServerSettingsFeature() } withDependencies: {
            $0.uuid = .incrementing
            $0.viewsClient.perform = { _ in try await reply() }
            $0.viewsClient.load = { _, _ in
                if unreadable { throw URLError(.timedOut) }
                return .document(after)
            }
        }
        store.exhaustivity = .off
        return (try Fixtures.document("programs-ios"), store)
    }

    /// The "Programs" view with the Codex row saying `subtitle`, and offering `button` or nothing.
    private func programsDocument(codex subtitle: String, button: String?, version: String) throws -> ViewDocument {
        let data = try Data(contentsOf: Fixtures.directory().appendingPathComponent("programs-ios.json"))
        var view = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        var sections = try XCTUnwrap(view["sections"] as? [[String: Any]])
        var items = try XCTUnwrap(sections[0]["items"] as? [[String: Any]])
        let index = try XCTUnwrap(items.firstIndex { $0["id"] as? String == "codex" })
        var actions = try XCTUnwrap(items[index]["actions"] as? [[String: Any]])
        actions[0]["label"] = button
        items[index]["actions"] = button == nil ? [] : actions
        items[index]["subtitle"] = subtitle
        sections[0]["items"] = items
        view["sections"] = sections
        view["version"] = version
        return try ContractCodec.decode(ViewDocument.self, from: JSONSerialization.data(withJSONObject: view))
    }

    private let offers = [("Update", "0.163.0 · 0.180.0 available, with GPT-9 Nova"),
                          ("Retry", "0.163.0 · Not updated: No space")]

    // spec: settings-screen/programs/instant-answer [unit]
    func testPressingChangesTheRowAndDisablesItsButtonBeforeTheMacAnswers() async throws {
        for (button, said) in offers {
            let gate = Gate()
            let offered = try programsDocument(codex: said, button: button, version: "v-offered")
            let (_, store) = try programs(reply: {
                await gate.wait()
                return try Responses.applied()
            }, after: offered)
            await store.send(.loaded(offered))
            let codex = try row(offered, "programs", "Codex")
            XCTAssertEqual(codex.actions.map(\.label), [button])
            await store.send(.perform(try XCTUnwrap(codex.actions.first)))
            await store.receive(\.actions.sending)
            let pressed = store.state.shown(codex)
            XCTAssertEqual(pressed.subtitle, "Preparing the update…", button)
            XCTAssertEqual(pressed.actions, [], button)
            await gate.open()
            await store.receive(\.confirmed)
            XCTAssertEqual(store.state.shown(codex), codex, "the Mac's view has the last word")
        }
    }

    // spec: settings-screen/programs/instant-answer [unit]
    func testARefusedPressPutsTheRowBackAndSaysWhy() async throws {
        for (button, said) in offers {
            let offered = try programsDocument(codex: said, button: button, version: "v-offered")
            let (_, store) = try programs(reply: {
                try Fixtures.response(#"{"protocol":1,"outcome":"rejected","message":"This action is no longer available"}"#)
            }, after: offered)
            await store.send(.loaded(offered))
            let codex = try row(offered, "programs", "Codex")
            await store.send(.perform(try XCTUnwrap(codex.actions.first)))
            await store.receive(\.actions.answered)
            await store.receive(\.actions.delegate.failed)
            XCTAssertEqual(store.state.shown(codex), codex, button)
            XCTAssertEqual(codex.actions.map(\.label), [button])
            XCTAssertEqual(store.state.error, "This action is no longer available")
        }
    }

    private enum Happens: CaseIterable { case changeAnnounced, connectionBack, screenReopened }

    // spec: settings-screen/programs/reading-that-fails [unit]
    func testAReadingThatFailedIsMadeAgainWithoutAPress() async throws {
        let offered = try programsDocument(codex: "0.163.0 · 0.180.0 available", button: "Update", version: "v-offered")
        let newest = try programsDocument(codex: "0.180.0 · up to date", button: nil, version: "v-newest")
        for happens in Happens.allCases {
            let served = LockIsolated(offered)
            let observations = LockIsolated<[AsyncThrowingStream<ViewFetch, any Error>.Continuation]>([])
            let (reconnections, reconnect) = AsyncStream<Void>.makeStream()
            let store = TestStore(initialState: ServerSettingsFeature.State(key: .programs)) { ServerSettingsFeature() } withDependencies: {
                $0.uuid = .incrementing
                $0.viewsClient.perform = { _ in try Responses.applied() }
                $0.viewsClient.load = { _, _ in throw URLError(.timedOut) }
                $0.viewsClient.observe = { _ in
                    AsyncThrowingStream { continuation in
                        observations.withValue { $0.append(continuation) }
                        continuation.yield(.document(served.value))
                    }
                }
                $0.viewsClient.reconnections = { reconnections }
            }
            store.exhaustivity = .off
            await store.send(.task)
            await store.receive(\.loaded)
            let codex = try row(offered, "programs", "Codex")
            await store.send(.perform(try XCTUnwrap(codex.actions.first)))
            await store.receive(\.unread)
            XCTAssertEqual(store.state.shown(codex).subtitle, "Preparing the update…")

            served.setValue(newest)
            switch happens {
            case .changeAnnounced:
                observations.value.last?.yield(.document(newest))
            case .connectionBack:
                observations.value.last?.finish(throwing: URLError(.networkConnectionLost))
                reconnect.yield()
            case .screenReopened:
                await store.send(.stop)
                await store.send(.task)
            }
            await store.receive(\.loaded)
            let shown = try row(try XCTUnwrap(store.state.document), "programs", "Codex")
            XCTAssertEqual(store.state.shown(shown).subtitle, "0.180.0 · up to date", "\(happens)")
            await store.send(.stop)
            await store.finish()
        }
    }

    // spec: settings-screen/programs/only-the-row-tells-it [unit]
    func testAnAcceptedUpdateLeavesNoNoticeBehind() async throws {
        let (document, store) = try programs(reply: { try Responses.applied() }, after: try Fixtures.document("programs-ios"))
        await store.send(.loaded(document))
        let codex = try row(document, "programs", "Codex")
        await store.send(.perform(try XCTUnwrap(codex.actions.first)))
        await store.receive(\.actions.delegate.completed)
        await store.skipReceivedActions()
        XCTAssertNil(store.state.notice)
    }

    private func deleteAction(_ document: ViewDocument) throws -> (AlondraContract.Row, WireAction) {
        let github = try row(document, "yours", "github")
        return (github, try XCTUnwrap(github.actions.first { $0.resolvesCard == true }))
    }

    func testDeletingAServerHidesItsRowOnceConfirmedAndKeepsItHiddenWhenTheMacDeletesIt() async throws {
        let document = try Fixtures.document("mcp-servers-ios-es")
        let gate = Gate()
        let store = store(reply: {
            await gate.wait()
            return try Responses.applied("Borrado")
        })
        await store.send(.loaded(document))
        let (github, delete) = try deleteAction(document)
        await store.send(.perform(delete))
        await store.receive(\.actions.submit)
        XCTAssertTrue(store.state.hiddenRows.isEmpty, "nothing goes while the confirmation is open")

        await store.send(.actions(.confirm))
        await store.receive(\.actions.sending)
        XCTAssertEqual(store.state.hiddenRows, [github.id], "the row goes before the Mac answers")
        await gate.open()
        await store.receive(\.actions.answered)
        XCTAssertEqual(store.state.hiddenRows, [github.id], "kept hidden until the Mac's view drops it")
        XCTAssertNil(store.state.error ?? store.state.actions.error)

        await store.send(.loaded(document))
        XCTAssertEqual(store.state.hiddenRows, [github.id], "a view from before the delete does not bring it back")
    }

    func testAFailedDeleteBringsTheRowBackWithTheMacsReason() async throws {
        let document = try Fixtures.document("mcp-servers-ios-es")
        let store = store(reply: {
            try Fixtures.response(#"{"protocol":1,"outcome":"rejected","message":"Claude Code no pudo borrar github"}"#)
        })
        await store.send(.loaded(document))
        let (_, delete) = try deleteAction(document)
        await store.send(.perform(delete))
        await store.receive(\.actions.submit)
        await store.send(.actions(.confirm))
        await store.receive(\.actions.delegate.failed)
        XCTAssertTrue(store.state.hiddenRows.isEmpty, "the row is back")
        XCTAssertEqual(store.state.error, "Claude Code no pudo borrar github")
    }

    func testAnActionThatKeepsItsRowNeverHidesIt() async throws {
        let document = try Fixtures.document("mcp-servers-ios-es")
        let store = store()
        await store.send(.loaded(document))
        let check = try XCTUnwrap(document.sections.flatMap(\.items).compactMap { item -> WireAction? in
            guard case .row(let row) = item else { return nil }
            return row.actions.first { $0.resolvesCard == false && $0.confirm == nil && $0.link == nil }
        }.first)
        await store.send(.perform(check))
        await store.receive(\.actions.sending)
        XCTAssertTrue(store.state.hiddenRows.isEmpty)
    }
}
