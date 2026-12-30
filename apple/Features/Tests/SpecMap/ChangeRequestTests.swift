import AlondraContract
import AlondraFeatures
import AlondraFeed
import ComposableArchitecture
import XCTest

/// The changes the reader asks of the agent from the map and from the card's own text, in both apps.
@MainActor
final class ChangeRequestTests: XCTestCase {
    private func both(_ mac: () throws -> SpecMapMac, _ test: (SpecMapReader) async throws -> Void) async throws {
        for app in SpecMapReader.App.allCases { try await test(try await SpecMapReader.open(app, mac())) }
    }

    private func about(_ reader: SpecMapReader) -> [String] {
        reader.requests.compactMap { reader.specs?.map.about($0.subject) }
    }

    // spec: spec-map-apps/change-requests/request-from-a-node
    func testAChangeAskedOnANodeShowsAtOnceThereAndInTheBar() async throws {
        try await both({ try SpecMapMac() }) { reader in
            reader.mac.hold()
            reader.send(.nodeOpened(SpecMapMac.atOnce))
            let asked = try reader.ask(on: SpecMapMac.atOnce, "Also cover a refund cancelled halfway")
            XCTAssertEqual(reader.requests.map(\.text), ["Also cover a refund cancelled halfway"], "before the daemon answers")
            XCTAssertEqual(reader.requests.map(\.confirmed), [false])
            XCTAssertEqual(reader.specs?.requested, [SpecMapMac.atOnce])
            XCTAssertEqual(reader.specs?.requests(on: SpecMapMac.atOnce).map(\.text), ["Also cover a refund cancelled halfway"])

            await reader.mac.release()
            await asked.finished()
            XCTAssertEqual(reader.mac.requests.map(\.element), [SpecMapMac.atOnce])
            XCTAssertEqual(reader.mac.requests.map(\.title), ["Two refunds at the same time"])
            XCTAssertEqual(reader.requests.map(\.id), ["c1"], "it is the daemon's, once")
            XCTAssertEqual(reader.requests.map(\.confirmed), [true])
        }
    }

    // spec: spec-map-apps/change-requests/request-from-a-passage
    func testAChangeAskedOnAPassageJoinsTheOthers() async throws {
        try await both({ try SpecMapMac(requests: [SpecMapMac.three[0]]) }) { reader in
            await (try reader.ask(onPassage: SpecMapMac.passage, "Split this point in two")).finished()
            XCTAssertEqual(reader.requests.map(\.text).sorted(), ["Say who can ask for one", "Split this point in two"])
            XCTAssertEqual(reader.comments, 0, "the app keeps no comment of its own")
            XCTAssertEqual(reader.specs?.request(onPassage: SpecMapMac.passage)?.text, "Split this point in two")

            let long = String(repeating: "A long passage. ", count: 30)
            await (try reader.ask(onPassage: long, "Shorter")).finished()
            XCTAssertEqual(reader.mac.sent.map { $0.input.fields?["element"] }, [
                .string("passage:" + SpecMapMac.passage), .string("passage:" + long.prefix(200)),
            ])
        }
    }

    // spec: card-reading/plan-detail/a-change-is-asked-for-on-any-part-of-the-plan
    func testAChoiceAPointAndADetailOfAPlanWithSpecsAreAskedWithTheirWords() async throws {
        try await both({ try SpecMapMac() }) { reader in
            let written = ["Long means over 100 lines", "Shorten long code", "With one walk of the text."]
            for words in written { await (try reader.ask(onPassage: words, "On \(words)")).finished() }
            XCTAssertEqual(reader.mac.sent.map { $0.input.fields?["element"] }, written.map { .string("passage:" + $0) })
            XCTAssertEqual(reader.mac.requests.map(\.text), written.map { "On \($0)" })
            XCTAssertEqual(reader.mac.requests.map(\.title), written)
        }
    }

