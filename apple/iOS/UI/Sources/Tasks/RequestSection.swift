// implements: phone-connection/ahead
// implements: iphone-duo
import AlondraContract
import AlondraDesign
import AlondraFeatures
import SwiftUI

/// One request: who and when, its title if the orchestrator named it, and its tasks as cards. A request the
/// orchestrator is still splitting says so once, under what was asked.
struct RequestSection: View {
    let request: TasksBoard.Request
    let openChains: Set<String>
    let open: (AlondraContract.Link) -> Void
    let toggleChain: (String) -> Void
    let perform: (WireAction) -> Void
    /// Inside a block of the active work, which already sets the margins.
    var inBlock = false
    @State private var confirmingWithdraw = false
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if inBlock {
                VStack(alignment: .leading, spacing: 8) {
                    groupHeader
                    TaskLines(lines: request.lines(open: openChains), openChains: openChains, open: open, toggleChain: toggleChain)
                }
                .padding(8)
                .background(Palette.hairline.opacity(0.6), in: .rect(cornerRadius: 26, style: .continuous))
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    if !request.isLoose { header }
                    TaskLines(lines: request.lines(open: openChains), openChains: openChains, open: open, toggleChain: toggleChain)
                }
                .padding(.horizontal, 16)
                .padding(.top, 28)
            }
        }
        .confirmationDialog(
            request.withdraw?.confirm?.title ?? "",
            isPresented: $confirmingWithdraw,
            titleVisibility: .visible
        ) {
            if let withdraw = request.withdraw {
                Button(withdraw.confirm?.button ?? withdraw.label, role: .destructive) { perform(withdraw) }
            }
        } message: {
            Text(verbatim: request.withdraw?.confirm?.message ?? "")
        }
    }

    /// A request with a real title holds its tasks in one container: its title and how many tasks it has, then them.
    private var groupHeader: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 6))
        return layout {
            Text(verbatim: request.title)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.ink)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
                .accessibilityAddTraits(.isHeader)
            Text("\(request.taskCount) tasks")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize()
            if !typeSize.isAccessibilitySize { Spacer(minLength: 4) }
            if let project = request.project {
                Text(verbatim: project)
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Palette.card, in: .capsule)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 8)
        .padding(.top, 4)
        .accessibilityElement(children: .combine)
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 8) {
            VStack(alignment: .leading, spacing: 6) {
                meta
                if !request.isSingleTask, !request.title.isEmpty {
                    Text(verbatim: request.title)
                        .font(.headline)
                        .foregroundStyle(Palette.ink)
                        .lineLimit(3)
                        .multilineTextAlignment(.leading)
                        .accessibilityAddTraits(.isHeader)
                }
                if request.tasks.isEmpty, let state = request.state {
                    HStack(spacing: 6) {
                        Glyph(symbol: "diamond", tint: Palette.slate, size: .tiny, pulse: true)
                        Text(verbatim: state)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Palette.slate)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if request.withdraw != nil {
                Menu {
                    Button("Withdraw Request", systemImage: "xmark.circle", role: .destructive) {
                        confirmingWithdraw = true
                    }
                } label: {
                    Label("More", systemImage: "ellipsis")
                        .labelStyle(.iconOnly)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .frame(minWidth: 32, minHeight: 32)
                        .contentShape(.rect)
                }
            }
        }
        .padding(.horizontal, 4)
    }

    private var meta: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 6))
        return layout {
            if let project = request.project {
                Text(verbatim: project)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Palette.hairline, in: .capsule)
            }
            HStack(spacing: 4) {
                if let touchedAt = request.touchedAt { RelativeTime(date: touchedAt) }
                if request.taskCount > 1 {
                    if request.touchedAt != nil { Text(verbatim: "·") }
                    Text("\(request.taskCount) tasks")
                }
            }
            .font(.caption)
            .foregroundStyle(.tertiary)
        }
        .lineLimit(1)
    }
}

