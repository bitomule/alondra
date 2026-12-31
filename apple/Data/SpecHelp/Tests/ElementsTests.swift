import Testing
@testable import AlondraSpecHelp

private let feature = "specs/billing/billing.feature"
private let shop = [
    SpecFile(path: feature, text: """
        Feature: Billing
          What a shop does with the money of an order.

          @unit @id:refunds
          Rule: Refunds
            A paid order can be refunded.

            Background:
              Given a shop

            @id:part @decision:hold-payments
            Scenario: Part of an order
              It goes back to the «same» card.

              Given a paid order
                | product | price |
                | cup     | 5 €   |
              And its receipt
              When part of it is refunded
              Then the buyer gets that part
              And a receipt is sent

            @id:currency
            Scenario Outline: Each currency
              When an order in <currency> is refunded
              Then the buyer gets <symbol>

              Examples:
                | currency | symbol |
                | euro     | €      |
                | yen      | ¥      |

        """),
    SpecFile(path: "specs/billing/billing.toml", text: """
        [machine.Order]
        verify = ["unit"]
        states = ["placed*", "paid", "refunded!"]
        transitions = [
          { event = "pay", from = "placed", to = "paid" },
          { event = "refund", from = ["placed", "paid"], to = "refunded", guard = "within a month" },
        ]

        """),
    SpecFile(path: "specs/billing/adr/hold-payments.md", text: "---\ntitle: Hold the payment\nsupersedes: pay-at-once\n---\n## Context\n\nThe shop «holds» it.\n"),
    SpecFile(path: "specs/billing/adr/pay-at-once.md", text: "---\ntitle: Pay at once\n---\nThe shop pays.\n"),
    SpecFile(path: "specs/probata.toml", text: "[runner.unit]\npath = \"tools/unit\"\n"),
]

extension SpecHelpTests {
    // spec: spec-help/the-elements-of-a-project/a-project-comes-as-the-elements-an-editor-shows
    @Test func aProjectComesAsTheElementsAnEditorShows() async throws {
        #expect(try CheckedSpecs(shop, language: .english).problems.isEmpty)
        let elements = try await elementsOf(shop)
        typealias Rule = SpecElements.Rule
        typealias Step = SpecElements.Step

        #expect(elements.components == [
            .init(id: "billing", description: "What a shop does with the money of an order.", source: .init(file: feature, line: 1)),
        ])
        #expect(elements.rules == [
            Rule(reference: "billing/refunds", title: "Refunds", description: "A paid order can be refunded.",
                 given: [Step(text: "a shop", table: nil)], line: 5),
            Rule(reference: "billing/refunds/part", parent: "billing/refunds", title: "Part of an order", description: "It goes back to the «same» card.",
                 background: [Step(text: "a shop", table: nil)],
                 given: [Step(text: "a paid order", table: [["product", "price"], ["cup", "5 €"]]), Step(text: "its receipt", table: nil)],
                 when: ["part of it is refunded"], then: ["the buyer gets that part", "a receipt is sent"],
                 provedBy: ["unit"], restsOn: ["billing/hold-payments"], line: 12),
            Rule(reference: "billing/refunds/currency", parent: "billing/refunds", title: "Each currency",
                 background: [Step(text: "a shop", table: nil)],
                 when: ["an order in <currency> is refunded"], then: ["the buyer gets <symbol>"],
                 examples: .init(columns: ["currency", "symbol"], rows: [["euro", "€"], ["yen", "¥"]]), provedBy: ["unit"], line: 24),
        ])
        #expect(elements.machines == [
            .init(reference: "billing/Order", component: "billing", name: "Order", states: [
                .init(name: "placed", isInitial: true, isFinal: false),
                .init(name: "paid", isInitial: false, isFinal: false),
                .init(name: "refunded", isInitial: false, isFinal: true),
            ], source: .init(file: "specs/billing/billing.toml", line: 1)),
        ])
        #expect(elements.events == [
            .init(reference: "billing/Order/pay", component: "billing", machine: "Order", name: "pay",
                  transitions: [.init(from: ["placed"], to: "paid", guardLabel: nil)]),
            .init(reference: "billing/Order/refund", component: "billing", machine: "Order", name: "refund",
                  transitions: [.init(from: ["placed", "paid"], to: "refunded", guardLabel: "within a month")]),
        ])
        #expect(elements.decisions == [
            .init(reference: "billing/hold-payments", component: "billing", title: "Hold the payment", status: "accepted",
                  body: "\n## Context\n\nThe shop «holds» it.\n", supersedes: "billing/pay-at-once", supersededBy: nil,
                  source: .init(file: "specs/billing/adr/hold-payments.md", line: 1)),
            .init(reference: "billing/pay-at-once", component: "billing", title: "Pay at once", status: "superseded",
                  body: "\nThe shop pays.\n", supersedes: nil, supersededBy: "billing/hold-payments",
                  source: .init(file: "specs/billing/adr/pay-at-once.md", line: 1)),
        ])
    }

    // spec: spec-help/the-elements-of-a-project/a-file-that-cannot-be-read-leaves-the-others-whole
    @Test func aFileThatCannotBeReadLeavesTheOthersWhole() async throws {
        func component(_ name: String) -> SpecFile {
            SpecFile(path: "specs/\(name)/\(name).feature", text: "Feature: \(name)\n\n  @unit @id:one\n  Scenario: One\n    When a\n    Then b\n")
        }
        let whole = [component("billing"), component("orders"), component("stock"), shop[4]]
        let unreadable = whole[1].path
        let before = try await elementsOf(whole)
        let help = SpecHelp(language: .english)
        await help.check(whole.with(unreadable, "orders\n"), onScreen: unreadable)
        guard case .checked(let problems) = await help.results.first(where: { _ in true }) else { return #expect(Bool(false), "the check failed") }
        let elements = try #require(try await help.elements())

        #expect(elements.components.map(\.id) == ["billing", "stock"])
        #expect(elements.components == before.components.filter { $0.id != "orders" })
        #expect(elements.rules == before.rules.filter { $0.component != "orders" })
        #expect(elements.rules.count == 2)
        #expect(problems.map(\.path) == [unreadable])
        await help.close()
    }
}

private func elementsOf(_ files: [SpecFile]) async throws -> SpecElements {
    let help = await SpecHelp.checked(files)
    let elements = try #require(try await help.elements())
    await help.close()
    return elements
}

private extension SpecElements.Rule {
    init(
        reference: String, parent: String? = nil, title: String, description: String? = nil,
        background: [SpecElements.Step] = [], given: [SpecElements.Step] = [], when: [String] = [], then: [String] = [],
        examples: SpecElements.Examples? = nil, provedBy: [String] = [], restsOn: [String] = [], line: Int
    ) {
        self.init(
            reference: reference, component: "billing", parent: parent, title: title, description: description, background: background,
            given: given, when: when, then: then, examples: examples, provedBy: provedBy, restsOn: restsOn, source: .init(file: feature, line: line))
    }
}
