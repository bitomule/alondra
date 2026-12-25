// implements: spec-map-apps
import AlondraContract
import ComposableArchitecture
import Foundation

/// A screen pushed on top of a tab, whatever the tab. Each case is one feature with its own
/// reducer; `legacy` is the generic renderer that screens use until they are rebuilt, and it
/// goes when the last screen has moved.
@Reducer(state: .equatable)
public enum DetailRoute {
    case legacy(ViewsScreenFeature)
    case taskDetail(TaskDetailFeature)
    case schedules(SchedulesFeature)
    case scheduleEditor(ScheduleEditorFeature)
    case cardDetail(CardDetailFeature)
    case prReview(PRReviewFeature)
    case specNode(SpecNodeFeature)
}

public extension DetailRoute {
    /// The screen a server link opens. A key outside this table opens nothing, so a view the app
    /// does not know shows up as a failing test instead of an unexplained generic screen.
    enum Kind: Equatable, Sendable, CaseIterable {
        case card, document, pullRequest, taskSpecs, deliverySpec, task, schedules, schedule, tasksPage, modelProfile, taskSelection

        public init?(key: ViewKey) {
            let raw = key.rawValue
            switch raw {
            case "schedules": self = .schedules
            case _ where raw.hasPrefix("card:"): self = .card
            case _ where raw.hasPrefix("document:"): self = .document
            case _ where raw.hasPrefix("pull_request:"): self = .pullRequest
            case _ where raw.hasPrefix("task_specs:"): self = .taskSpecs
            case _ where raw.hasPrefix("delivery_spec:"): self = .deliverySpec
            case _ where raw.hasPrefix("task:"): self = .task
            case _ where raw.hasPrefix("schedule:"): self = .schedule
            case _ where raw.hasPrefix("tasks?"): self = .tasksPage
            case _ where raw.hasPrefix("model_profile:"): self = .modelProfile
            case _ where raw.hasPrefix("task_selection:"): self = .taskSelection
            default: return nil
            }
        }
    }
}

public extension DetailRoute.State {
    init?(link: AlondraContract.Link, owner: String) {
        guard case .view(let key) = link else { return nil }
        self.init(key: ViewKey(rawValue: key), owner: owner)
    }

    init?(key: ViewKey, owner: String) {
        switch DetailRoute.Kind(key: key) {
        case .card where key.pullRequestID != nil:
            self = .prReview(PRReviewFeature.State(key: .pullRequest(key.pullRequestID ?? "")))
        case .card, .document: self = .cardDetail(CardDetailFeature.State(key: key))
        case .task: self = .taskDetail(TaskDetailFeature.State(key: key))
        case .schedules: self = .schedules(SchedulesFeature.State())
        case .schedule: self = .scheduleEditor(ScheduleEditorFeature.State(key: key))
        case .pullRequest: self = .prReview(PRReviewFeature.State(key: key))
        case nil: return nil
        default: self = .legacy(ViewsScreenFeature.State(key: key, owner: owner))
        }
    }

    var key: ViewKey {
        switch self {
        case .legacy(let state): state.key
        case .cardDetail(let state): state.screen.key
        case .taskDetail(let state): state.screen.key
        case .schedules(let state): state.screen.key
        case .scheduleEditor(let state): state.screen.key
        case .prReview(let state): state.screen.key
        case .specNode(let state): state.specs.key
        }
    }

    /// The map of specs the screen loads.
    var specs: SpecMapFeature.State? {
        switch self {
        case .legacy(let state): state.specs
        case .cardDetail(let state): state.specs
        default: nil
        }
    }

    /// Whether nodes of its map stand over it.
    internal mutating func cover(_ covered: Bool) {
        guard let specs, specs.isCovered != covered else { return }
        switch self {
        case .legacy(var state): state.specs?.isCovered = covered; self = .legacy(state)
        case .cardDetail(var state): state.specs?.isCovered = covered; self = .cardDetail(state)
        default: break
        }
    }

    var isSpecNode: Bool { if case .specNode = self { true } else { false } }

    /// What a node of the map asks, as the screen that loads the map takes it.
    func action(for specs: SpecMapFeature.Action) -> DetailRoute.Action? {
        switch self {
        case .legacy: .legacy(.specs(specs))
        case .cardDetail: .cardDetail(.specs(specs))
        default: nil
        }
    }
}

public extension DetailRoute.Action {
    /// The node of the map a screen asks to open.
    var openedNode: String? {
        switch self {
        case .legacy(.specs(.delegate(.open(let node)))), .cardDetail(.specs(.delegate(.open(let node)))),
             .specNode(.specs(.nodeOpened(let node))): node
        default: nil
        }
    }

    /// What the screen on top of a stack asks of the app, whichever screen it is.
    var delegate: ScreenDelegate? {
        switch self {
        case .legacy(.action(.delegate(let outcome))): ScreenDelegate(outcome)
        case .cardDetail(.delegate(.open(let key))): .open(key)
        case .cardDetail(.delegate(.handOff(let request))): .handOff(request)
        case .cardDetail(.delegate(.settled(let why))): .completed(why)
        case .cardDetail(.actions(.delegate(let outcome))): ScreenDelegate(outcome)
        case .taskDetail(.delegate(let delegate)),
             .schedules(.delegate(let delegate)),
             .scheduleEditor(.delegate(let delegate)),
             .prReview(.delegate(let delegate)):
            delegate
        default: nil
        }
    }
}

private extension ViewKey {
    /// A pull request's card is keyed by the PR itself (`card:<repo>#12`); it opens the PR review.
    var pullRequestID: String? {
        guard rawValue.hasPrefix("card:") else { return nil }
        let id = String(rawValue.dropFirst("card:".count))
        return id.contains("#") ? id : nil
    }
}
