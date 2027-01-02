// implements: delivery-card
import AlondraContract
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The specs of a plan as the daemon words them for a client, with made-up orders and refunds: the
/// plan, a change to approved specs, a delivery with what the validator found, and the states a
/// screen of specs can be in.
enum SpecSheetFixtures {
    static let imageName = String(repeating: "1a", count: 32) + ".png"
    static let imageURL = "/files?path=files/images/\(imageName)"
    static let diagram = "flowchart LR\n  Ask[Customer asks for a refund] --> Check{Anything left?}\n  Check -->|yes| Pay[Refund the amount]\n  Check -->|no| Refuse[Refuse it]"

    static var picture: SheetPicture { SheetPicture(url: imageURL, width: 1170, height: 2532, bytes: 184_320) }

    /// A phone screen drawn in code, so no capture of a real app is needed.
    static var mockupPNG: Data {
        let width = 390, height = 844
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        func fill(_ red: CGFloat, _ green: CGFloat, _ blue: CGFloat, _ rect: CGRect, radius: CGFloat = 0) {
            context.setFillColor(CGColor(red: red, green: green, blue: blue, alpha: 1))
            context.addPath(CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil))
            context.fillPath()
        }
        fill(0.96, 0.94, 0.9, CGRect(x: 0, y: 0, width: width, height: height))
        fill(0.85, 0.4, 0.12, CGRect(x: 24, y: height - 150, width: width - 48, height: 80), radius: 18)
        for row in 0..<4 {
            fill(1, 1, 1, CGRect(x: 24, y: height - 280 - row * 110, width: width - 48, height: 92), radius: 16)
            fill(0.8, 0.78, 0.74, CGRect(x: 44, y: height - 230 - row * 110, width: 160, height: 12), radius: 6)
            fill(0.9, 0.88, 0.85, CGRect(x: 44, y: height - 256 - row * 110, width: 240, height: 10), radius: 5)
        }
        fill(0.25, 0.49, 0.31, CGRect(x: 24, y: 40, width: width - 48, height: 56), radius: 28)
        let data = NSMutableData()
        let destination = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(destination, context.makeImage()!, nil)
        CGImageDestinationFinalize(destination)
        return data as Data
    }

    private static func mark(_ change: SheetChange) -> SheetMark {
        switch change {
        case .new: SheetMark(change: .new, label: "new")
        case .changed: SheetMark(change: .changed, label: "changed")
        case .removed: SheetMark(change: .removed, label: "removed")
        case .unchanged: SheetMark(change: .unchanged, label: "unchanged")
        }
    }

    private static func lanes(given: [SheetStep], when: [SheetStep], then: [SheetStep]) -> [SheetLane] {
        [SheetLane(kind: .given, label: "Given", steps: given), SheetLane(kind: .when, label: "When", steps: when),
         SheetLane(kind: .then, label: "Then", steps: then)]
    }

    private static func diagramPart(change: SheetChange? = .new) -> SheetPart {
        let title = "Diagram “Refund flow”"
        return SheetPart(id: "refund-flow.mmd", kind: .diagram, name: "refund-flow.mmd", title: title,
                         alt: "Diagram “Refund flow” of the spec “Partial refunds”",
                         mark: change.map { mark($0) }, code: diagram,
                         anchor: SheetAnchor(id: "billing.partial#refund-flow.mmd", quote: "Diagram refund-flow.mmd"),
                         edit: .view(key: "task_specs:t-1:part:diagram:s1:d1"))
    }

    private static func mockupPart(scenario: String? = nil, change: SheetChange? = .new) -> SheetPart {
        let of = scenario ?? "Partial refunds"
        return SheetPart(id: "refund-sheet.png", kind: .mockup, name: "refund-sheet.png", title: "Mockup “Refund sheet”",
                         alt: "Mockup “Refund sheet” of the scenario “\(of)”",
                         mark: change.map { mark($0) }, picture: picture,
                         anchor: SheetAnchor(id: "billing.partial#refund-sheet.png", quote: "Mockup refund-sheet.png"),
                         edit: .view(key: "task_specs:t-1:part:mockup:c1:m1"))
    }

    private static func partOfAnOrder(change: SheetChange, result: SheetResult? = nil, collapsed: Bool = false) -> SheetScenario {
        SheetScenario(
            id: "billing.partial/part", title: "Part of an order", kind: "test", mark: mark(change), collapsed: collapsed,
            lanes: lanes(given: [SheetStep(text: "a paid order of 30 EUR")], when: [SheetStep(text: "10 EUR are refunded")],
                         then: [SheetStep(text: "the customer receives 10 EUR"), SheetStep(text: "and 20 EUR are left to refund")]),
            result: result, anchor: SheetAnchor(id: "billing.partial/part", quote: "billing.partial/part · Part of an order"),
            edit: .view(key: "task_specs:t-1:scenario:c1"))
    }

    private static func twoAtOnce(change: SheetChange, result: SheetResult? = nil) -> SheetScenario {
        SheetScenario(
            id: "billing.partial/together", title: "Two refunds at the same time", kind: "judgment on captures", mark: mark(change),
            lanes: lanes(given: [SheetStep(text: "a paid order of 30 EUR"), SheetStep(text: "two agents open its refund sheet")],
                         when: [SheetStep(text: "both ask to refund these amounts", table: [["agent", "amount"], ["ana", "20 EUR"], ["luis", "20 EUR"]])],
                         then: [SheetStep(text: "only the first succeeds"), SheetStep(text: "the second sees a refusal with this text", doc: "Only 10 EUR are left to refund.")]),
            parts: [mockupPart(scenario: "Two refunds at the same time")], result: result,
            anchor: SheetAnchor(id: "billing.partial/together", quote: "billing.partial/together · Two refunds at the same time"),
            edit: .view(key: "task_specs:t-1:scenario:c2"),
            add: [SheetReference(title: "Add a diagram", link: .view(key: "task_specs:t-1:part:diagram:c2:new")),
                  SheetReference(title: "Add a mockup", link: .view(key: "task_specs:t-1:part:mockup:c2:new"))])
    }

    private static func outline() -> SheetScenario {
        SheetScenario(
            id: "billing.partial/amounts", title: "Amounts that cannot be refunded", kind: "test", mark: mark(.new),
            lanes: lanes(given: [SheetStep(text: "a paid order of 30 EUR")], when: [SheetStep(text: "<amount> are refunded")], then: [SheetStep(text: "the refund is refused")]),
            examples: SheetTable(label: "Examples", rows: [["amount", "reason"], ["0 EUR", "nothing to refund"], ["31 EUR", "more than the order"]]),
            anchor: SheetAnchor(id: "billing.partial/amounts", quote: "billing.partial/amounts"), edit: .view(key: "task_specs:t-1:scenario:c3"))
    }

    private static func quiet(count: Int) -> SheetUnchanged {
        let scenarios = (1...count).map { index in
            SheetScenario(id: "billing.partial/old-\(index)", title: "Existing refund rule \(index)", kind: "test", mark: mark(.unchanged), collapsed: true,
                          lanes: lanes(given: [SheetStep(text: "an order")], when: [SheetStep(text: "it is refunded")], then: [SheetStep(text: "the rule \(index) holds")]))
        }
        return SheetUnchanged(label: "\(count) unchanged scenarios", scenarios: scenarios)
    }

    private static func decisions() -> SheetReferences {
        SheetReferences(label: "Relies on:", items: [
            SheetReference(title: "A refund never exceeds what is left", link: .view(key: "task_specs:t-1:decision:d1"))])
    }

    /// The plan: a new spec with a diagram, a mockup and two scenarios, as the user reads it before approving.
    static func plan() -> SpecSheet {
        return SpecSheet(
            id: "s1", spec: "billing.partial", title: "Partial refunds", mark: mark(.new),
            explanation: "A customer gets back any amount up to what is left of the order.", decisions: decisions(),
            parts: [diagramPart(), mockupPart()],
            scenarios: [partOfAnOrder(change: .new), twoAtOnce(change: .new), outline()],
            anchor: SheetAnchor(id: "billing.partial", quote: "billing.partial · Partial refunds"), edit: .view(key: "task_specs:t-1:spec:s1"),
            add: [SheetReference(title: "Add a scenario", link: .view(key: "task_specs:t-1:scenario:new-s1"))])
    }

    /// A change to approved specs: one scenario changed, one added and the rest as they were.
    static func amendment() -> SpecSheet {
        return SpecSheet(
            id: "s1", spec: "billing.partial", title: "Partial refunds", mark: mark(.changed),
            explanation: "A customer gets back any amount up to what is left of the order.",
            parts: [diagramPart(change: .changed)],
            background: SheetBackground(label: "Background", lanes: [SheetLane(kind: .given, label: "Given", steps: [SheetStep(text: "the store is open")])]),
            scenarios: [partOfAnOrder(change: .changed), outline()], unchanged: quiet(count: 12),
            anchor: SheetAnchor(id: "billing.partial", quote: "billing.partial · Partial refunds"))
    }

    private static func line(_ icon: Icon, _ tone: Tone, _ text: String, detail: String? = nil) -> SheetLine { SheetLine(icon: icon, tone: tone, text: text, detail: detail) }

    /// A delivery: what the validator found for each scenario, with the captures its judgment rests on.
    static func delivery(evidenceAvailable: Bool = true) -> SpecSheet {
        let tested = SheetResult(
            state: line(.check, .success, "Validated"),
            checks: [line(.check, .success, "It passes: valid"), line(.check, .success, "Its test checks it: valid")],
            tests: [line(.check, .success, "crates/billing/tests/refunds.rs:42", detail: "suite billing: 18 passed")])
        let capture = SheetPart(
            id: "evidence-1", kind: .mockup, name: "refund-sheet.png", title: "Capture “refund-sheet.png”",
            alt: "Capture “refund-sheet.png” the validator judged",
            picture: evidenceAvailable ? picture : nil,
            unavailable: evidenceAvailable ? nil : "Evidence not available: this capture was not committed")
        let judged = SheetResult(
            state: line(.check, .warning, "Judged: needs another look"),
            verdicts: [SheetVerdict(
                line: line(.warning, .warning, "Judgment: the sheet shows what is left, but not after a second refund"),
                reasoning: "The first capture shows 20 EUR left. No capture shows the sheet after the second refund.",
                nearestLabel: "Closest to an error the test still accepts",
                nearestWrong: "The sheet keeps showing 20 EUR after another 10 EUR were refunded.",
                evidence: [capture])])
        return SpecSheet(
            id: "s1", spec: "billing.partial", title: "Partial refunds", mark: mark(.changed),
            explanation: "A customer gets back any amount up to what is left of the order.",
            scenarios: [partOfAnOrder(change: .new, result: tested), twoAtOnce(change: .new, result: judged)],
            unchanged: quiet(count: 12))
    }

    /// A delivery of twenty-six scenarios drawn folded, the three that are not validated first, then the two by judgment.
    static func deliveryFolded() -> SpecSheet {
        let notValidated = line(.warning, .warning, "Not validated")
        let byJudgment = line(.question, .info, "By judgment")
        let validated = line(.check, .success, "Validated")
        let states = [notValidated, notValidated, notValidated, byJudgment, byJudgment] + Array(repeating: validated, count: 21)
        let scenarios = states.enumerated().map { index, state in
            SheetScenario(
                id: "billing.partial/rule-\(index)", title: "Refund rule \(index + 1)",
                kind: state.text == byJudgment.text ? "judgment on captures" : "test", collapsed: true,
                lanes: lanes(given: [SheetStep(text: "a paid order of 30 EUR")], when: [SheetStep(text: "10 EUR are refunded")], then: [SheetStep(text: "the customer receives 10 EUR")]),
                result: SheetResult(state: state))
        }
        return SpecSheet(id: "s1", spec: "billing.partial", title: "Partial refunds",
                         explanation: "A customer gets back any amount up to what is left of the order.", scenarios: scenarios)
    }

    /// A delivery that is being validated right now.
    static func validating() -> SpecSheet {
        let running = SheetResult(state: line(.history, .info, "Validating now"))
        return SpecSheet(id: "s1", spec: "billing.partial", title: "Partial refunds", explanation: "A customer gets back any amount up to what is left of the order.",
                         scenarios: [partOfAnOrder(change: .unchanged, result: running)])
    }

    static func decision() -> DecisionSheet {
        return DecisionSheet(
            id: "d1", decision: "refund-limit", title: "A refund never exceeds what is left", status: "accepted", mark: mark(.new),
            sections: [
                SheetSection(label: "Context", text: "Two agents can open the refund sheet of one order at the same time."),
                SheetSection(label: "Decision", text: "The amount left is read when the refund is made, never when the sheet opens."),
                SheetSection(label: "Consequences", text: "A second refund can be refused after the sheet said it was possible."),
                SheetSection(label: "How it is checked", text: "A scenario refunds twice at once and expects one refusal.")],
            supersedes: SheetReferences(label: "Replaces", items: [SheetReference(title: "Refunds are whole", link: nil)]),
            anchor: SheetAnchor(id: "refund-limit", quote: "refund-limit · A refund never exceeds what is left"), edit: .view(key: "task_specs:t-1:decision:d1"))
    }

    /// A spec with forty scenarios: three the change touches and thirty-seven folded into a line.
    static func forty() -> SpecSheet {
        return SpecSheet(id: "s1", spec: "billing.partial", title: "Partial refunds", mark: mark(.changed),
                         explanation: "A customer gets back any amount up to what is left of the order.",
                         scenarios: [partOfAnOrder(change: .changed), twoAtOnce(change: .changed), outline()], unchanged: quiet(count: 37))
    }

    static func notice(_ text: String, tone: Tone) throws -> Notice {
        try ContractCodec.decode(Notice.self, from: Data(#"{"text":"\#(text)","tone":"\#(tone.rawValue)"}"#.utf8))
    }

    static let steps = "Given a paid order of 30 EUR\nWhen these amounts are refunded\n  | agent | amount |\n  | ana   | 20 EUR |\nThen the second refund is refused\n  \"\"\"\n  Only 10 EUR are left to refund.\n  \"\"\"\nAnd the order keeps 10 EUR\n\nExamples:\n  | amount | reason |\n  | 0 EUR  | nothing to refund |"
}