/// One task as a card: its state, its title, and what its node does now or said last.
/// A task that goes after another sits indented under it.
struct TaskCard: View {
    let line: TasksBoard.Line
    let open: (AlondraContract.Link) -> Void

    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.sharesBackground) private var besideDetail

    private var tint: Color { TaskStyle.tint(icon: line.icon, tone: line.tone) }

    var body: some View {
        HStack(alignment: .top, spacing: 6) {
            if line.depth > 0 {
                Image(systemName: "arrow.turn.down.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.tertiary)
                    .padding(.leading, CGFloat(line.depth - 1) * 20 + 6)
                    .padding(.top, 18)
                    .accessibilityHidden(true)
            }
            Button { if let link = line.link { open(link) } } label: { card.marksOpen(line.link, cornerRadius: 22) }
                .buttonStyle(PressStyle())
                .accessibilityElement(children: .combine)
                .leads(to: line.screenAhead)
        }
    }

    private func status(details: Bool = true) -> some View {
        HStack(spacing: 8) {
            Glyph(symbol: TaskStyle.symbol(icon: line.icon, struck: line.struck), tint: tint,
                  size: .small, pulse: line.icon == .mission)
            if let state = line.state {
                Text(MarkdownBlock.line(state)).font(.caption.weight(.semibold)).foregroundStyle(tint).lineLimit(1)
            }
            if details { marks }
            Spacer(minLength: 8)
            if details { elapsed }
            if line.waiting > 0 { WaitingBadge(count: line.waiting) }
            if line.link != nil {
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
        }
    }

    @ViewBuilder private var elapsed: some View {
        if let elapsed = line.elapsed {
            ElapsedText(elapsed).font(.caption.monospacedDigit()).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
        }
    }

    private var marks: some View {
        ForEach(line.marks, id: \.self) { mark in
            Text(verbatim: mark)
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(Palette.hairline, in: .capsule)
                .lineLimit(1)
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 6) {
            if besideDetail {
                ViewThatFits(in: .horizontal) {
                    status()
                    VStack(alignment: .leading, spacing: 6) {
                        status(details: false)
                        if !line.marks.isEmpty || line.elapsed != nil {
                            HStack(spacing: 6) {
                                marks
                                Spacer(minLength: 0)
                                elapsed
                            }
                        }
                    }
                }
            } else {
                status()
            }
            Text(MarkdownBlock.line(line.title))
                .font(.body.weight(.semibold))
                .foregroundStyle(line.struck ? AnyShapeStyle(.secondary) : AnyShapeStyle(Palette.ink))
                .strikethrough(line.struck)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
            if let origin = line.origin {
                Text(verbatim: origin)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
            if line.activity != nil || line.activityAt != nil {
                let layout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
                    : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 6))
                layout {
                    if let activity = line.activity {
                        Text(MarkdownBlock.line(activity)).font(.footnote).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if !typeSize.isAccessibilitySize { Spacer(minLength: 4) }
                    if let at = line.activityAt {
                        TimeText(raw: at).font(.caption).foregroundStyle(.tertiary).fixedSize()
                    }
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card.opacity(0.85), in: .rect(cornerRadius: 22, style: .continuous))
        .contentShape(.rect)
    }
}

/// "+7 waiting for this" under the first task of a chain: tapping it shows or hides the tasks that wait, one level deep.
struct ChainRow: View {
    let line: TasksBoard.Line
    let isOpen: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                Image(systemName: "arrow.turn.down.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
                Text(verbatim: line.title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.secondary)
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.tertiary)
                    .rotationEffect(.degrees(isOpen ? 90 : 0))
                    .accessibilityHidden(true)
                Spacer(minLength: 8)
            }
            .padding(.leading, CGFloat(max(line.depth - 1, 0)) * 20 + 6)
            .padding(.vertical, 6)
            .contentShape(.rect)
        }
        .buttonStyle(PressStyle())
        .accessibilityValue(isOpen ? Text("Expanded") : Text("Collapsed"))
    }
}

/// A task that waits on another request's task is drawn in full under that task; here, in its own request, one short
/// line says what it waits for and opens the waiting task.
struct WaitsRow: View {
    let line: TasksBoard.Line
    let open: (AlondraContract.Link) -> Void

    var body: some View {
        Button { if let link = line.link { open(link) } } label: {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Image(systemName: "arrow.turn.down.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    if let dependent = line.dependent {
                        Text(verbatim: dependent)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Palette.ink)
                            .lineLimit(2)
                    }
                    Text(MarkdownBlock.line(line.title))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 8)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .contentShape(.rect)
        }
        .buttonStyle(PressStyle())
        .accessibilityElement(children: .combine)
        .leads(to: line.screenAhead)
    }
}