    func testTappingAPassageWithARequestCorrectsItInsteadOfAskingAgain() async throws {
        try await both({ try SpecMapMac(requests: SpecMapMac.three) }) { reader in
            await (try reader.ask(onPassage: SpecMapMac.passage, "Split it in three")).finished()
            XCTAssertEqual(reader.mac.verbs, ["edit-c3"])
            XCTAssertEqual(reader.mac.requests.map(\.text), ["Say who can ask for one", "Name the fees too", "Split it in three"])
        }
    }

    // spec: spec-map-apps/change-requests/card-and-map-agree
    func testARequestShowsOnTheCardAndOnItsMapBeforeTheDaemonAnswers() async throws {
        try await both({ try SpecMapMac() }) { reader in
            reader.mac.hold()
            try reader.ask(onPassage: SpecMapMac.passage, "Split this point in two")
            try await reader.seeTheSpecs()
            XCTAssertEqual(reader.requests.map(\.subject), [.passage(SpecMapMac.passage)])
            XCTAssertEqual(reader.requests.map(\.confirmed), [false])
            await reader.mac.release()
        }
        try await both({ try SpecMapMac() }) { reader in
            try await reader.seeTheSpecs()
            reader.open(SpecMapMac.atOnce)
            reader.mac.hold()
            try reader.ask(on: SpecMapMac.atOnce, "Also cover a refund cancelled halfway")
            try await reader.backToTheCard()
            XCTAssertEqual(reader.requests.map(\.subject), [.node(SpecMapMac.atOnce)])
            XCTAssertEqual(about(reader), ["billing › Partial refunds › Two refunds at the same time"])
            XCTAssertEqual(reader.requests.map(\.confirmed), [false])
            await reader.mac.release()
        }
    }

    // spec: spec-map-apps/change-requests/map-not-read
    func testACardWhoseMapCannotBeReadOffersWhatTheDaemonPutOnIt() async throws {
        for (app, ending) in [(SpecMapReader.App.iPhone, ""), (.mac, " · s los envía")] {
            let mac = try SpecMapMac(spanish: true, requests: Array(SpecMapMac.three.prefix(2))), connection = ConnectionStub()
            mac.hideMap(true)
            let reader = try await SpecMapReader.open(app, mac, connection: connection)
            XCTAssertEqual(reader.specs?.isRead, false)
            XCTAssertEqual(reader.specs?.line, "2 cambios pedidos sin enviar" + ending)
            XCTAssertEqual(reader.specs?.canRequest, true, "a change is offered on the passages")

            reader.send(.sendTapped)
            XCTAssertEqual(reader.specs?.question?.title, "¿Enviar los 2 cambios pedidos al agente?")
            await reader.send(.sendCancelled).finished()
            XCTAssertEqual(mac.sent, [])

            await (try reader.ask(onPassage: SpecMapMac.passage, "Split this point in two")).finished()
            XCTAssertEqual(mac.verbs, ["ask"])
            XCTAssertEqual(reader.specs?.line, "3 cambios pedidos sin enviar" + ending, "the card says it")
            XCTAssertEqual(reader.specs?.requests.isSettled, true, "nothing is held back for a map that does not come")

            mac.hideMap(false)
            connection.set(.unreachable(.macNotAnswering))
            connection.set(.connected(.irohRelay))
            await reader.wait(for: "the map") { reader.specs?.isRead == true }
            XCTAssertEqual(reader.requests.count, 3)
        }
    }

    func testSendingFromACardWhoseMapCannotBeReadSendsOnce() async throws {
        for app in SpecMapReader.App.allCases {
            let mac = try SpecMapMac(requests: SpecMapMac.three)
            mac.hideMap(true)
            let reader = try await SpecMapReader.open(app, mac)
            reader.send(.sendTapped)
            await reader.send(.sendConfirmed).finished()
            XCTAssertEqual(mac.verbs, ["send"])
            await reader.wait(for: "the card without requests") { reader.specs == nil }
        }
    }

