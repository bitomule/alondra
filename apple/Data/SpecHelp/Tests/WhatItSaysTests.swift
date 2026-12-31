import Testing
@testable import AlondraSpecHelp

private let feature = "specs/billing/billing.feature"
private let machine = "specs/billing/billing.toml"
private let decision = "specs/billing/adr/hold-payments.md"

private let billing = [
    SpecFile(path: feature, text: """
        Feature: Billing

          @unit @id:part @decision:hold-payments
          Scenario: Part of an order
            When part of it is refunded
            Then the buyer gets that part

        """),
    SpecFile(path: machine, text: """
        [machine.Order]
        verify = ["unit"]
        states = ["placed*", "refunded!"]
        transitions = [{ event = "refund", from = "placed", to = "refunded" }]

        """),
    SpecFile(path: decision, text: "---\ntitle: Hold the payment\n---\nThe shop holds it.\n"),
    SpecFile(path: "specs/probata.toml", text: "[runner.unit]\npath = \"tools/unit\"\n"),
]

struct Break: CustomTestStringConvertible, Sendable {
    let path: String
    let old: String
    let new: String
    let line: Int
    let element: String?

    var testDescription: String { element ?? "no element" }
}

extension SpecHelpTests {
    // spec: spec-help/what-it-says/the-apps-find-the-problems-the-terminal-finds
    @Test(arguments: [SpecLanguage.english, .spanish])
    func theAppsFindTheProblemsTheTerminalFinds(language: SpecLanguage) throws {
        let (projects, said) = try SharedProjects.read()

        #expect(projects.broken.count == said[language].problems.count)
        for (broken, expected) in zip(projects.broken, said[language].problems) {
            #expect(try CheckedSpecs(projects.project.with(broken.path, broken.text), language: language).problems == expected)
        }
    }

    // spec: spec-help/what-it-says/a-problem-says-the-element-it-belongs-to
    @Test(arguments: [
        Break(path: feature, old: "    Then the buyer gets that part\n", new: "", line: 4, element: "billing/part"),
        Break(path: machine, old: "to = \"refunded\"", new: "to = \"lost\"", line: 4, element: "billing/Order"),
        Break(path: decision, old: "title: Hold the payment", new: "title: Hold the payment\nsupersedes: nobody", line: 3, element: "billing/hold-payments"),
        Break(path: feature, old: "Feature: Billing", new: "Billing", line: 3, element: nil),
    ])
    func aProblemSaysTheElementItBelongsTo(broken: Break) throws {
        #expect(try CheckedSpecs(billing, language: .english).problems.isEmpty)

        let problems = try CheckedSpecs(billing.replacing(broken.old, with: broken.new, in: broken.path), language: .english).problems
        let found = try #require(problems.first { $0.path == broken.path })

        #expect(found.line == broken.line)
        #expect(found.element == broken.element)
    }

    // spec: spec-help/what-it-says/the-apps-offer-what-the-terminal-offers
    @Test(arguments: [SpecLanguage.english, .spanish])
    func theAppsOfferWhatTheTerminalOffers(language: SpecLanguage) async throws {
        let (projects, said) = try SharedProjects.read()
        let help = await SpecHelp.checked(projects.project, language)

        #expect(projects.cursors.count == said[language].offers.count)
        for (cursor, expected) in zip(projects.cursors, said[language].offers) {
            #expect(try await help.offers(at: SpecCursor(cursor)) == expected)
        }
        for (typed, offered) in [("  @▮\n", "decision:"), ("@decision:▮", "hold-payments"), ("payment [[▮", "refunds")] {
            let cursor = try #require(projects.cursors.first { $0.text.contains(typed) })
            #expect(try await help.offers(at: SpecCursor(cursor)).map(\.label).contains(offered))
        }
        await help.close()
    }

    // spec: spec-help/what-it-says/a-name-is-explained-and-leads-to-where-it-is-declared
    @Test(arguments: [(SpecLanguage.english, "accepted"), (.spanish, "aceptada")])
    func aNameIsExplainedAndLeadsToWhereItIsDeclared(language: SpecLanguage, status: String) async throws {
        let (projects, said) = try SharedProjects.read()
        let help = await SpecHelp.checked(projects.project, language)

        #expect(projects.cursors.count == said[language].names.count)
        for (cursor, expected) in zip(projects.cursors, said[language].names) {
            #expect(try await help.name(at: SpecCursor(cursor)) == expected)
        }
        let cursor = try #require(projects.cursors.first { $0.text.contains("@decision:hold-▮payments") })
        let name = try #require(try await help.name(at: SpecCursor(cursor)))
        let explanation = try #require(name.explanation)
        #expect(explanation.contains("Hold the payment") && explanation.contains(status))
        #expect(name.declared == SpecPlace(path: decision, line: 1))
        await help.close()
    }

    // spec: spec-help/what-it-says/accents-and-emoji-before-the-cursor-move-nothing
    @Test(arguments: ["When el camión pagó [[▮", "When 👩‍👩‍👧 pays 🇪🇸 [[▮"])
    func accentsAndEmojiBeforeTheCursorMoveNothing(step: String) async throws {
        let help = await SpecHelp.checked(billing)
        func offered(after step: String) async throws -> [SpecOffer] {
            let text = try #require(billing.replacing("When part of it is refunded", with: step, in: feature).first).text
            return try await help.offers(at: SpecCursor(SpecFile(path: feature, text: text)))
        }

        let plain = try await offered(after: "When a payment [[▮")
        #expect(!plain.isEmpty)
        #expect(try await offered(after: step) == plain)
        await help.close()
    }

    // spec: spec-help/what-it-says/the-help-says-which-probata-it-carries
    @Test func theHelpSaysWhichProbataItCarries() throws {
        #expect(try SpecHelp.probataVersion() == SharedProjects.read().said.probata)
    }

    // spec: spec-help/what-it-says/the-apps-offer-what-the-terminal-offers
    @Test func aFileThatCannotBeReadForAMomentIsStillHelped() async throws {
        let help = await SpecHelp.checked(billing)
        let marked = try billing.replacing("When part of it is refunded", with: "When [[▮", in: feature)
        let cursor = try SpecCursor(marked[0])
        let offers = try await help.offers(at: cursor)
        #expect(!offers.isEmpty)

        await help.check(try billing.replacing("Feature: Billing", with: "Billing", in: feature), onScreen: feature)
        guard case .checked(let problems) = await help.results.first(where: { _ in true }) else { return #expect(Bool(false), "the check failed") }

        #expect(!problems.isEmpty)
        #expect(try await help.offers(at: cursor) == offers)
        await help.close()
    }
}
