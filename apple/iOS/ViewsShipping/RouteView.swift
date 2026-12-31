// implements: iphone-duo
import AlondraContract
import AlondraFeatures
import AlondraiOSUI
import ComposableArchitecture
import SwiftUI

/// The screen of whatever was opened, wherever it shows.
struct RouteView: View {
    let route: StoreOf<DetailRoute>
    var part = CardPart.whole
    let openView: (ViewKey) -> Void

    var body: some View {
        switch route.case {
        case .legacy(let screen): ViewsScreenView(store: screen, openView: openView)
        case .taskDetail(let screen): TaskDetailView(store: screen).savedSince(screen.screen.document?.savedAt)
        case .schedules(let screen): SchedulesView(store: screen)
        case .scheduleEditor(let screen): ScheduleEditorView(store: screen)
        case .prReview(let screen): PRReviewView(store: screen, part: part).savedSince(screen.screen.document?.savedAt)
        case .specNode(let screen): SpecNodeView(store: screen, openView: openView)
        case .cardDetail(let screen): CardDetailView(store: screen, part: part).savedSince(screen.screen.document?.savedAt)
        }
    }
}