    // spec: spec-map-apps/change-requests/bar-counts
    func testTheBarCountsTheRequestsOfTheWholeCardWhereverTheReaderIs() async throws {
        try await both({ try SpecMapMac(requests: SpecMapMac.three) }) { reader in
            XCTAssertEqual(reader.requests.count, 3)
            try await reader.seeTheSpecs()
            XCTAssertEqual(reader.requests.count, 3)
            reader.open("spec:billing/refunds")
            XCTAssertEqual(reader.requests.count, 3)
        }
        try await both({ try SpecMapMac() }) { XCTAssertEqual($0.requests, []) }
    }

    // spec: spec-map-apps/change-requests/review-list
    func testTheListSaysWhatEachRequestIsAboutAndChangesAtOnce() async throws {
        try await both({ try SpecMapMac(requests: SpecMapMac.three) }) { reader in
            reader.send(.listTapped)
            XCTAssertEqual(reader.specs?.listShown, true)
            XCTAssertEqual(Set(about(reader)), ["billing › Partial refunds", "Decisions › A refund never exceeds what is left", SpecMapMac.passage])
            let passage = try XCTUnwrap(reader.requests.first { $0.text == "Split this point in two" })
            XCTAssertEqual(passage.subject, .passage(SpecMapMac.passage))
            let spec = try XCTUnwrap(reader.requests.first { $0.text == "Say who can ask for one" })

            reader.mac.hold()
            reader.send(.editTapped(spec))
            let edit = reader.write("Say who cannot")
            let remove = reader.send(.removeTapped(passage))
            XCTAssertEqual(Set(reader.requests.map(\.text)), ["Say who cannot", "Name the fees too"], "before the daemon answers")
            await reader.mac.release()
            await edit.finished()
            await remove.finished()
            XCTAssertEqual(reader.mac.requests.map(\.text), ["Say who cannot", "Name the fees too"])
            XCTAssertEqual(Set(reader.requests.map(\.text)), ["Say who cannot", "Name the fees too"])
            XCTAssertTrue(reader.requests.allSatisfy(\.confirmed))
        }
    }

    // spec: spec-map-apps/change-requests/element-gone
    func testARequestWhoseElementIsGoneStaysInTheList() async throws {
        let request = SpecMapMac.Request(id: "c1", element: SpecMapMac.atOnce, title: "Two refunds at the same time", text: "Cover this one again")
        for act in ["edit", "remove", "send"] {
            try await both({ try SpecMapMac(requests: [request]) }) { reader in
                reader.mac.drop(SpecMapMac.atOnce)
                try await reader.receive()
                XCTAssertEqual(reader.requests.map(\.subject), [.gone("Two refunds at the same time")])
                XCTAssertEqual(about(reader), ["Two refunds at the same time"])
                switch act {
                case "edit":
                    reader.send(.editTapped(reader.requests[0]))
                    await reader.write("Cover it").finished()
                    XCTAssertEqual(reader.mac.requests.map(\.text), ["Cover it"])
                case "remove":
                    await reader.send(.removeTapped(reader.requests[0])).finished()
                    XCTAssertEqual(reader.mac.requests, [])
                default:
                    reader.send(.sendTapped)
                    await reader.send(.sendConfirmed).finished()
                    XCTAssertEqual(reader.mac.verbs, ["send"])
                }
            }
        }
    }

    // spec: spec-map-apps/change-requests/send-asks-first
    func testSendingAsksFirstInTheWordsOfTheDaemon() async throws {
        try await both({ try SpecMapMac(spanish: true, requests: SpecMapMac.three) }) { reader in
            reader.send(.listTapped)
            reader.send(.sendTapped)
            XCTAssertEqual(reader.specs?.question?.title, "¿Enviar los 3 cambios pedidos al agente?")
            await reader.send(.sendCancelled).finished()
            XCTAssertNil(reader.specs?.question)
            XCTAssertEqual(reader.mac.sent, [])
            XCTAssertEqual(reader.requests.count, 3)

            reader.mac.hold()
            reader.send(.sendTapped)
            let sending = reader.send(.sendConfirmed)
            XCTAssertEqual(reader.requests, [], "the bar goes away before the daemon answers")
            await reader.mac.release()
            await sending.finished()
            XCTAssertEqual(reader.mac.verbs, ["send"], "all in one action")
        }
    }

