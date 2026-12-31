import Darwin
import Foundation
import IrohLib
import Testing
@testable import AlondraSpecHelp

private let path = "specs/a.feature"

private func version(_ scenario: String) -> [SpecFile] {
    [SpecFile(path: path, text: "Feature: A\n\n  @unit @id:b\n  Scenario: \(scenario)\n    When c\n    Then d\n"),
     SpecFile(path: "specs/probata.toml", text: "[runner.unit]\npath = \"tools/unit\"\n")]
}

private let broken = [SpecFile(path: path, text: "Feature: A\n\n  @id:b\n  Scenario: B\n    When c\n")]
private let atATag = SpecCursor(path: path, text: "Feature: A\n\n  @", at: "Feature: A\n\n  @".endIndex)

/// Checks that wait for the test, and what each was asked to check.
private actor Gate {
    private(set) var checked: [[SpecFile]] = []
    private var isOpen = true
    private var held: [CheckedContinuation<Void, Never>] = []
    private var watchers: [(count: Int, CheckedContinuation<Void, Never>)] = []

    func hold() { isOpen = false }

    func release() {
        isOpen = true
        held.forEach { $0.resume() }
        held = []
    }

    func pass(_ files: [SpecFile]) async {
        checked.append(files)
        watchers.filter { $0.count <= checked.count }.forEach { $0.1.resume() }
        watchers.removeAll { $0.count <= checked.count }
        if !isOpen { await withCheckedContinuation { held.append($0) } }
    }

    func reaches(_ count: Int) async {
        if checked.count < count { await withCheckedContinuation { watchers.append((count, $0)) } }
    }
}

extension SpecHelpTests {
    // spec: spec-help/writing-never-waits/the-screen-goes-on-while-a-check-runs
    @MainActor @Test(.timeLimit(.minutes(1)))
    func theScreenGoesOnWhileACheckRuns() async throws {
        let gate = Gate()
        let help = SpecHelp(language: .english) { files, language throws(SpecHelpFailure) in
            #expect(pthread_main_np() == 0)
            await gate.pass(files)
            return try CheckedSpecs(files, language: language)
        }
        var results = help.results.makeAsyncIterator()
        await help.check(version("B"), onScreen: path)
        #expect(await results.next() == .checked([]))
        await gate.hold()
        await help.check(broken, onScreen: path)
        await gate.reaches(2)

        var done = 0
        for _ in 1...100 {
            await Task { @MainActor in done += 1 }.value
        }
        let offers = try await help.offers(at: atATag)

        #expect(done == 100)
        #expect(offers.map(\.label).contains("unit"))
        await gate.release()
        guard case .checked(let problems) = await results.next() else { return #expect(Bool(false), "the check failed") }
        #expect(!problems.isEmpty)
        await help.close()
    }

    // spec: spec-help/writing-never-waits/many-changes-during-a-check-end-in-one-check-more
    @Test(.timeLimit(.minutes(1)))
    func manyChangesDuringACheckEndInOneCheckMore() async throws {
        let gate = Gate()
        await gate.hold()
        let help = SpecHelp(language: .english) { files, language throws(SpecHelpFailure) in
            await gate.pass(files)
            return try CheckedSpecs(files, language: language)
        }
        await help.check(broken, onScreen: path)
        await gate.reaches(1)
        for change in 1...100 {
            await help.check(version("B \(change)"), onScreen: path)
        }
        await gate.release()

        var received: [SpecHelp.CheckResult] = []
        for await result in help.results {
            received.append(result)
            await help.close()
        }
        #expect(received == [.checked([])])
        #expect(await gate.checked == [broken, version("B 100")])
    }

    // spec: spec-help/writing-never-waits/a-failure-inside-probata-leaves-the-app-running
    @Test(.timeLimit(.minutes(1)))
    func aFailureInsideProbataLeavesTheAppRunning() async throws {
        let help = SpecHelp(language: .english) { files, language throws(SpecHelpFailure) in
            files == broken ? try CheckedSpecs(failing: ()) : try CheckedSpecs(files, language: language)
        }
        var results = help.results.makeAsyncIterator()
        await help.check(broken, onScreen: path)
        #expect(await results.next() == .failed(.probataFailed))

        await help.check(version("B"), onScreen: path)
        #expect(await results.next() == .checked([]))
        await help.close()
    }

    // spec: spec-help/writing-never-waits/a-closed-project-gives-its-memory-back
    @Test(.timeLimit(.minutes(1)))
    func aClosedProjectGivesItsMemoryBack() async throws {
        let help = SpecHelp(language: .english)
        var results = help.results.makeAsyncIterator()
        for change in 1...50 {
            await help.check(version("B \(change)"), onScreen: path)
            #expect(await results.next() == .checked([]))
        }
        #expect(CheckedSpecs.openProjects == 1)

        await help.close()

        #expect(CheckedSpecs.openProjects == 0)
        #expect(await results.next() == nil)
    }

    // spec: spec-help/writing-never-waits/the-help-and-the-connection-to-the-mac-share-one-program
    @Test(.timeLimit(.minutes(1)))
    func theHelpAndTheConnectionAnswerInOneProgram() async throws {
        let mac = try await endpoint()
        let phone = try await endpoint()
        async let received = readOnce(by: mac)

        let connection = try await phone.connect(addr: EndpointAddr(id: mac.id(), relayUrl: nil, addresses: mac.boundSockets()), alpn: protocolName)
        let checked = try CheckedSpecs(broken, language: .english)
        let stream = try await connection.openUni()
        try await stream.writeAll(buf: Data("specs".utf8))
        try await stream.finish()

        #expect(try await received == Data("specs".utf8))
        #expect(!checked.problems.isEmpty)
        try await phone.close()
        try await mac.close()
    }
}

private let protocolName = Data("spec-help-test".utf8)

private func endpoint() async throws -> Endpoint {
    try await Endpoint.bind(options: EndpointOptions(
        preset: presetMinimal(), bindAddr: "127.0.0.1:0", secretKey: SecretKey.generate().toBytes(),
        alpns: [protocolName], relayMode: RelayMode.custom(map: RelayMap.empty())))
}

private func readOnce(by endpoint: Endpoint) async throws -> Data {
    let incoming = try #require(await endpoint.acceptNext())
    let connection = try await incoming.accept().connect()
    return try await connection.acceptUni().readToEnd(sizeLimit: 100)
}