    // spec: spec-map-apps/change-requests/taking-as-good-asks-first
    func testTakingACardAsGoodWithRequestsUnsentAsksFirst() async throws {
        let cards: [(SpecMapMac.View, SpecMapMac.Taking, String, [String], [String])] = [
            (.plan, .approve, "Aprobar", ["Enviarlos en vez de aprobar", "Aprobar y descartarlos"], ["send", "drop"]),
            (.delivery, .done, "Dar por hecha", ["Enviarlos en vez de darla por hecha", "Darla por hecha y descartarlos"], ["send", "drop"]),
            (.delivery, .merge, "Squash and merge", ["Enviarlos en vez de hacer merge", "Hacer merge y descartarlos"], ["send", "drop_squash"]),
        ]
        for (view, taking, button, choices, options) in cards {
            for (choice, option) in zip(choices, options) {
                try await both({ try SpecMapMac(view, spanish: true, taking: taking, requests: SpecMapMac.three) }) { reader in
                    await (try reader.press(button)).finished()
                    XCTAssertEqual(reader.menu?.title, "Tienes 3 cambios pedidos sin enviar")
                    XCTAssertEqual(reader.menu?.choices, choices)
                    XCTAssertEqual(reader.mac.sent, [], "nothing is sent yet")
                    reader.closeMenu()
                    XCTAssertNil(reader.menu)
                    XCTAssertEqual(reader.mac.sent, [], "closing it sends nothing")

                    let id = reader.buttons.first?.id
                    try reader.press(button)
                    try reader.choose(choice)
                    await reader.wait(for: "the choice at the Mac") { !reader.mac.sent.isEmpty }
                    XCTAssertEqual(reader.mac.sent.map(\.actionId), [id])
                    XCTAssertEqual(reader.mac.sent.map(\.optionId), [option])
                }
            }
        }
    }

    // spec: spec-map-apps/change-requests/unconfirmed-request-goes-first
    func testSendingWaitsForTheRequestTheDaemonHasNotAnswered() async throws {
        try await both({ try SpecMapMac(requests: [SpecMapMac.three[0]]) }) { reader in
            reader.mac.hold()
            let asked = try reader.ask(on: SpecMapMac.decision, "Name the fees too")
            await reader.wait(for: "the request at the Mac") { reader.mac.verbs == ["ask"] }
            reader.send(.sendTapped)
            XCTAssertEqual(reader.specs?.question?.title, "Send the 2 requested changes to the agent?")
            let sending = reader.send(.sendConfirmed)
            await sending.finished()
            XCTAssertEqual(reader.mac.verbs, ["ask"], "nothing passes it")

            await reader.mac.release()
            await asked.finished()
            await reader.wait(for: "the changes at the Mac") { reader.mac.verbs.count == 2 }
            XCTAssertEqual(reader.mac.verbs, ["ask", "send"])
        }
    }

    // spec: spec-map-apps/change-requests/unconfirmed-request-goes-first
    func testApprovingWaitsForTheRequestAndThenAsksAboutIt() async throws {
        try await both({ try SpecMapMac() }) { reader in
            reader.mac.hold()
            let asked = try reader.ask(on: SpecMapMac.decision, "Name the fees too")
            await reader.wait(for: "the request at the Mac") { reader.mac.verbs == ["ask"] }
            await (try reader.press("Approve")).finished()
            XCTAssertNil(reader.menu)
            XCTAssertEqual(reader.mac.verbs, ["ask"], "nothing is approved")

            await reader.mac.release()
            await asked.finished()
            XCTAssertEqual(reader.menu?.title, "You have 1 requested change not sent")
            XCTAssertEqual(reader.mac.verbs, ["ask"])
        }
    }

    // spec: spec-map-apps/change-requests/kept-by-alondra
    func testTheOtherAppShowsTheSameRequests() async throws {
        let mac = try SpecMapMac()
        let phone = try await SpecMapReader.open(.iPhone, mac)
        await (try phone.ask(on: SpecMapMac.atOnce, "Also cover a refund cancelled halfway")).finished()
        await (try phone.ask(onPassage: SpecMapMac.passage, "Split this point in two")).finished()

        let desk = try await SpecMapReader.open(.mac, mac)
        XCTAssertEqual(desk.requests, phone.requests)
        XCTAssertEqual(Set(desk.requests.map(\.text)), ["Also cover a refund cancelled halfway", "Split this point in two"])
        XCTAssertTrue(desk.requests.allSatisfy(\.confirmed))
    }

    // spec: spec-map-apps/change-requests/refused-request-stays
    func testARefusedRequestComesBackWithItsWordsAndTheReason() async throws {
        for message in ["At most 100 requested changes wait at once: send them first", "Changes are asked for while the plan or the delivery waits for you"] {
            try await both({ try SpecMapMac(requests: [SpecMapMac.three[0]]) }) { reader in
                reader.mac.refuse(message)
                await (try reader.ask(on: SpecMapMac.atOnce, "Also cover a refund cancelled halfway")).finished()
                XCTAssertEqual(reader.requests.map(\.text), ["Say who can ask for one"], "what the daemon holds")
                XCTAssertEqual(reader.specs?.draft?.refusal, message)
                XCTAssertEqual(reader.specs?.draft?.text, "Also cover a refund cancelled halfway")
                XCTAssertEqual(reader.specs?.draft?.about, "billing › Partial refunds › Two refunds at the same time")

                reader.mac.refuse(nil)
                await reader.write("Cover it").finished()
                XCTAssertEqual(reader.mac.requests.map(\.text), ["Say who can ask for one", "Cover it"], "corrected, it goes")
            }
        }
    }

    // spec: spec-map-apps/change-requests/refused-request-stays
    func testARefusedEditGoesBackToWhatTheDaemonHolds() async throws {
        try await both({ try SpecMapMac(requests: SpecMapMac.three) }) { reader in
            reader.mac.refuse("A requested change holds at most 4,000 characters")
            reader.send(.editTapped(try XCTUnwrap(reader.requests.first { $0.id == "c1" })))
            await reader.write("Far too long").finished()
            XCTAssertEqual(reader.requests.first { $0.id == "c1" }?.text, "Say who can ask for one")
            XCTAssertEqual(reader.specs?.draft?.refusal, "A requested change holds at most 4,000 characters")
            XCTAssertEqual(reader.specs?.draft?.text, "Far too long")
        }
    }

    // spec: spec-map-apps/change-requests/answered-card
    func testAnAnsweredCardTakesNoRequests() async throws {
        try await both({ let mac = try SpecMapMac(); mac.close(); return mac }) { reader in
            XCTAssertNil(reader.specs, "neither a bar nor a passage of the card offers anything")
            try await reader.seeTheSpecs()
            XCTAssertEqual(reader.requests, [])
            XCTAssertEqual(reader.specs?.canRequest, false)
            XCTAssertEqual(reader.specs?.map.nodes.flatMap(\.actions), [])
        }
    }

    func testARequestTheMacDoesNotConfirmIsSaidSoWhileItIsStillDelivered() async throws {
        let connection = ConnectionStub(), clock = TestClock<Duration>(), mac = try SpecMapMac()
        let reader = try await SpecMapReader.open(.iPhone, mac, connection: connection, clock: clock)
        mac.hold()
        try reader.ask(on: SpecMapMac.atOnce, "Also cover a refund cancelled halfway")
        await reader.wait(for: "the request at the Mac") { mac.verbs == ["ask"] }
        connection.set(.unreachable(.macNotAnswering))
        await clock.advance(by: ConnectionMachine.noticeAfter)
        await reader.wait(for: "the notice") { reader.specs?.overdue.isEmpty == false }
        XCTAssertEqual(reader.requests.count, 1)
        await mac.release()
        await reader.wait(for: "the answer") { reader.requests.first?.confirmed == true }
        XCTAssertEqual(reader.specs?.overdue, [])
    }
}
