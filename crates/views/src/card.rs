// implements: delivery-card
//! One card per interaction: what the user must do (`need`), why, one line of content, at most
//! three buttons and a reply. The detail adds the whole content, its context and its history.

use super::{
    CardAction,
    Action, ActionOption, Followup, Presentation, Attachment, AttachmentKind, BlockChip, BuildError, Card, Check, CheckState,
    Checks, Client, CommentSpec, ContentRow, ContextLine, Detail, Fact, Facts, Icon, Input, Item,
    Label, Lang, Link, LocalLink, Markdown, Notice, RenderContext, Role, Row, SETTLED_VIEW, Settled, Stamp, Style,
    TimeFormat, Tone, VIEWS_PROTOCOL, View,
    action_id::{ActionId, Verb},
    summary,
    text::{t, tf},
};
use alondra_domain_model::spec_summary::SpecSummary;
use alondra_domain_model::{CardType, InboxCard, Need, SystemCard,
    AvailableAction, Author, CardKind, CardSpec, ContentKind as DomainContent,
    DeliveryTarget, DocumentRevisionId, FeedbackTarget, DomainState, EvidenceKind, Hold, InboxItem, InboxSubject, Instruction, Interaction, InteractionId,
    Compared, Difference, InteractionPayload, InteractionSubject, MergeLapse, PrId, SinceAccepted, PrIdentity, PrState, PullRequest, UnresolvableReason, QuestionGroup, QuestionOption, Recipient, Scope, Task, clip,
    included_files, without_included_files,
};

const VISIBLE_ACTIONS: usize = 3;

/// Whether `interaction` is a Done, Problem or Permission card, or the card of a stopped node,
/// whose detail says each thing once (card-reading).
pub(super) fn reads_in_order(interaction: &Interaction, domain: &DomainState) -> bool {
    use alondra_domain_model::SystemCardKind as K;
    domain.holds.get(&interaction.id) == Some(&Hold::Permission)
        || interaction.system_card.as_ref().is_some_and(|card| !matches!(card.kind(),
            K::NodePause | K::OverPace | K::PaceResume | K::OpenPrDelivery | K::SpecChange | K::Stalled | K::RefusedCards | K::Unknown))
}

/// The line under an ordered card's title: its task or request whole, then the project.
fn subject_line(item: &InboxItem, interaction: &Interaction, context: &RenderContext<'_>) -> Option<String> {
    let task = item.task_id.as_ref().and_then(|id| context.domain.tasks.get(id));
    let request = || match &interaction.scope {
        Scope::Orchestrator { request_id: Some(request) } => context.domain.requests.get(request).map(|request| request.title.clone()
            .unwrap_or_else(|| request.body.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_owned())),
        _ => None,
    };
    let name = task.map(|task| task.title.clone()).or_else(request)?;
    let project = task.and_then(|task| task.project.clone());
    let position = interaction.card.group.as_ref().filter(|_| context.client == Client::Ios)
        .map(|group| group_position(group, context.lang));
    Some(std::iter::once(name).chain(project).chain(position).collect::<Vec<_>>().join(" · "))
}

/// Whether the line under the card's title already names `title`, so a list of only that task says
/// it twice.
fn names_the_subject(interaction: &Interaction, domain: &DomainState, title: &str) -> bool {
    match &interaction.scope {
        Scope::Task { task_id } => domain.tasks.get(task_id).is_some_and(|task| task.title == title),
        Scope::Orchestrator { request_id } => request_id.as_ref().and_then(|id| domain.requests.get(id))
            .is_some_and(|request| request.title.as_deref() == Some(title)),
    }
}

/// Who sends an ordered card and from which Mac, for its header.
fn origin(interaction: &Interaction, context: &RenderContext<'_>) -> Label {
    let sender = match interaction.author {
        Author::Agent { .. } => t!(context.lang, "Node", "Nodo"),
        _ => "Alondra",
    };
    let text = std::iter::once(sender).chain(context.live.mac_name.as_deref()).collect::<Vec<_>>().join(" · ");
    Label { text, tone: Tone::Neutral, elapsed: None }
}

pub(super) fn plain_id(id: &str) -> bool {
    alondra_core::id::valid(id)
}
pub(super) fn public_id(item: &InboxItem) -> &str {
    let InboxSubject::Interaction { interaction_id, pr_id } = &item.subject;
    pr_id.as_ref().map_or(&interaction_id.0, |pr| &pr.0)
}
/// The PR a card of a delivery of several stands for (`DomainState::pr_cards`).
fn own_pr(item: &InboxItem) -> Option<&PrId> {
    let InboxSubject::Interaction { pr_id, .. } = &item.subject;
    pr_id.as_ref()
}
pub(super) fn card_key(item: &InboxItem) -> String {
    format!("card:{}", public_id(item))
}

fn interaction_of<'a>(item: &InboxItem, domain: &'a DomainState) -> Option<&'a Interaction> {
    let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
    domain.interactions.get(interaction_id)
}
fn targets_of(interaction: &Interaction) -> &[DeliveryTarget] {
    match &interaction.payload {
        InteractionPayload::Delivery { targets, .. } => targets,
        _ => &[],
    }
}
/// Every PR a delivery carries, with the commit it presents.
fn pr_targets<'a>(interaction: &'a Interaction, domain: &'a DomainState) -> Vec<(&'a PullRequest, &'a str)> {
    targets_of(interaction).iter().filter_map(|target| match target {
        DeliveryTarget::PullRequest { pr_id, head } => domain.pull_requests.get(pr_id).map(|pr| (pr, head.as_str())),
        _ => None,
    }).collect()
}
/// The first PR of a delivery that can still receive an action.
fn pr_target<'a>(interaction: &'a Interaction, domain: &'a DomainState) -> Option<&'a PullRequest> {
    pr_targets(interaction, domain).into_iter().find(|(pr, _)| pr.state == PrState::Open).map(|(pr, _)| pr)
}
/// The PR a card is about: the one it stands for, else its delivery's (`pr_target`).
fn card_pr<'a>(item: &InboxItem, interaction: &'a Interaction, domain: &'a DomainState) -> Option<&'a PullRequest> {
    match own_pr(item) {
        Some(pr_id) => pr_targets(interaction, domain).into_iter().map(|(pr, _)| pr).find(|pr| pr.id == *pr_id && pr.state == PrState::Open),
        None => pr_target(interaction, domain),
    }
}
/// The document revision a card is about: a delivery of one, or a question its node linked to one.
fn reviewed_revision<'a>(
    interaction: &'a Interaction,
) -> Option<&'a alondra_domain_model::DocumentRevisionId> {
    targets_of(interaction)
        .iter()
        .find_map(|target| match target {
            DeliveryTarget::DocumentRevision { revision_id, .. } => Some(revision_id),
            _ => None,
        })
        .or(match &interaction.subject {
            Some(InteractionSubject::DocumentReview { revision_id, .. }) => Some(revision_id),
            _ => None,
        })
}
/// The first card of the inbox, in its order, among `cards` that `about` keeps.
fn first_queued<'a>(context: &'a RenderContext<'_>, cards: &[InteractionId], about: impl Fn(&Interaction) -> bool)
    -> Option<std::borrow::Cow<'a, InboxItem>> {
    let first = cards.iter()
        .filter_map(|id| Some((context.index.queue_position(id)?, context.domain.interactions.get(id)?)))
        .filter(|(_, i)| about(i))
        .min_by_key(|(at, _)| *at)?;
    Some(context.index.item(context.domain, first.1))
}
/// The inbox card that stands for a pull request, whichever way it is addressed.
pub(super) fn item_for_pr<'a>(context: &'a RenderContext<'_>, pr_id: &PrId) -> Option<std::borrow::Cow<'a, InboxItem>> {
    let whole = first_queued(context, context.index.cards_of_pr(pr_id), |i| {
        targets_of(i).iter().any(|target| matches!(target, DeliveryTarget::PullRequest { pr_id: id, .. } if id == pr_id))
    })?;
    match context.domain.card_for_pr(&whole, pr_id) {
        Some(card) => Some(std::borrow::Cow::Owned(card)),
        None => Some(whole),
    }
}
pub(super) fn item_for_revision<'a>(context: &'a RenderContext<'_>, revision_id: &DocumentRevisionId) -> Option<std::borrow::Cow<'a, InboxItem>> {
    let cards = context.index.cards_of_document_revision(revision_id);
    let about = |i: &Interaction| reviewed_revision(i) == Some(revision_id);
    // An answered review stays in the queue's order, ahead of the one that asks again.
    first_queued(context, cards, |i| about(i) && context.index.waiting_card(&i.id).is_some())
        .or_else(|| first_queued(context, cards, about))
}

pub(super) fn build(id: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    if !plain_id(id) {
        return Err(BuildError::InvalidKey);
    }
    let key = format!("card:{id}");
    let domain = context.domain;
    let direct = domain.interactions.get(&InteractionId(id.into())).filter(|i| i.recipient == Recipient::User);
    let found = direct.or_else(|| alias(context, id)).ok_or(BuildError::NotFound)?;
    let whole = context.index.item(domain, found);
    let named = direct.is_none().then(|| domain.pull_requests.get(&PrId(id.into()))).flatten();
    match named.map(|pr| pr.state) {
        Some(PrState::Merged) => return Ok(settled_view(key, Settled::Merged, context)),
        Some(PrState::Closed) => return Ok(settled_view(key, Settled::ClosedUnmerged, context)),
        _ => {}
    }
    if let Some(settled) = settled(&whole, found, domain) {
        return Ok(settled_view(key, settled, context));
    }
    let scoped = match named {
        Some(pr) => domain.card_for_pr(&whole, &pr.id).map(std::borrow::Cow::Owned),
        None => domain.pr_cards(&whole).into_iter().next(),
    };
    let item: &InboxItem = scoped.as_deref().unwrap_or(&whole);
    let mut card = from_item(item, context, true)?;
    if context.client != Client::Ios && card.opened_why.is_some() {
        card.why = card.opened_why.clone().filter(|why| !why.is_empty());
        card.subtitle = card.why.clone();
        card.chosen = None;
    }
    // On the iPhone only the closed card draws the count; the others draw it here too.
    if context.client != Client::Ios && interaction_of(item, domain).is_some_and(|interaction| interaction.card.test.is_some()) {
        card.chosen = None;
    }
    let title = card.title.clone();
    let under = card.context.iter().filter(|_| context.client == Client::Tui).map(|line| line.text.clone());
    let once = is_plan(found, domain) || matches!(found.payload, InteractionPayload::Delivery { is_final: true, .. });
    let said: Vec<String> = std::iter::once(title.clone()).chain(under).filter(|_| once).collect();
    let mut sections = vec![super::common::section("card", None, vec![Item::Card(card)])];
    if let Some(opening) = opening(found, context) {
        let edited = found.card.summary.is_none().then(|| super::specs::edited_since_summary(found, context)).flatten();
        sections.push(super::common::section("summary", None, edited.into_iter().chain([super::specs::commentable(opening)]).collect()));
    }
    // implements: delivery-card/own-decisions/shown-after-the-summary
    if let Some(section) = own_decisions_section(item, found, context) {
        sections.push(section);
    }
    let mut technical = None;
    match pr_sections(item, context) {
        Some(pr_sections) => sections.extend(pr_sections),
        None => match test_sections(item, context).or_else(|| plan_sections(item, context)) {
            Some(parts) => sections.extend(parts),
            None => {
                let mut content = content_items(item, context);
                if context.client != Client::Tui {
                    technical = take_technical_detail(item, context, &mut content);
                }
                if !content.is_empty() {
                    sections.push(super::common::section("content", None, content));
                }
            }
        },
    }
    if let Some(specs) = super::spec_delivery::delivery_section(found, context) {
        sections.push(specs);
    }
    if let Some((title, points)) = plan_points(item, context) {
        let done = points.iter().all(|point| !matches!(point, Item::Row(row) if row.id.starts_with("plan-pending-")));
        sections.push(super::Section { collapsed: done, ..super::common::section("plan", Some(title), points) });
    }
    if let Some(specs) = super::specs::plan_section(found, context) {
        sections.push(specs);
    }
    sections.extend(super::specs::request_section(found, context));
    sections.extend(super::spec_edit::card_section(found, context));
    if let Some(destination) = &found.card.secret_destination {
        let fact = |label: &str, value: &str| Fact { kind: None, label: label.into(), value: format!("`{value}`"), tone: None, link: None };
        sections.push(super::common::section("secret", Some(t!(context.lang, "Where the secret goes", "Dónde se guarda el secreto").into()), vec![Item::Facts(Facts { items: vec![
            fact(t!(context.lang, "File", "Fichero"), &destination.file),
            fact(t!(context.lang, "Variable", "Variable"), &destination.variable),
        ] })]));
    }
    if let Some(documents) = documents_section(item, context) {
        sections.push(documents);
    }
    if let Some(detail) = technical {
        let title = alondra_domain_model::start_problem::technical_heading(context.lang);
        sections.push(super::Section { collapsed: true,
            ..super::common::section("technical", Some(title.into()), vec![markdown(detail)]) });
    }
    let around = context_items(item, &said, context);
    if !around.is_empty() {
        sections.push(super::common::section("context", Some(t!(context.lang, "Context", "Contexto").into()), around));
    }
    let final_delivery = matches!(found.payload, InteractionPayload::Delivery { is_final: true, .. });
    if final_delivery
        && let Some(kept) = interaction_of(item, domain).and_then(|interaction| kept_at(interaction, context.lang))
    {
        let title = t!(context.lang, "Where the report is kept", "Dónde se guarda el informe").into();
        sections.push(super::Section { collapsed: true, ..super::common::section("kept", Some(title), vec![kept]) });
    }
    let history = history_rows(item, context);
    if !history.is_empty() {
        sections.push(super::Section { collapsed: final_delivery, ..super::common::section("history", Some(t!(context.lang, "History", "Historial").into()), history) });
    }
    Ok(View {
        protocol: VIEWS_PROTOCOL,
        data_epoch: domain.data_epoch.0.clone(),
        view: "card".into(),
        key,
        client: context.client,
        version: String::new(),
        cursor: context.cursor.into(),
        title: Some(title),
        status: super::status::build(context),
        sections,
        tabs: vec![],
        empty: None,
        notices: vec![],
        service: None,
        account_configuration: None,
        first_cards: vec![],
        summary: None,
    })
}

/// What the agent says it decided without asking; on the card of one pull request, only what was
/// said of it.
fn own_decisions_section(item: &InboxItem, interaction: &Interaction, context: &RenderContext<'_>) -> Option<super::Section> {
    let shown: Vec<_> = interaction.card.own_decisions.as_deref()?.iter()
        .filter(|decision| decision.pr.is_none() || own_pr(item).is_none() || decision.pr.as_ref() == own_pr(item))
        .collect();
    if shown.is_empty() {
        return None;
    }
    let origin = markdown(format!("*{}*", alondra_domain_model::own_decisions::origin(context.lang)));
    let entries = shown.iter().map(|decision| super::specs::commentable(decision.markdown(context.lang)));
    Some(super::Section { style: Some(super::SectionStyle::Callout), ..super::common::section("own_decisions", Some(alondra_domain_model::own_decisions::title(context.lang).into()),
        std::iter::once(origin).chain(entries).collect()) })
}

// implements: spec-summaries
/// What the card says before anything else: the summary of a final result, or the one of the specs
/// a plan that waits proposes.
fn opening(interaction: &Interaction, context: &RenderContext<'_>) -> Option<String> {
    match interaction.card.summary.as_deref() {
        Some(summary) => Some(summary.opening(context.lang)),
        None => super::specs::plan_summary(interaction, context).map(|summary| summary.opening(context.lang)),
    }
}

/// How many cards of the queue travel inside it: the one in front and the two behind it.
pub(super) const FIRST_CARDS: usize = 3;

/// The first cards of a queue, each the view its `card:<id>` key answers.
pub(super) fn first_cards<'a>(ids: impl IntoIterator<Item = &'a str>, context: &RenderContext<'_>) -> Result<Vec<View>, BuildError> {
    ids.into_iter().take(FIRST_CARDS).map(|id| {
        let mut view = build(id, context)?;
        view.version = super::version(&view);
        Ok(view)
    }).collect()
}

/// A settled card is never shown: its view carries only why it went, for the client to say as it
/// closes the screen.
fn settled_view(key: String, settled: Settled, context: &RenderContext<'_>) -> View {
    View {
        protocol: VIEWS_PROTOCOL,
        data_epoch: context.domain.data_epoch.0.clone(),
        view: SETTLED_VIEW.into(),
        key,
        client: context.client,
        version: String::new(),
        cursor: context.cursor.into(),
        title: None,
        status: super::status::build(context),
        sections: vec![],
        empty: Some(Notice { text: settled.notice(context.lang).into(), tone: Tone::Neutral, action: None }),
        notices: vec![],
        service: None,
        account_configuration: None,
        first_cards: vec![],
        tabs: vec![],
        summary: None,
    }
}

/// Why a card no longer waits for the user: answered, withdrawn, accepted, read, or its task is
/// over. A card that still waits, or that went quiet another way, is none of these.
fn settled(item: &InboxItem, interaction: &Interaction, domain: &DomainState) -> Option<Settled> {
    let prs = pr_targets(interaction, domain);
    if !domain.is_merged_pr_report(interaction) && !prs.is_empty() && prs.iter().all(|(pr, _)| pr.state != PrState::Open) {
        return Some(if prs.iter().any(|(pr, _)| pr.state == PrState::Merged) { Settled::Merged } else { Settled::ClosedUnmerged });
    }
    if item.pending {
        return None;
    }
    let answered = match &interaction.payload {
        _ if interaction.withdrawn => return Some(Settled::Withdrawn),
        InteractionPayload::Question { answer, .. } | InteractionPayload::ActionRequest { answer, .. } => {
            answer.is_some().then_some(Settled::Answered)
        }
        InteractionPayload::Information { read_by } => (!read_by.is_empty()).then_some(Settled::Read),
        InteractionPayload::Delivery { acceptance, .. } if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) => {
            Some(Settled::Accepted)
        }
        InteractionPayload::Delivery { .. } => domain
            .handed_back(interaction)
            .filter(|instruction| *instruction != Instruction::Conflicts)
            .map(|_| Settled::Answered),
    };
    let task_over = || match &interaction.scope {
        Scope::Task { task_id } => domain.tasks.get(task_id).is_some_and(|task| task.state.terminal()).then_some(Settled::TaskOver),
        Scope::Orchestrator { .. } => None,
    };
    answered.or_else(task_over)
}

/// The card a pull request or a document revision is about, for old links to them: its
/// current delivery, else a question its node linked to it.
fn alias<'a>(context: &RenderContext<'a>, id: &str) -> Option<&'a Interaction> {
    let domain = context.domain;
    let mut named: Vec<&InteractionId> = context.index.cards_of_pr(&PrId(id.into())).iter()
        .chain(context.index.cards_of_document_revision(&DocumentRevisionId(id.into())))
        .collect();
    named.sort();
    named.dedup();
    let cards = || named.iter().filter_map(|card| domain.interactions.get(*card));
    let names = |target: &DeliveryTarget| match target {
        DeliveryTarget::PullRequest { pr_id, .. } => pr_id.0 == id,
        DeliveryTarget::DocumentRevision { revision_id, .. } => revision_id.0 == id,
        _ => false,
    };
    let delivery = cards().find(|interaction| {
        let current = match &interaction.scope {
            Scope::Task { task_id } => {
                domain.tasks.get(task_id).is_some_and(|t| t.final_presentation.as_ref() == Some(&interaction.id))
            }
            _ => false,
        };
        current && targets_of(interaction).iter().any(names)
    });
    delivery.or_else(|| {
        cards().find(|interaction| {
            interaction.recipient == Recipient::User
                && domain.open(interaction)
                && match &interaction.subject {
                    Some(InteractionSubject::PullRequest { pr_id }) => pr_id.0 == id,
                    Some(InteractionSubject::DocumentReview { revision_id, .. }) => revision_id.0 == id,
                    None => false,
                }
        })
    })
}

fn kind_label(kind: CardKind, lang: Lang) -> &'static str {
    match kind {
        CardKind::Decide => t!(lang, "Decide", "Decidir"),
        CardKind::Review => t!(lang, "Review", "Revisar"),
        CardKind::Authorize => t!(lang, "Authorize", "Autorizar"),
        CardKind::Know => t!(lang, "FYI", "Info"),
        CardKind::Provide => t!(lang, "Provide", "Aportar"),
        CardKind::Test => t!(lang, "Test", "Probar"),
        CardKind::Do => t!(lang, "Do", "Hacer"),
        CardKind::Problem => t!(lang, "Problem", "Problema"),
        CardKind::Propose => t!(lang, "Suggestion", "Sugerencia"),
    }
}
fn kind_icon(kind: CardKind, carries: Option<Icon>) -> Icon {
    if let Some(icon) = carries.filter(|_| kind == CardKind::Review) {
        return icon;
    }
    match kind {
        CardKind::Decide => Icon::Question,
        CardKind::Review => Icon::Document,
        CardKind::Authorize | CardKind::Problem => Icon::Warning,
        CardKind::Know | CardKind::Propose => Icon::Notice,
        CardKind::Provide => Icon::Attachment,
        CardKind::Test => Icon::Check,
        CardKind::Do => Icon::Action,
    }
}
fn kind_tone(kind: CardKind, pending: bool) -> Tone {
    if !pending {
        return Tone::Neutral;
    }
    match kind {
        CardKind::Problem => Tone::Critical,
        CardKind::Authorize | CardKind::Do => Tone::Warning,
        CardKind::Know => Tone::Neutral,
        CardKind::Propose => Tone::Info,
        CardKind::Decide | CardKind::Review | CardKind::Provide | CardKind::Test => Tone::Accent,
    }
}

/// Who a card speaks for: its task's title, which outlives any node, else the node's name.
fn node_name(item: &InboxItem, context: &RenderContext<'_>) -> String {
    if let Some(task) = item.task_id.as_ref().and_then(|id| context.domain.tasks.get(id)) {
        return task.title.clone();
    }
    match &item.agent_id {
        Some(agent_id) => super::common::agent_label(agent_id, context),
        None if item.task_id.is_some() => t!(context.lang, "this node", "este nodo").into(),
        None => "Alondra".into(),
    }
}

/// What a delivery or a card stands for in another card's chip: "PR #649", a document title, or
/// the card's own need.
fn target_label(domain: &DomainState, id: &InteractionId, lang: Lang) -> String {
    let Some(interaction) = domain.interactions.get(id) else { return id.0.clone() };
    if let Some(pr) = pr_target(interaction, domain) {
        return format!("PR #{}", pr.number);
    }
    for target in targets_of(interaction) {
        if let DeliveryTarget::DocumentRevision { document_id, .. } = target {
            if let Some(document) = domain.documents.get(document_id) {
                return document.title.clone();
            }
        }
    }
    clip(&shown_need(interaction, domain, lang), 50)
}

/// What `interaction` asks, as its card shows it to the viewer.
pub(super) fn shown_need(interaction: &Interaction, domain: &DomainState, lang: Lang) -> String {
    own_text(interaction, domain, lang).map_or_else(|| humanize_task_ids(interaction.card.effective_title(), domain), |(need, _)| need)
}

fn chips(item: &InboxItem, context: &RenderContext<'_>) -> (Vec<BlockChip>, Vec<BlockChip>) {
    let lang = context.lang;
    let chip = |id: &InteractionId, label: String| BlockChip {
        id: id.0.clone(),
        label,
        link: Some(Link::View { key: format!("card:{id}") }),
    };
    let blocks = item
        .blocks
        .iter()
        .map(|id| chip(id, tf!(lang, "blocks {target}", "bloquea {target}", target = target_label(context.domain, id, lang))))
        .collect();
    let blocked_by = item
        .blocked_by
        .iter()
        .map(|id| chip(id, tf!(lang, "blocked by {target}", "bloqueada por {target}", target = target_label(context.domain, id, lang))))
        .collect();
    (blocks, blocked_by)
}

/// Why a delivery cannot be accepted or merged yet, in the user's words.
fn blocked_reason(item: &InboxItem, context: &RenderContext<'_>) -> Option<String> {
    let first = item.blocked_by.first()?;
    let domain = context.domain;
    let blocker = domain.interactions.get(first)?;
    Some(match pr_target(blocker, domain) {
        Some(pr) => tf!(context.lang, "Merge #{number} first", "Haz antes el merge de la #{number}", number = pr.number),
        None => tf!(context.lang, "Answer “{need}” first", "Responde primero «{need}»", need = clip(&shown_need(blocker, domain, context.lang), 50)),
    })
}

fn meta_line(item: &InboxItem, interaction: Option<&Interaction>, context: &RenderContext<'_>) -> Option<String> {
    let lang = context.lang;
    let request_title = || interaction.and_then(|i| match &i.scope {
        Scope::Orchestrator { request_id: Some(request) } => context.domain.requests.get(request).map(|request|
            request.title.clone().unwrap_or_else(|| super::tasks::summary(&request.body))),
        _ => None,
    });
    let who: String = match interaction.map(|i| &i.author) {
        Some(Author::System | Author::Orchestrator { .. }) => request_title().unwrap_or_else(|| "Alondra".into()),
        _ if item.agent_id.is_some() || item.task_id.is_some() => node_name(item, context),
        _ => request_title().unwrap_or_else(|| "Alondra".into()),
    };
    let project = item.task_id.as_ref().and_then(|task| context.domain.tasks.get(task)).and_then(|task| task.project.clone());
    let position = interaction.and_then(|i| i.card.group.as_ref()).filter(|_| context.client == Client::Ios)
        .map(|group| group_position(group, lang));
    Some(std::iter::once(who).chain(project).chain(position).collect::<Vec<_>>().join(" · "))
}

/// "1 of 3": where a question stands among those asked together.
pub(super) fn group_position(group: &QuestionGroup, lang: Lang) -> String {
    tf!(lang, "{index} of {total}", "{index} de {total}", index = group.index, total = group.total)
}

/// A plan the user approves: one Claude Code holds, or one a final result proposes.
fn is_plan(interaction: &Interaction, domain: &DomainState) -> bool {
    domain.holds.get(&interaction.id) == Some(&Hold::Plan) || proposed_plan(interaction).is_some()
}

/// The headline and why of the summary of the plan's specs or, without one, the two paragraphs the
/// plan opens with.
fn plan_told(interaction: &Interaction, summary: Option<&SpecSummary>) -> Option<String> {
    if let Some(summary) = summary {
        return Some(format!("{}\n\n{}", summary.headline.trim(), summary.why.trim()));
    }
    let content = front_content(interaction)?;
    let opening = alondra_domain_model::opening_paragraphs(without_included_files(&content.body));
    (!opening.is_empty()).then(|| opening.join("\n\n"))
}

/// What the face of a plan card says of its plan: the headline and why of the summary of its specs
/// or, without one, the two paragraphs it opens with; a plan with neither says all its points.
/// `None` when there is nothing to read, so nothing to approve.
fn plan_brief(interaction: &Interaction, summary: Option<&SpecSummary>) -> Option<String> {
    if let Some(told) = plan_told(interaction, summary) {
        return Some(told);
    }
    let content = front_content(interaction)?;
    let body = without_included_files(&content.body);
    let mut fenced = false;
    let lines: Vec<&str> = body.lines().map(str::trim)
        .filter(|line| {
            let marker = line.starts_with("```") || line.starts_with("~~~");
            fenced ^= marker;
            !marker && !fenced
        })
        .collect();
    let mut points: Vec<String> = alondra_domain_model::checklist_items(body).into_iter().map(|item| item.text).collect();
    if points.is_empty() {
        points = lines.iter().filter_map(|line| list_text(line)).map(str::to_owned).collect();
    }
    if points.is_empty() {
        return lines.iter().find(|line| !line.is_empty() && !line.starts_with('#')).map(|line| (*line).to_owned());
    }
    Some(points.iter().map(|point| format!("- {}", point.replace("**", ""))).collect::<Vec<_>>().join("\n"))
}

fn chosen_line(interaction: &Interaction, lang: Lang) -> Option<String> {
    let content = front_content(interaction)?;
    let count = alondra_domain_model::plan_parts(without_included_files(&content.body)).choices?.count;
    Some(match count {
        1 => t!(lang, "1 thing I chose without asking you", "1 cosa que elegí sin preguntarte").to_owned(),
        n => tf!(lang, "{n} things I chose without asking you", "{n} cosas que elegí sin preguntarte"),
    })
}

/// The parts of a test card as sections, in the order they are followed, under headings of the
/// reader's language; `None` for any other card.
// implements: card-reading
fn test_sections(item: &InboxItem, context: &RenderContext<'_>) -> Option<Vec<super::Section>> {
    let lang = context.lang;
    let interaction = interaction_of(item, context.domain)?;
    let test = interaction.card.test.as_deref()?;
    let part = |id: &str, title: &str, text: String| super::common::section(id, Some(title.into()), vec![markdown(text)]);
    let steps: Vec<String> = test.bare_steps().enumerate().map(|(at, step)| format!("{}. {step}", at + 1)).collect();
    let mut answers = vec![];
    if let InteractionPayload::Question { options, .. } = &interaction.payload {
        for option in options {
            let case = match option.id.as_str() {
                "works" => &test.works,
                "fails" => &test.fails,
                _ => continue,
            };
            answers.push(format!("- **{}**: {case}", fixed_option_text(interaction, option, lang).0));
        }
    }
    Some(vec![
        part("test_where", t!(lang, "Where", "Dónde"), test.place.clone()),
        part("test_steps", t!(lang, "Steps", "Pasos"), steps.join("\n")),
        part("test_answers", t!(lang, "What to answer", "Qué responder"), answers.join("\n")),
    ])
}

fn step_count(interaction: &Interaction, lang: Lang) -> Option<String> {
    Some(match interaction.card.test.as_deref()?.steps.len() {
        1 => t!(lang, "1 step", "1 paso").to_owned(),
        n => tf!(lang, "{n} steps", "{n} pasos"),
    })
}

/// The parts of a plan card as sections, in the order they are read; `None` for any other card.
fn plan_sections(item: &InboxItem, context: &RenderContext<'_>) -> Option<Vec<super::Section>> {
    let lang = context.lang;
    let interaction = interaction_of(item, context.domain)?;
    if !is_plan(interaction, context.domain) || says_it_all(interaction) || alondra_domain_model::is_stopped_card(interaction) {
        return None;
    }
    let content = front_content(interaction)?;
    let body = without_included_files(&content.body);
    if body.trim().is_empty() {
        return None;
    }
    let parts = alondra_domain_model::plan_parts(body);
    let part = |id: String, title: Option<String>, text: String| super::common::section(&id, title, vec![commentable_markdown(text)]);
    let mut sections = vec![];
    if !parts.opening.is_empty() {
        sections.push(part("content".into(), None, parts.opening));
    }
    if let Some(choices) = parts.choices {
        let title: String = t!(lang, "What I chose without asking you", "Lo que elegí sin preguntarte").into();
        let list = without_heading(&choices.markdown, &title).to_owned();
        sections.push(super::Section { style: Some(super::SectionStyle::Callout), ..part("plan_choices".into(), Some(title), list) });
    }
    if !parts.work.is_empty() {
        sections.push(part("plan_work".into(), None, parts.work));
    }
    sections.extend(parts.details.into_iter().enumerate().map(|(n, detail)| {
        super::Section { collapsed: true, ..part(format!("plan_detail_{}", n + 1), Some(detail.title), detail.markdown) }
    }));
    Some(sections)
}

/// The choices without a first line that only says the title of their box again.
fn without_heading<'a>(markdown: &'a str, title: &str) -> &'a str {
    let said = |text: &str| text.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    match markdown.split_once('\n') {
        Some((first, rest)) if said(first) == said(title) => rest.trim_start(),
        _ => markdown,
    }
}

fn list_text(line: &str) -> Option<&str> {
    let unnumbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = if unnumbered.len() < line.len() {
        unnumbered.strip_prefix(['.', ')'])
    } else {
        line.strip_prefix(['-', '*', '+'])
    };
    rest?.strip_prefix(' ').map(str::trim)
}

/// The line under a plan card's title without the task's name, which the title already says.
fn unrepeated_meta(meta: String, item: &InboxItem, title: &str, context: &RenderContext<'_>) -> Option<String> {
    let task = item.task_id.as_ref().and_then(|id| context.domain.tasks.get(id));
    let Some(name) = task.map(|task| task.title.as_str()) else { return Some(meta) };
    let one_line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if clip(&one_line, alondra_domain_model::CardSpec::TITLE_MAX) != title {
        return Some(meta);
    }
    let rest = meta.strip_prefix(name).map(|rest| rest.trim_start_matches(" · ").to_owned());
    match rest {
        Some(rest) => Some(rest).filter(|rest| !rest.is_empty()),
        None => Some(meta),
    }
}

fn state_label(item: &InboxItem, interaction: Option<&Interaction>, context: &RenderContext<'_>) -> Option<Label> {
    let lang = context.lang;
    let interaction = interaction?;
    if let Some(pr) = card_pr(item, interaction, context.domain) {
        return Some(super::pr_status::label(super::pr_status::status(pr, live_pr(pr, context), context.domain.merge_verdicts.get(&pr.id)), lang));
    }
    if matches!(interaction.payload, InteractionPayload::Delivery { .. }) {
        return None;
    }
    Some(if interaction.blocking {
        Label { text: tf!(lang, "Blocks {node}", "Bloquea a {node}", node = node_name(item, context)), tone: Tone::Warning, elapsed: None }
    } else {
        Label { text: t!(lang, "Doesn't block", "No bloquea").into(), tone: Tone::Neutral, elapsed: None }
    })
}

/// What the tasks that reviewed this one concluded: the line of each approval and, when the
/// rounds ran out, the failures that were left.
fn review_lines(item: &InboxItem, context: &RenderContext<'_>) -> Vec<ContextLine> {
    use alondra_domain_model::{MAX_REVIEW_ROUNDS, Verdict};
    let lang = context.lang;
    let Some(task) = &item.task_id else { return vec![] };
    let line = |text: String| ContextLine { icon: Icon::Check, text, link: None, chip: None, state: None };
    let mut lines = vec![];
    let reviewed_after = |reviewer: &alondra_domain_model::Task| {
        reviewer.final_presentation.as_ref().and_then(|id| context.domain.interactions.get(id)).is_some_and(|result| result.order > item.order)
    };
    let reviewers = context.index.reviewers(task).iter().filter_map(|id| context.domain.tasks.get(id));
    for reviewer in reviewers.filter(|b| reviewed_after(b)) {
        match &reviewer.verdict {
            Some(Verdict::Approved { summary, open_issues: false, .. }) => lines.push(line(
                tf!(lang, "Reviewed by “{title}”: {summary}", "Revisado por «{title}»: {summary}", title = reviewer.title, summary = summary.trim()),
            )),
            Some(Verdict::Approved { summary, open_issues: true, .. }) => {
                let left = summary.lines().filter(|line| !line.trim().is_empty()).count().max(1);
                let text = if left == 1 {
                    tf!(lang, "Reviewed by “{title}”: 1 failure left after {rounds} rounds", "Revisado por «{title}»: queda 1 fallo tras {rounds} vueltas",
                        title = reviewer.title, rounds = MAX_REVIEW_ROUNDS)
                } else {
                    tf!(lang, "Reviewed by “{title}”: {left} failures left after {rounds} rounds", "Revisado por «{title}»: quedan {left} fallos tras {rounds} vueltas",
                        title = reviewer.title, left = left, rounds = MAX_REVIEW_ROUNDS)
                };
                lines.push(line(text));
                lines.push(line(summary.trim().to_owned()));
            }
            _ => {}
        }
    }
    lines
}

fn context_lines(item: &InboxItem, context: &RenderContext<'_>) -> Vec<ContextLine> {
    let mut lines = vec![];
    let task = item.task_id.as_ref().and_then(|id| context.domain.tasks.get(id));
    let chip = |project: Option<&String>| project.map(|project| Label { text: project.clone(), tone: Tone::Neutral, elapsed: None });
    if let Some(task) = task {
        let presentation = super::task_state::present(task, context);
        lines.push(ContextLine {
            icon: Icon::Task,
            text: task.title.clone(),
            link: Some(Link::View { key: format!("task:{}", task.id) }),
            chip: chip(task.project.as_ref()),
            state: Some(Label { text: presentation.state().to_owned(), tone: presentation.tone(), elapsed: None }),
        });
    } else if let Some(agent_id) = &item.agent_id {
        let node = context.live.nodes.iter().find(|node| node.agent_id == agent_id.0);
        lines.push(ContextLine { icon: Icon::Node, text: super::common::agent_label(agent_id, context), link: None,
            chip: chip(node.and_then(|node| node.project.as_ref())), state: None });
    }
    lines.extend(review_lines(item, context));
    lines.extend(merge_notes(item, context)
        .into_iter().map(|text| ContextLine { icon: Icon::Warning, text, link: None, chip: None, state: None }));
    lines
}

/// Where the pull request of a card sits in its stack and what it waits for, then whether GitHub
/// checked anything: information only, nothing the user has to do.
fn stack_notices(item: &InboxItem, context: &RenderContext<'_>) -> Vec<Item> {
    let domain = context.domain;
    let lang = context.lang;
    let Some(interaction) = interaction_of(item, domain) else { return vec![] };
    let Some(pr) = card_pr(item, interaction, domain) else { return vec![] };
    let notice = |text: String, tone: Tone| Item::Notice(Notice { text, tone, action: None });
    let mut notices = vec![];
    let chain = domain.stack_of(pr);
    if let Some(at) = chain.iter().position(|member| member.id == pr.id).filter(|_| chain.len() > 1) {
        let below = domain.stack_below(pr);
        if let Some(below) = below {
            let title = live_pr(below, context).and_then(|detail| detail.title.as_deref());
            notices.push(notice(match title {
                Some(title) => tf!(lang, "Depends on #{number} · {title}", "Depende de #{number} · {title}", number = below.number, title = title),
                None => tf!(lang, "Depends on #{number}", "Depende de #{number}", number = below.number),
            }, Tone::Neutral));
        }
        notices.push(notice(tf!(lang, "{place} of {total} in the stack", "{place} de {total} en la pila", place = at + 1, total = chain.len()), Tone::Neutral));
        if let Some(below) = below.filter(|_| merge_accepted(domain, pr)) {
            notices.push(notice(tf!(lang, "Queued: merges after #{number}", "En cola: se fusiona después de #{number}", number = below.number), Tone::Info));
        }
    }
    if live_pr(pr, context).is_some_and(|detail| detail.fetched && detail.checks.is_empty() && !detail.blocked && !detail.mergeability_unknown) {
        notices.push(notice(t!(lang, "This repository has no CI: GitHub checked nothing", "Este repositorio no tiene CI: GitHub no comprobó nada").into(), Tone::Neutral));
    }
    notices
}

fn merge_not_applied(item: &InboxItem, context: &RenderContext<'_>) -> Option<Item> {
    let domain = context.domain;
    let lang = context.lang;
    let interaction = interaction_of(item, domain)?;
    let pr = card_pr(item, interaction, domain).filter(|pr| pr.state == PrState::Open)?;
    if since_accepted(domain, interaction, pr).is_some() {
        return None;
    }
    let reason = match domain.lapsed_merge(&pr.id)? {
        MergeLapse::HandedBack { reason } => reason.as_str(),
        MergeLapse::NewCommits => t!(lang, "its branch got new commits", "su rama recibió commits nuevos"),
        MergeLapse::NewBase => t!(lang, "the branch it merges into changed", "cambió la rama en la que entra"),
        MergeLapse::DeliveredAgain => t!(lang, "its node delivered it again before it was merged", "su nodo la entregó de nuevo antes del merge"),
        MergeLapse::BackToWork => t!(lang, "its task went back to work before it was merged", "su tarea volvió al trabajo antes del merge"),
    };
    let text = tf!(lang, "Your last merge of #{number} was not applied: {reason}", "Tu último merge de la #{number} no se aplicó: {reason}", number = pr.number, reason = reason);
    Some(Item::Notice(Notice { text, tone: Tone::Warning, action: None }))
}

// implements: delivery-card/changed-since-accepted
/// What `interaction` keeps of the changes to `pr` since the user accepted it, until they decide.
fn since_accepted<'a>(domain: &DomainState, interaction: &'a Interaction, pr: &PullRequest) -> Option<&'a SinceAccepted> {
    let decided_since = domain.accepted_merge(&pr.id).is_some_and(|accepted| accepted.at_revision >= interaction.order);
    interaction.card.since_accepted.iter().find(|since| since.pr_id == pr.id).filter(|_| !decided_since)
}

fn changed_since_accepted(item: &InboxItem, context: &RenderContext<'_>) -> Vec<Item> {
    let domain = context.domain;
    let lang = context.lang;
    let Some(interaction) = interaction_of(item, domain) else { return vec![] };
    let Some(pr) = card_pr(item, interaction, domain).filter(|pr| pr.state == PrState::Open) else { return vec![] };
    let Some(since) = since_accepted(domain, interaction, pr) else { return vec![] };
    let facts = match &since.compared {
        Compared::Changed(difference) => Some(difference_facts(difference, pr, lang)),
        _ => None,
    };
    let number = pr.number;
    let changed = |what: &str| tf!(lang, "You already accepted #{number}. It has changed since: {what}", "Ya aceptaste la #{number}. Ha cambiado desde entonces: {what}", number = number, what = what);
    let (first, second) = match (&since.what, facts) {
        (Some(what), facts) => (changed(what), facts.map(|(count, conflicts)| count + &conflicts)),
        (None, Some((count, conflicts))) => (changed(&count), (!conflicts.is_empty()).then(|| conflicts.trim_start_matches(". ").to_owned())),
        (None, None) => (tf!(lang, "You already accepted #{number}. Alondra could not check what changed since",
            "Ya aceptaste la #{number}. Alondra no ha podido comprobar qué ha cambiado desde entonces", number = number), None),
    };
    std::iter::once(first).chain(second).map(|text| Item::Notice(Notice { text, tone: Tone::Warning, action: None })).collect()
}

/// How many files changed, and the sentence on resolved conflicts, empty without any.
fn difference_facts(difference: &Difference, pr: &PullRequest, lang: Lang) -> (String, String) {
    const NAMED: usize = 3;
    let files = difference.files.len();
    let mut count = if files == 1 {
        t!(lang, "1 file changed", "1 archivo cambiado").to_owned()
    } else {
        tf!(lang, "{files} files changed", "{files} archivos cambiados", files = files)
    };
    if difference.specs > 0 {
        count += &tf!(lang, ", {specs} of specs", ", {specs} de specs", specs = difference.specs);
    }
    if difference.conflicts.is_empty() {
        return (count, String::new());
    }
    let mut named = difference.conflicts.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    let more = difference.conflicts.len().saturating_sub(NAMED);
    if more > 0 {
        named += &tf!(lang, " and {more} more", " y {more} más", more = more);
    }
    let base = &pr.base;
    (count, tf!(lang, ". Conflict with {base} resolved in {named}", ". Conflicto con {base} resuelto en {named}", base = base, named = named))
}

/// Whether the user already asked to merge `pr` at the commit it is at.
fn merge_accepted(domain: &DomainState, pr: &PullRequest) -> bool {
    domain.merge_authorizations.values().any(|authorization| authorization.stands() && authorization.pr_id == pr.id && authorization.head == pr.head)
}

/// The pull request of a card Alondra cannot check: which one it is is unknown, so the card says
/// why and offers only to take it out of Alondra (`detach_action`).
fn uncheckable_pr<'a>(item: &InboxItem, context: &RenderContext<'a>) -> Option<&'a PullRequest> {
    let interaction = interaction_of(item, context.domain)?;
    card_pr(item, interaction, context.domain).filter(|pr| pr.identity.is_unresolvable())
}

/// Why the card of a pull request Alondra cannot check offers only its removal, and what that
/// removal leaves alone.
fn uncheckable_why(item: &InboxItem, context: &RenderContext<'_>) -> Option<String> {
    let pr = uncheckable_pr(item, context)?;
    let lang = context.lang;
    let reason = match &pr.identity {
        PrIdentity::Unresolvable { reason: UnresolvableReason::AddressReused, .. } => t!(lang,
            "This pull request's old address now leads to a different pull request",
            "La dirección antigua de este PR lleva ahora a otro PR"),
        _ => t!(lang,
            "This pull request's repository no longer exists or Alondra has no access to it",
            "El repositorio de este PR ya no existe o Alondra no tiene acceso"),
    };
    let removal = t!(lang, "“Remove from Alondra” doesn't close or merge the pull request",
        "«Quitar de Alondra» no cierra el PR ni hace merge");
    Some(format!("{reason}. {removal}."))
}

/// The one way out of a card whose pull request Alondra cannot check: forget it here, never touch it
/// on GitHub.
fn detach_action(pr: &PullRequest, context: &RenderContext<'_>) -> Option<Action> {
    let lang = context.lang;
    let id = action_id(Verb::DetachPr, &pr.id.0, context.domain.tasks.get(&pr.task_id).map_or(0, |task| task.revision), None)?;
    let mut action = button(id.to_string(), t!(lang, "Remove from Alondra", "Quitar de Alondra"), Role::Advance);
    action.stamp = Some(t!(lang, "Removed", "Quitado").into());
    Some(action)
}

/// Why a pull request's card offers no merge, when nothing else on it says so already.
fn merge_unavailable(item: &InboxItem, context: &RenderContext<'_>) -> Option<String> {
    let interaction = interaction_of(item, context.domain)?;
    let pr = card_pr(item, interaction, context.domain).filter(|pr| pr.state == PrState::Open && !pr.identity.is_unresolvable())?;
    if pr.identity.is_unverified() {
        return Some(super::messages::refusal_text(&alondra_domain_model::Refusal::PrNotCheckedYet, context.lang));
    }
    let live = live_pr(pr, context);
    if blocked_reason(item, context).is_some() || live.is_some_and(|detail| detail.conflicts) {
        return None;
    }
    let merge = item.available_actions.iter().find(|action| action.kind == "authorize_merge" && !action.enabled)?;
    let refusal = merge.refusal.clone()
        .unwrap_or_else(|| alondra_domain_model::Refusal::for_code(merge.disabled_reason.as_deref().unwrap_or_default()));
    Some(super::messages::refusal_text(&refusal, context.lang))
}

/// What the user should know about a merge GitHub allows: rules it goes past, checks it does not require.
fn merge_notes(item: &InboxItem, context: &RenderContext<'_>) -> Vec<String> {
    let Some(interaction) = interaction_of(item, context.domain) else { return vec![] };
    let Some(pr) = card_pr(item, interaction, context.domain) else { return vec![] };
    let Some((_, head)) = pr_targets(interaction, context.domain).into_iter().find(|(target, _)| target.id == pr.id) else { return vec![] };
    if !merge_available(item, pr, head).is_some_and(|available| available.enabled) {
        return vec![];
    }
    match context.domain.merge_verdicts.get(&pr.id).filter(|observed| observed.head == head).map(|observed| &observed.verdict) {
        Some(alondra_domain_model::MergeVerdict::Mergeable { notes }) => notes.iter().map(|note| super::messages::note_text(note, context.lang)).collect(),
        _ => vec![],
    }
}

/// A reply to a delivery whose node cannot take it now keeps the delivery in front of the user
/// (`resolves::reply_nobody_attends`): the card says the reply arrived and what it waits for.
fn waiting_reply(item: &InboxItem, interaction: &Interaction, context: &RenderContext<'_>) -> Option<String> {
    let domain = context.domain;
    if !domain.open_reply(interaction) || domain.node_attends(interaction) {
        return None;
    }
    let InteractionPayload::Delivery { feedback, .. } = &interaction.payload else { return None };
    let reply = clip(&feedback.last()?.body, 120);
    let node = node_name(item, context);
    let paused = match &interaction.scope {
        Scope::Task { task_id } => domain.tasks.get(task_id).and_then(|task| task.agent_id.as_ref())
            .is_some_and(|agent| domain.node_pause(agent).is_some()),
        _ => false,
    };
    Some(if paused {
        tf!(context.lang, "Your reply arrived and waits: **{node}** is paused and reads it when it resumes. “{reply}”",
            "Tu respuesta llegó y espera: **{node}** está en pausa y la leerá cuando se reanude. «{reply}»", node = node, reply = reply)
    } else {
        tf!(context.lang, "Your reply arrived and waits: **{node}** is not running and reads it when it is back. “{reply}”",
            "Tu respuesta llegó y espera: **{node}** no está en marcha y la leerá cuando vuelva. «{reply}»", node = node, reply = reply)
    })
}

fn short_request(kind: CardKind, lang: Lang) -> &'static str {
    match kind {
        CardKind::Decide => t!(lang, "Choose an option", "Elige una opción"),
        CardKind::Review => t!(lang, "Review the result", "Revisa el resultado"),
        CardKind::Authorize => t!(lang, "Allow this action", "Autoriza esta acción"),
        CardKind::Know => t!(lang, "Read this update", "Lee esta novedad"),
        CardKind::Provide => t!(lang, "Provide the requested information", "Aporta la información solicitada"),
        CardKind::Test => t!(lang, "Test the result", "Prueba el resultado"),
        CardKind::Do => t!(lang, "Complete the steps", "Completa los pasos"),
        CardKind::Problem => t!(lang, "Resolve the problem", "Resuelve el problema"),
        CardKind::Propose => t!(lang, "Consider this suggestion", "Considera esta sugerencia"),
    }
}

/// The request Alondra writes for a card whose type's contract gives it, never its author: a
/// result asks to review it, whatever its author wrote.
fn need_of_type(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<&'static str> {
    let held = domain.holds.contains_key(&interaction.id);
    let card_type = CardType::of(&interaction.card, interaction.system_card.as_ref(), &interaction.payload, held)?;
    if !matches!(card_type.contract().need, Need::Alondra(_)) {
        return None;
    }
    Some(match card_type {
        CardType::ProposedPlan => t!(lang, "Review the plan", "Revisa el plan"),
        CardType::Progress => t!(lang, "Read this update", "Lee esta novedad"),
        _ => t!(lang, "Review the result", "Revisa el resultado"),
    })
}

pub(super) fn from_item(item: &InboxItem, context: &RenderContext<'_>, included: bool) -> Result<Card, BuildError> {
    let lang = context.lang;
    let domain = context.domain;
    let interaction = interaction_of(item, domain);
    let spec = &item.card;
    let pr = interaction.and_then(|i| card_pr(item, i, domain));
    let carries = if pr.is_some() {
        Some(Icon::PullRequest)
    } else {
        interaction.and_then(reviewed_revision).map(|_| Icon::Document)
    };
    let eyebrow_text = match pr {
        Some(pr) if spec.kind == CardKind::Review => format!("{} · PR #{}", kind_label(spec.kind, lang), pr.number),
        _ if spec.group.is_some() => format!("{} · {}", kind_label(spec.kind, lang), group_position(spec.group.as_ref().unwrap(), lang)),
        _ => kind_label(spec.kind, lang).to_owned(),
    };
    let timestamps = context
        .live
        .time(&item.id)
        .map(|at| vec![Stamp { role: "created".into(), at: at.into(), format: TimeFormat::Relative }])
        .unwrap_or_default();
    let (blocks, blocked_by) = chips(item, context);
    let ordered = interaction.filter(|interaction| reads_in_order(interaction, domain));
    let own = interaction.and_then(|i| own_text(i, domain, lang));
    let automatic = own.is_some() || interaction.is_some_and(|i| i.author == Author::System);
    let title = match (&spec.title, &own) {
        (Some(_), Some((subject, _))) if automatic => subject.clone(),
        (Some(title), _) => humanize_task_ids(title, domain),
        _ => own.as_ref().map(|(subject, _)| subject.clone()).unwrap_or_else(|| humanize_task_ids(&spec.need, domain)),
    };
    let title = match pr.filter(|_| own_pr(item).is_some()) {
        Some(pr) => live_pr(pr, context).and_then(|detail| detail.title.as_deref()).map(str::trim).filter(|title| !title.is_empty())
            .map_or_else(|| format!("{title} · {}", pr_name(pr)), str::to_owned),
        None => title,
    };
    let (mut need, why) = match own {
        Some((need, why)) if spec.title.is_none() => (need, Some(why)),
        Some((_, why)) if automatic => (short_request(spec.kind, lang).into(), Some(why)),
        Some((_, why)) => (humanize_task_ids(&spec.need, domain), Some(why)),
        None => (
            if automatic && spec.title.is_some() { short_request(spec.kind, lang).into() } else { humanize_task_ids(&spec.need, domain) },
            Some(humanize_task_ids(spec.why.trim(), domain)).filter(|why| !why.is_empty()),
        ),
    };
    let plan = interaction.filter(|interaction| is_plan(interaction, domain));
    let said_by_result = plan.filter(|interaction| proposed_plan(interaction).is_some()).and_then(|_| why.clone());
    let brief = plan.and_then(|interaction| {
        let summary = super::specs::plan_summary(interaction, context);
        match &said_by_result {
            Some(said) => Some(match plan_told(interaction, summary).filter(|told| told != said) {
                Some(told) => format!("{said}\n\n{told}"),
                None => said.clone(),
            }),
            None => plan_brief(interaction, summary),
        }
    });
    let status = uncheckable_why(item, context)
        .or_else(|| interaction.and_then(|i| waiting_reply(item, i, context)))
        .or_else(|| unanswered_message_line(item, context));
    let opened_why = plan.map(|_| [status.clone(), said_by_result].into_iter().flatten().collect::<Vec<_>>().join("\n\n"));
    let why = brief.or(why);
    let why = match status {
        Some(reply) => Some(why.map_or_else(|| reply.clone(), |why| format!("{reply}\n\n{why}"))),
        None => why,
    };
    if let Some(worded) = interaction.and_then(|interaction| need_of_type(interaction, domain, lang)) {
        need = worded.into();
    }
    if spec.title.is_some()
        && let Some(hold) = interaction.and_then(|interaction| domain.holds.get(&interaction.id))
    {
        need = match hold {
            Hold::Plan => t!(lang, "Review the plan", "Revisa el plan").into(),
            _ => short_request(spec.kind, lang).into(),
        };
    }
    if ordered.is_some() {
        need = title.clone();
    }
    let mut card = Card {
        id: public_id(item).into(),
        kind: Some(spec.kind),
        need: Some(need.clone()),
        title_is_separate: spec.title.is_some() && ordered.is_none(),
        why: why.clone(),
        chosen: plan.and_then(|interaction| chosen_line(interaction, lang))
            .or_else(|| interaction.and_then(|interaction| step_count(interaction, lang))),
        opened_why,
        meta: match ordered {
            Some(interaction) => subject_line(item, interaction, context),
            None => meta_line(item, interaction, context),
        },
        content_row: content_row(item, interaction, context),
        blocks,
        blocked_by,
        reply: None,
        more: vec![],
        link: Some(Link::View { key: card_key(item) }),
        icon: kind_icon(spec.kind, carries),
        eyebrow: Some(Label { text: eyebrow_text, tone: kind_tone(spec.kind, item.pending), elapsed: None }),
        title,
        subtitle: why,
        badges: ordered.map(|interaction| origin(interaction, context)).into_iter().collect(),
        context: context_lines(item, context),
        timestamps,
        state: state_label(item, interaction, context).filter(|_| plan.is_none() || item.task_id.is_none()),
        detail: if included { Detail::Included } else { Detail::Reference },
        body: None,
        attachments: vec![],
        actions: vec![],
        form: None,
    };
    if plan.is_some() {
        card.meta = card.meta.take().and_then(|meta| unrepeated_meta(meta, item, &card.title, context));
    }
    if let Some(tasks) = interaction.and_then(|interaction| listed_tasks(interaction, domain)) {
        card.meta = None;
        card.context = vec![];
        let blocked = Label { text: tf!(lang, "Blocks {count} tasks", "Bloquea {count} tareas", count = tasks.len()), tone: Tone::Warning, elapsed: None };
        card.state = card.state.take().map(|_| blocked);
    }
    // implements: task-screens/finished-request-card
    if interaction.is_some_and(|i| i.system_card == Some(SystemCard::RequestDone)) {
        card.meta = card.meta.take().filter(|meta| !card.title.contains(meta.as_str()));
    }
    if !included {
        return Ok(card);
    }
    if context.client == Client::Mac && ordered.is_some_and(|interaction| domain.holds.get(&interaction.id) == Some(&Hold::Permission)) {
        card.content_row = None;
    }
    card.attachments = attachment_refs(interaction, &context.live.image_digests);
    if interaction.is_some_and(|i| !i.withdrawn && matches!(i.payload, InteractionPayload::Question { answer: None, .. })) {
        card.form = spec.form.clone();
        if let Some(interaction) = interaction.filter(|i| i.system_card == Some(SystemCard::DiscardWorktrees))
            && let Some(own) = alondra_domain_model::discard_worktrees::DiscardWorktrees::from_body(&interaction.body)
        {
            card.form = own.form(context.lang);
        }
    }
    if let Some(pr) = pr {
        let own_title = live_pr(pr, context).and_then(|detail| detail.title.as_deref()).map(str::trim).filter(|title| !title.is_empty());
        if let Some(title) = own_title.filter(|_| spec.title.is_none()) {
            card.title = title.into();
        }
        card.meta = Some(pr_meta(pr, context));
    }
    let (mut visible, mut more) = actions(item, interaction, context)?;
    visible.extend(interaction.and_then(|interaction| super::specs::card_link(interaction, context)));
    let changes = visible.iter().position(|action| ActionId::parse(&action.id).is_ok_and(|id| id.verb == Verb::Changes))
        .map(|at| visible.remove(at))
        .filter(|changes| changes.enabled);
    let uncheckable = uncheckable_pr(item, context).is_some();
    if !uncheckable {
        more.extend(extra_actions(item, interaction, context));
    }
    let edit_waits = interaction.and_then(|interaction| edit_block(interaction, context));
    visible.retain(|action| action.enabled || action.disabled_reason.is_some()
        && (ActionId::parse(&action.id).is_ok_and(|id| id.verb == Verb::Merge) || action.disabled_reason == edit_waits));
    more.retain(|action| action.enabled);
    if visible.len() > VISIBLE_ACTIONS {
        let rest = visible.split_off(VISIBLE_ACTIONS);
        more.splice(0..0, rest);
    }
    if more.len() == 1 {
        visible.append(&mut more);
    }
    let mut reply = match changes {
        Some(mut changes) => {
            changes.key = (context.client != Client::Ios).then(|| "r".into());
            changes.enabled = interaction.is_some_and(|interaction| !interaction.withdrawn);
            Some(changes)
        }
        None if uncheckable => None,
        None => reply_action(item, interaction, context),
    };
    if context.client != Client::Ios {
        let held = interaction.and_then(|interaction| context.domain.holds.get(&interaction.id)).is_some_and(|hold| *hold != Hold::Question);
        let field_first = item.card.kind == CardKind::Provide && !held
            && reply.as_ref().is_some_and(|reply| ActionId::parse(&reply.id).is_ok_and(|id| id.verb == Verb::Reply));
        if field_first && let Some(reply) = reply.as_mut() {
            reply.key = Some("1".into());
        }
        let options = visible.iter_mut().chain(more.iter_mut()).filter(|action| action.key.is_none() && action.enabled);
        for (action, n) in options.zip((if field_first { 2 } else { 1 })..=9) {
            action.key = Some(n.to_string());
        }
    }
    let settles = |mut action: Action| {
        action.resolves_card = ActionId::parse(&action.id).is_ok_and(|id| super::resolves_card(context.domain, &id));
        if ordered.is_some() && action.option_id.is_some() {
            let description = action.description.take();
            let mut action = painted(action, false);
            action.description = description;
            return action;
        }
        painted(action, item.card.kind == CardKind::Authorize)
    };
    card.reply = reply.map(settles).and_then(CardAction::usable);
    card.actions = visible.into_iter().map(settles).filter_map(CardAction::offered).collect();
    card.more = more.into_iter().map(settles).filter_map(CardAction::usable).collect();
    Ok(card)
}

/// How a card's button reads is settled here, once, for every client: red only when its style is
/// destructive, and words under it only for «Allow always» and «Allow in this task», which say
/// exactly what stops asking, for the menu that asks before taking a card as good with requested changes not sent, and for a merge whose repository does not allow the method set in Settings.
fn painted(mut action: Action, authorization: bool) -> Action {
    action.role = Some(match (action.style, action.role) {
        (Style::Destructive, _) => Role::Risk,
        (_, Some(Role::Advance)) | (Style::Primary, _) => Role::Advance,
        _ => Role::Neutral,
    });
    let verb = ActionId::parse(&action.id).ok().map(|id| id.verb);
    let merge = verb == Some(Verb::Merge);
    let asks_before_taking = verb == Some(Verb::Accept) && action.presentation == Presentation::Menu;
    if !merge && !asks_before_taking && !(authorization && action.option_id.as_deref().is_some_and(|id| id == Hold::ALWAYS || id == Hold::FOR_TASK)) {
        action.description = None;
    }
    action
}

/// An image by what its content is (`image_digests`) or by the extension of its stored file or of
/// its name, so the apps preview it whatever the name says.
fn attachment_kind(name: &str, reference: &str, holds_image: bool) -> AttachmentKind {
    if holds_image {
        return AttachmentKind::Image;
    }
    for source in [reference, name] {
        let Some((_, extension)) = source.rsplit_once('.') else { continue };
        let extension = extension.to_ascii_lowercase();
        if alondra_core::markdown::images::EXTENSIONS.contains(&extension.as_str()) {
            return AttachmentKind::Image;
        }
        if matches!(extension.as_str(), "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "mpeg" | "mpg") {
            return AttachmentKind::Video;
        }
        if matches!(extension.as_str(), "txt" | "md" | "markdown" | "log" | "csv" | "tsv" | "json" | "yaml" | "yml" | "xml" | "html" | "css" | "rs" | "swift" | "py" | "js" | "ts" | "sh") {
            return AttachmentKind::Text;
        }
    }
    AttachmentKind::Binary
}

fn attachment_refs(interaction: Option<&Interaction>, image_digests: &[String]) -> Vec<Attachment> {
    interaction
        .map(|interaction| {
            interaction
                .attachments
                .iter()
                .map(|a| Attachment {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    kind: attachment_kind(&a.name, &a.content_reference, image_digests.contains(&a.content_digest)),
                    size: a.bytes,
                    digest: Some(a.content_digest.clone()),
                    fetch: format!("/interactions/{}/attachments/{}/content",
                        alondra_core::id::path_segment(&interaction.id.0), alondra_core::id::path_segment(&a.id)),
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// The one line of content
// ---------------------------------------------------------------------------------------------

fn content_row(item: &InboxItem, interaction: Option<&Interaction>, context: &RenderContext<'_>) -> Option<ContentRow> {
    let lang = context.lang;
    let domain = context.domain;
    let interaction = interaction?;
    if says_it_all(interaction) {
        return None;
    }
    if let Some(destination) = &interaction.card.secret_destination {
        return Some(ContentRow {
            kind: "secret".into(),
            icon: Icon::Document,
            label: t!(lang, "Saved to", "Se guarda en").into(),
            summary: tf!(lang, "{variable} in {file}, never in the chat", "{variable} en {file}, nunca en el chat",
                variable = destination.variable, file = destination.file),
            more_count: 0,
        });
    }
    if let Some(command) = super::permission_card::command(interaction, domain) {
        return Some(ContentRow { kind: "command".into(), icon: Icon::Action,
            label: t!(lang, "Command", "Comando").into(), summary: clip(command, 60), more_count: 0 });
    }
    let attachments = interaction.attachments.len();
    let pr = card_pr(item, interaction, domain);
    let live = pr.and_then(|pr| context.live.pull_requests.iter().find(|detail| detail.id == pr.id.0));
    let shown = match start_problem_card(interaction, domain, lang).and_then(|card| card.content) {
        Some(own) => Some(std::borrow::Cow::Owned(own)),
        None => front_content(interaction),
    };
    let (kind, summary_text, others) = match shown.as_deref() {
        Some(content) => {
            let worded = spec_change_card(interaction, domain, lang).and_then(|card| card.content).and_then(|own| own.summary).or_else(|| content.summary.clone());
            let agent = worded.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(|text| clip(text, 60));
            let derived = match content.kind {
                DomainContent::Diff if pr.is_some() => return None,
                DomainContent::Document if reviewed_revision(interaction).is_some() => {
                    Some(document_summary(interaction, domain, lang)).filter(|title| !title.is_empty())
                }
                DomainContent::Options => payload_options(interaction).map(|n| summary::options(lang, n)),
                DomainContent::Attachments => Some(summary::attachments(lang, attachments)),
                _ => summary::of_content(lang, content),
            };
            let text = agent.or(derived).or_else(|| summary::of_content(lang, content));
            let others = if content.kind == DomainContent::Attachments { 0 } else { attachments };
            (content.kind, text.unwrap_or_default(), others)
        }
        None if pr.is_some() && attachments == 0 => return None,
        None if pr.is_some() => (DomainContent::Attachments, summary::attachments(lang, attachments), 0),
        None if reviewed_revision(interaction).is_some() => {
            (DomainContent::Document, document_summary(interaction, domain, lang), attachments)
        }
        None if attachments > 0 => (DomainContent::Attachments, summary::attachments(lang, attachments), 0),
        None => return None,
    };
    let icon = match kind {
        DomainContent::Diff => Icon::PullRequest,
        DomainContent::Document | DomainContent::Plan => Icon::Document,
        DomainContent::Attachments => Icon::Attachment,
        DomainContent::Steps => Icon::Check,
        DomainContent::Diagnosis => Icon::Warning,
        DomainContent::Command => Icon::Action,
        DomainContent::Report | DomainContent::Options => Icon::Notice,
    };
    Some(ContentRow {
        kind: summary::kind_name(kind).into(),
        icon,
        label: summary::label(lang, kind).into(),
        summary: summary_text,
        more_count: others as u32,
    })
}

fn payload_options(interaction: &Interaction) -> Option<usize> {
    match &interaction.payload {
        InteractionPayload::Question { options, .. } | InteractionPayload::ActionRequest { options, .. } => Some(options.len()),
        _ => None,
    }
}

fn document_summary(interaction: &Interaction, domain: &DomainState, lang: Lang) -> String {
    let _ = lang;
    targets_of(interaction)
        .iter()
        .find_map(|target| match target {
            DeliveryTarget::DocumentRevision { document_id, .. } => domain.documents.get(document_id).map(|d| d.title.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------------------------

fn action_id(verb: Verb, subject: &str, revision: u64, extra: Option<String>) -> Option<ActionId> {
    match ActionId::new(verb, subject, revision, extra) {
        Ok(id) => Some(id),
        Err(_) => {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "Alondra omitted an action with an invalid identifier ({verb:?})");
            None
        }
    }
}

pub(super) use alondra_view_model::components::button;

fn with_availability(mut action: Action, available: Option<&AvailableAction>, _lang: Lang) -> Action {
    action.enabled = available.is_some_and(|available| available.enabled);
    action
}

fn text_input(placeholder: &str, required: bool) -> Input {
    Input::Text { placeholder: placeholder.into(), required, multiline: true, secret: false }
}

/// The buttons the card shows (the rest go behind "More"), then the ones that always go there.
fn actions(
    item: &InboxItem,
    interaction: Option<&Interaction>,
    context: &RenderContext<'_>,
) -> Result<(Vec<Action>, Vec<Action>), BuildError> {
    let Some(interaction) = interaction else { return Ok((vec![], vec![])) };
    let find = |kind: &str| item.available_actions.iter().find(|action| action.kind == kind);
    Ok(match &interaction.payload {
        InteractionPayload::Information { .. } => (mark_read(item, interaction, find("mark_read"), context), vec![]),
        InteractionPayload::Question { .. } | InteractionPayload::ActionRequest { .. } => {
            answer_actions(item, interaction, find("answer_question"), context)
        }
        InteractionPayload::Delivery { .. } => delivery_actions(item, interaction, context),
    })
}

fn mark_read(
    item: &InboxItem,
    interaction: &Interaction,
    available: Option<&AvailableAction>,
    context: &RenderContext<'_>,
) -> Vec<Action> {
    let lang = context.lang;
    let Some(id) = action_id(Verb::Read, &interaction.id.0, interaction.revision, None) else { return vec![] };
    let label = if item.card.kind == CardKind::Know { t!(lang, "Seen", "Visto") } else { t!(lang, "Mark as read", "Leído") };
    let mut action = button(id.to_string(), label, Role::Neutral);
    action.stamp = Some(t!(lang, "Read", "Leída").into());
    vec![with_availability(action, available, lang)]
}

fn task_of<'a>(context: &'a RenderContext<'_>, interaction: &Interaction) -> Option<&'a Task> {
    match &interaction.scope {
        Scope::Task { task_id } => context.domain.tasks.get(task_id),
        Scope::Orchestrator { .. } => None,
    }
}

/// What an option reads in the user's language; Claude Code's own prompts keep their fixed answers.
fn held_option(hold: Hold, option: &QuestionOption, lang: Lang) -> String {
    let label = match (hold, hold.approves(&option.id)) {
        (Hold::Permission, true) => t!(lang, "Allow", "Permitir"),
        (Hold::Permission, false) if option.id == Hold::ALWAYS => t!(lang, "Allow always", "Permitir siempre"),
        (Hold::Permission, false) if option.id == Hold::FOR_TASK => t!(lang, "Allow in this task", "Permitir en esta tarea"),
        (Hold::Permission, false) => t!(lang, "Deny", "Denegar"),
        (Hold::Plan, true) => t!(lang, "Approve", "Aprobar"),
        (Hold::Plan, false) => t!(lang, "Request changes", "Pedir cambios"),
        (Hold::Elicitation, true) => t!(lang, "Accept", "Aceptar"),
        (Hold::Elicitation, false) => t!(lang, "Decline", "Rechazar"),
        (Hold::Question, _) => option.label.as_str(),
    };
    label.to_owned()
}

/// What the user chose, as the card showed it: the translated words of a held prompt or of an
/// option the system wrote, otherwise the label its author gave. Never the option's id.
pub fn answer_label(state: &DomainState, interaction: &Interaction, option: &QuestionOption, lang: Lang) -> String {
    match state.holds.get(&interaction.id).copied().filter(|hold| *hold != Hold::Question) {
        Some(Hold::Permission) if option.id == Hold::ALWAYS => interaction.card.allow_always.as_ref()
            .and_then(|offer| super::allow_always::chosen(offer, lang))
            .unwrap_or_else(|| held_option(Hold::Permission, option, lang)),
        Some(Hold::Permission) if option.id == Hold::FOR_TASK => interaction.card.allow_for_task.as_ref()
            .and_then(|offer| super::allow_for_task::chosen(offer, lang))
            .unwrap_or_else(|| held_option(Hold::Permission, option, lang)),
        Some(hold) => held_option(hold, option, lang),
        None => fixed_option_text(interaction, option, lang).0,
    }
}

/// The problem of Alondra's card for a task that cannot start by itself.
fn is_machine_card(interaction: &Interaction) -> bool {
    interaction.author == Author::System && matches!(interaction.system_card, Some(SystemCard::Machine))
}

/// One of Alondra's cards about a task's specs, worded in `lang` from what the task records.
fn spec_change_card(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<CardSpec> {
    if interaction.author != Author::System || !matches!(interaction.system_card, Some(SystemCard::SpecChange)) {
        return None;
    }
    let card = alondra_domain_model::spec_card::SpecCard::from_body(&interaction.body)?;
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let task = domain.tasks.get(task_id)?;
    Some(card.card(task, lang))
}

fn start_problem_of(interaction: &Interaction) -> Option<alondra_domain_model::StartProblem> {
    (interaction.author == Author::System && matches!(interaction.system_card, Some(SystemCard::StartProblem)))
        .then(|| alondra_domain_model::start_problem::from_body(&interaction.body))
        .flatten()
}

fn start_problem_headline(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    let problem = start_problem_of(interaction)?;
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    let dependency = match &problem {
        alondra_domain_model::StartProblem::DependencyCancelled { dependency } => domain.tasks.get(dependency).map(|task| task.title.as_str()),
        _ => None,
    };
    let why = start_problem_card(interaction, domain, lang)?.why;
    Some((alondra_domain_model::start_problem::headline(&problem, dependency, lang), why))
}

fn start_problem_card(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<CardSpec> {
    let problem = start_problem_of(interaction)?;
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let title = domain.tasks.get(task_id)?.title.as_str();
    let dependency = match &problem {
        alondra_domain_model::StartProblem::DependencyCancelled { dependency } => domain.tasks.get(dependency).map(|task| task.title.as_str()),
        _ => None,
    };
    Some(alondra_domain_model::start_problem::card(title, &problem, dependency, lang))
}

fn start_problem_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    start_problem_headline(interaction, domain, lang)
}

/// What one of Alondra's own cards asks and why, in the viewer's language; `None` for a card
/// someone worded.
pub(super) fn own_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    super::permission_card::text(interaction, domain, lang)
        .or_else(|| recovery_text(interaction, domain, lang))
        .or_else(|| model_change_not_applied_text(interaction, lang))
        .or_else(|| host_lost_text(interaction, domain, lang))
        .or_else(|| start_problem_text(interaction, domain, lang))
        .or_else(|| pace_text(interaction, domain, lang))
        .or_else(|| unheard_text(interaction, domain, lang))
        .or_else(|| turn_ended_text(interaction, domain, lang))
        .or_else(|| session_ended_text(interaction, domain, lang))
        .or_else(|| dropped_text(interaction, lang))
        .or_else(|| decision_cancelled_text(interaction, domain, lang))
        .or_else(|| provider_hold_text(interaction, domain, lang))
        .or_else(|| mcp_wait_text(interaction, domain, lang))
}

fn recovery_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System { return None; }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    match interaction.system_card.as_ref()? {
        SystemCard::LaunchProblem { .. } => Some((
            t!(lang, "Its scheduled run did not start", "No arrancó su ejecución programada").into(),
            t!(lang, "The next scheduled time is kept either way. Choose whether this run is tried again.", "La próxima fecha programada se conserva. Elige si esta ejecución se vuelve a intentar.").into(),
        )),
        SystemCard::PostMergeProblem => Some((
            t!(lang, "Is what was left after the merge done?", "¿Ha terminado lo que quedaba tras el merge?").into(),
            t!(lang, "Its PR is merged. It is not closed until you say.", "Su PR ya tiene el merge hecho. No se cierra hasta que lo digas.").into(),
        )),
        _ => None,
    }
}

fn model_change_not_applied_text(interaction: &Interaction, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System || !interaction.id.0.starts_with("native-model-change-selection-")
        || !matches!(interaction.payload, InteractionPayload::Information { .. }) { return None }
    let why = match interaction.body.as_str() {
        "native_code_cells_active" => t!(lang, "The current model is still running native code cells, so it stays. Choose your requested model again once they finish; account and session are unchanged.", "El modelo actual sigue ejecutando celdas nativas, así que se queda. Vuelve a elegir el modelo solicitado cuando terminen; la cuenta y la sesión no cambian."),
        "native_model_control_rejected" => t!(lang, "The native runtime refused the change, so the previous model is still active. Finish running cells or refresh the models, then choose your requested model again.", "El entorno nativo rechazó el cambio y sigue activo el modelo anterior. Termina las celdas o actualiza los modelos y vuelve a elegir el modelo solicitado."),
        _ => return None,
    };
    Some((t!(lang, "The model change was not applied", "No se aplicó el cambio de modelo").into(), why.into()))
}

/// How Alondra can sign in to the server an MCP wait's card waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum McpWay {
    /// Claude signs in to it: Connect opens the sign-in.
    SignIn,
    /// A claude.ai connector: it is connected on claude.ai, then connected again here.
    ClaudeAi,
    /// Turned off in Claude Code: only going on without it is left.
    Off,
}

fn mcp_way(interaction: &Interaction, domain: &DomainState) -> Option<(alondra_domain_model::McpServerKey, McpWay)> {
    let server = alondra_domain_model::McpServerKey::of_card(interaction)?;
    let Scope::Task { task_id } = &interaction.scope else { return Some((server, McpWay::SignIn)) };
    let reported = domain.mcp_server_of(task_id, &server);
    let way = match reported {
        Some(reported) if reported.status == alondra_domain_model::McpStatus::Disabled => McpWay::Off,
        Some(reported) if reported.source.as_deref() == Some("claudeai") || reported.transport.as_deref() == Some("claudeai-proxy") => McpWay::ClaudeAi,
        Some(_) => McpWay::SignIn,
        None if alondra_domain_model::McpServerKey::connect_of_card(interaction) == alondra_foundation::McpConnect::Connector => McpWay::ClaudeAi,
        None => McpWay::SignIn,
    };
    Some((server, way))
}

const MCP_TASKS_NAMED: usize = 3;

/// The tasks a card belongs to when they are too many to name in its text, so the opened card lists
/// them and no other part of it names one.
fn listed_tasks<'a>(interaction: &Interaction, domain: &'a DomainState) -> Option<Vec<&'a str>> {
    let (server, _) = mcp_way(interaction, domain)?;
    let tasks: Vec<&str> = domain.mcp_waiting_for(&server).iter().filter_map(|waiting| domain.tasks.get(&waiting.task)).map(|task| task.title.as_str()).collect();
    (tasks.len() > MCP_TASKS_NAMED).then_some(tasks)
}

/// The list of what the face of a card only counts, for its opened card.
fn counted_names(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<String> {
    if let Some(tasks) = listed_tasks(interaction, domain) {
        return Some(tasks.iter().map(|title| format!("- {title}")).collect::<Vec<_>>().join("\n"));
    }
    if interaction.author != Author::System {
        return None;
    }
    match interaction.system_card {
        Some(SystemCard::Machine) => alondra_core::machine_incident::MachineCard::from_body(&interaction.body)?.detail(lang),
        Some(SystemCard::OverPace { .. }) => alondra_core::usage::PaceCard::from_body(&interaction.body)?.detail(lang, CardSpec::WHY_MAX),
        Some(SystemCard::Inbox { about: InboxCard::PlanReviewProblem, .. }) => alondra_domain_model::PlanReviewProblem::from_body(&interaction.body)?.detail(lang),
        _ => None,
    }
}

/// The card of the tasks that wait for an MCP server, in the viewer's language: Waiting for You
/// shows one of them for every task that waits for the same server.
fn mcp_wait_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    let (server, way) = mcp_way(interaction, domain)?;
    let name = server.name.as_str();
    let tasks: Vec<&str> = domain.mcp_waiting_for(&server).iter().filter_map(|waiting| domain.tasks.get(&waiting.task)).map(|task| task.title.as_str()).collect();
    let waiting = tasks.len().max(1);
    let need = match waiting {
        1 => tf!(lang, "Sign in to {name}: a task waits for it", "Inicia sesión en {name}: espera una tarea"),
        _ => tf!(lang, "Sign in to {name}: {waiting} tasks wait for it", "Inicia sesión en {name}: esperan {waiting} tareas"),
    };
    let why = match way {
        McpWay::SignIn => tf!(lang,
            "Claude cannot use the MCP server {name} until you sign in. Connect opens the sign-in; once it is done, every waiting task goes on by itself.",
            "Claude no puede usar el servidor MCP {name} hasta que inicies sesión. Conectar abre el inicio de sesión; al terminar, las tareas que esperan siguen solas."),
        McpWay::ClaudeAi => tf!(lang,
            "{name} is a claude.ai connector. Connect opens it on claude.ai; once it is connected there, press Reconnect and every waiting task goes on.",
            "{name} es un conector de claude.ai. Conectar lo abre en claude.ai; cuando esté conectado allí, pulsa Reconectar y las tareas que esperan siguen."),
        McpWay::Off => tf!(lang,
            "{name} is turned off in Claude Code, so Alondra cannot sign in to it. Turn it on in Claude Code or go on without it.",
            "{name} está desactivado en Claude Code, así que Alondra no puede iniciar sesión. Actívalo en Claude Code o sigue sin él."),
    };
    let titles = |list: &[&str]| list.iter().map(|title| tf!(lang, "“{title}”", "«{title}»")).collect::<Vec<_>>();
    let who = match tasks.as_slice() {
        [] | [_] => String::new(),
        _ if tasks.len() > MCP_TASKS_NAMED => String::new(),
        [first @ .., last] => {
            let (first, last) = (titles(first).join(", "), titles(&[*last]).concat());
            tf!(lang, " Waiting: {first} and {last}.", " Esperan: {first} y {last}.")
        }
    };
    Some((clip(&need, CardSpec::NEED_MAX), format!("{why}{who}")))
}

/// Connect and Reconnect of an MCP wait's card: every client runs them itself, through the daemon,
/// and brings back where the browser came back to when it signs in on another device.
fn mcp_actions(interaction: &Interaction, context: &RenderContext<'_>) -> Vec<Action> {
    let Some((server, way)) = mcp_way(interaction, context.domain) else { return vec![] };
    if way == McpWay::Off {
        return vec![];
    }
    let lang = context.lang;
    let card = interaction.id.0.clone();
    let mut connect = local_action(t!(lang, "Connect", "Conectar"), "1", LocalLink::McpSignIn { card: card.clone(), server: server.name.clone() });
    connect.style = Style::Primary;
    connect.role = Some(Role::Advance);
    let mut reconnect = local_action(t!(lang, "Reconnect", "Reconectar"), "2", LocalLink::McpReconnect { card });
    if context.client == Client::Tui {
        connect.description = Some(t!(lang, "Opens the sign-in in the browser", "Abre el inicio de sesión en el navegador").into());
        reconnect.description = Some(t!(lang, "The waiting tasks read their sign-in again", "Las tareas que esperan vuelven a leer su sesión").into());
    }
    vec![connect, reconnect]
}

/// The card of a task its provider holds, in the viewer's language: Waiting for You shows one of them
/// for every task that waits on the same hold. It says the same for every provider, with its name.
pub(crate) fn provider_hold_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    use alondra_domain_model::ProviderHold;
    if interaction.author != Author::System {
        return None;
    }
    let alondra_domain_model::HoldWait { hold, account, .. } = domain.provider_card_waits_for(interaction)?;
    let waiting = domain.claude_waiting(interaction).max(1);
    let provider = match &interaction.scope {
        Scope::Task { task_id } => domain.tasks.get(task_id).map(|task| task.provider).unwrap_or_default(),
        _ => alondra_core::accounts::Provider::Claude,
    };
    let sharing = domain.accounts.iter().filter(|status| status.provider == provider).count() > 1;
    let status = account.as_ref().filter(|_| sharing)
        .map(|account| domain.accounts.iter().find(|status| status.provider == provider && status.id == *account).cloned().unwrap_or_else(|| alondra_core::accounts::AccountStatus { antigravity: None,
            provider, id: account.clone(), name: account.to_string(), state: alondra_core::accounts::AccountState::SignedOut, native_identity: None, email: None, plan: None,
            billing: alondra_core::accounts::AccountBilling::default(), sign_ins: 0, profile: None,
        }));
    let named = status.as_ref().map(|status| status.name.clone());
    let sign_in = status.as_ref().map_or_else(|| super::accounts::sign_in_hint(provider, None, lang), |status| super::accounts::account_sign_in_hint(status, lang));
    let account_name = account.as_ref().and_then(|account| domain.accounts.iter().find(|status| status.provider == provider && status.id == *account)).map(|status| status.name.clone()).or_else(|| named.clone());
    let name = super::accounts::provider_name(provider);
    let (detail, said) = match &interaction.system_card {
        Some(alondra_domain_model::SystemCard::ClaudeOutage { detail, said, .. }) => (detail.as_deref(), said.as_deref().map(|said| clip(said, OUTAGE_SAID_MAX))),
        _ => (None, None),
    };
    let unreachable = alondra_domain_model::unreachable_api(detail);
    let need = match (hold, waiting, &named) {
        (ProviderHold::SignedOut, _, None) => tf!(lang, "Sign in to {name} outside Alondra", "Inicia sesión en {name} fuera de Alondra"),
        (ProviderHold::SignedOut, _, Some(account)) => tf!(lang, "Sign in to the {name} account {account} on the Mac", "Inicia sesión en la cuenta de {name} {account} en el Mac"),
        (ProviderHold::Outage, 1, _) if unreachable => tf!(lang, "This Mac cannot reach {name}'s API: a task waits", "Este Mac no llega a la API de {name}: una tarea espera"),
        (ProviderHold::Outage, _, _) if unreachable => tf!(lang, "This Mac cannot reach {name}'s API: {waiting} tasks wait", "Este Mac no llega a la API de {name}: esperan {waiting} tareas"),
        (ProviderHold::Outage, 1, _) => tf!(lang, "{name}'s API is failing: a task waits", "La API de {name} falla: una tarea espera"),
        (ProviderHold::Outage, _, _) => tf!(lang, "{name}'s API is failing: {waiting} tasks wait", "La API de {name} falla: esperan {waiting} tareas"),
        (ProviderHold::Usage, 1, None) => tf!(lang, "{name}'s usage limit is reached: a task waits", "Se agotó el límite de uso de {name}: una tarea espera"),
        (ProviderHold::Usage, _, None) => tf!(lang, "{name}'s usage limit is reached: {waiting} tasks wait", "Se agotó el límite de uso de {name}: esperan {waiting} tareas"),
        (ProviderHold::Usage, 1, Some(account)) => tf!(lang, "The {name} account {account} reached its limit: a task waits", "La cuenta de {name} {account} agotó su límite: una tarea espera"),
        (ProviderHold::Usage, _, Some(account)) => tf!(lang, "The {name} account {account} reached its limit: {waiting} tasks wait", "La cuenta de {name} {account} agotó su límite: esperan {waiting} tareas"),
    };
    let how = tf!(lang, "{sign_in}, then press I signed in.", "{sign_in}; luego pulsa Ya he iniciado sesión.");
    let refused_key = account.as_ref().filter(|_| hold == ProviderHold::SignedOut)
        .and_then(|account| domain.accounts.iter().find(|status| status.provider == provider && status.id == *account))
        .filter(|status| status.antigravity.as_ref().is_some_and(|antigravity| antigravity.key_refused));
    let why = match (hold, waiting, &named) {
        (ProviderHold::SignedOut, 1, None) => format!("{} {how}", tf!(lang, "The {name} sign-in expired and a task waits.", "La sesión de {name} caducó y una tarea espera.")),
        (ProviderHold::SignedOut, _, None) => format!("{} {how}", tf!(lang, "The {name} sign-in expired and {waiting} tasks wait.", "La sesión de {name} caducó y esperan {waiting} tareas.")),
        (ProviderHold::SignedOut, 1, Some(account)) => format!("{} {how}", tf!(lang, "The sign-in of {account} expired and a task waits. No new work starts on it meanwhile.", "La sesión de {account} caducó y una tarea espera. Mientras, no empieza trabajo nuevo en ella.")),
        (ProviderHold::SignedOut, _, Some(account)) => format!("{} {how}", tf!(lang, "The sign-in of {account} expired and {waiting} tasks wait. No new work starts on it meanwhile.", "La sesión de {account} caducó y esperan {waiting} tareas. Mientras, no empieza trabajo nuevo en ella.")),
        (ProviderHold::Outage, _, _) => {
            let quoted = said.map(|said| tf!(lang, "{name} says: “{said}”. ", "{name} dice: «{said}». ")).unwrap_or_default();
            let cause = if unreachable {
                t!(lang, "Check this Mac's internet connection and DNS.", "Revisa la conexión a internet y el DNS de este Mac.")
            } else {
                t!(lang, "It failed again when Alondra retried it.", "Volvió a fallar cuando Alondra lo reintentó.")
            };
            let retry = tf!(lang, "Alondra tries one task again every 2 minutes; when {name} answers, every waiting task goes on.",
                "Alondra prueba una tarea cada 2 minutos; cuando {name} responda, siguen todas.");
            format!("{quoted}{cause} {retry}")
        }
        (ProviderHold::Usage, _, _) => usage_hold_why(provider, account_name.as_deref(), sharing, lang),
    };
    let why = refused_key.map_or(why, |status| refused_key_why(status, waiting, lang));
    Some((clip(&need, CardSpec::NEED_MAX), why))
}

/// What the card of an account whose own key Google refused asks: another key, since signing in
/// again changes nothing.
fn refused_key_why(account: &alondra_core::accounts::AccountStatus, waiting: usize, lang: Lang) -> String {
    let (name, hint) = (super::accounts::name(account, lang), alondra_view_model::accounts::key_hint(account, lang));
    let refused = if waiting == 1 {
        tf!(lang, "Google refused the key of {name} and a task waits.", "Google rechazó la clave de {name} y una tarea espera.")
    } else {
        tf!(lang, "Google refused the key of {name} and {waiting} tasks wait.", "Google rechazó la clave de {name} y esperan {waiting} tareas.")
    };
    tf!(lang, "{refused} {hint}, then press I signed in.", "{refused} {hint}; luego pulsa Ya he iniciado sesión.")
}

/// What the card of a usage limit waits for; it names the account when the Mac has more than one
/// of that provider.
fn usage_hold_why(provider: alondra_core::accounts::Provider, account: Option<&str>, sharing: bool, lang: Lang) -> String {
    let provider = super::accounts::provider_name(provider);
    let who = match account.filter(|_| sharing) {
        Some(account) => format!("{provider} ({account})"),
        None => provider.to_string(),
    };
    tf!(lang,
        "The tasks that run through {who} wait until the limit resets or the usage meter shows the account has room again. Alondra tries one then; when {provider} answers, every waiting task goes on.",
        "Las tareas que van por {who} esperan a que se reinicie el límite o a que el medidor de uso diga que la cuenta vuelve a tener margen. Entonces Alondra prueba una; cuando {provider} responda, siguen todas.")
}

/// Most characters of Claude Code's words an outage card quotes.
const OUTAGE_SAID_MAX: usize = 200;

/// What a refused Claude API request needs, in the viewer's language.
fn api_refusal_text(error: &str, lang: Lang) -> &'static str {
    match error {
        "authentication_failed" => t!(lang, "the Claude account refuses this request", "la cuenta de Claude rechaza esta petición"),
        "oauth_org_not_allowed" => t!(lang, "the Claude organization does not allow Claude Code", "la organización de Claude no permite Claude Code"),
        "account_on_hold" => t!(lang, "the Claude account is on hold", "la cuenta de Claude está suspendida"),
        "verification_required" => t!(lang, "the Claude account needs verifying", "la cuenta de Claude necesita verificarse"),
        "billing_error" => t!(lang, "the Claude account has a billing problem", "la cuenta de Claude tiene un problema de facturación"),
        "cloud_credential_error" => t!(lang, "Claude Code's cloud credentials fail", "fallan las credenciales en la nube de Claude Code"),
        "model_not_found" => t!(lang, "Claude Code's model is not available", "el modelo de Claude Code no está disponible"),
        "invalid_request" => t!(lang, "the Claude API refuses Claude Code's request", "la API de Claude rechaza la petición de Claude Code"),
        _ => t!(lang, "the Claude API refuses its request", "la API de Claude rechaza su petición"),
    }
}

/// What a node said last, when the card holds its words: the task's row shows them.
pub(super) fn node_words(interaction: &Interaction) -> Option<&str> {
    (matches!(interaction.system_card, Some(SystemCard::Unheard)) && interaction.body.trim() != interaction.card.need.trim())
        .then_some(interaction.card.why.trim())
}

/// The card with the last words of a node whose turn ended with nothing for the user, in the
/// viewer's language.
fn unheard_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if !matches!(interaction.system_card, Some(SystemCard::Unheard)) {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    let silent = interaction.body.trim() == interaction.card.need.trim();
    if !silent {
        let need = t!(lang, "Stopped and wrote to you", "Se ha parado y te escribe").into();
        return Some((need, interaction.card.why.clone()));
    }
    Some((t!(lang, "Stopped without a word", "Se ha parado sin decir nada").into(), t!(lang,
        "It ended without delivering anything or asking you. Answer it, or write to it, and it goes on.",
        "Terminó sin entregar nada ni preguntarte. Respóndele o escríbele y sigue.").into()))
}

/// The card that asks how a task goes on when Claude stopped waiting for the decision it asked
/// for and nothing else explains its next step, in the viewer's language.
fn decision_cancelled_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System || !matches!(interaction.system_card, Some(SystemCard::DecisionCancelled)) {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    Some((t!(lang, "Stopped waiting for your decision: tell it how to go on", "Dejó de esperar tu decisión: dile cómo seguir").into(), t!(lang,
        "Claude Code closed the question it had put to you, so the task does not move. Write what to do, let it carry on or cancel it.",
        "Claude Code cerró la pregunta que te había hecho, así que la tarea no avanza. Escríbele qué hacer, que siga o cancélala.").into()))
}

/// The card that asks how a task goes on when its SDK turn ended with nothing that explains its
/// next step, in the viewer's language.
fn turn_ended_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System || !matches!(interaction.system_card, Some(SystemCard::TurnEnded)) {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    if alondra_domain_model::is_stopped_card(interaction) {
        return Some((t!(lang, "Stopped several times and waits for your choice", "Se ha parado varias veces y espera que elijas").into(), t!(lang,
            "Its turn kept ending without a result or a question, so Alondra stopped it. Nothing is cancelled or delivered until you choose.",
            "Terminó su turno sin resultado ni pregunta una y otra vez, y Alondra la ha detenido. No se cancela ni se entrega nada hasta que elijas.").into()));
    }
    if interaction.card.why == alondra_domain_model::REFUSED_WHY {
        let refusal = alondra_domain_model::REFUSALS.into_iter().find(|error| interaction.card.effective_title().ends_with(alondra_domain_model::api_refusal(error)))
            .map_or(t!(lang, "Claude Code cannot use the Claude API", "Claude Code no puede usar la API de Claude"), |error| api_refusal_text(error, lang));
        let need = tf!(lang, "Stopped: {refusal}", "Se ha parado: {refusal}");
        return Some((need, t!(lang,
            "It stays like this until you fix it outside Alondra. Then tell it to go on, or cancel it.",
            "No avanzará hasta que lo arregles fuera de Alondra. Después dile que siga, o cancélala.").into()));
    }
    if interaction.card.why == alondra_domain_model::INTERRUPTED_WHY {
        return Some(interrupted_text(lang));
    }
    if interaction.card.why == alondra_domain_model::NATIVE_REQUEST_REJECTED_WHY {
        return Some((t!(lang, "Codex rejected this task's request: check it before continuing", "Codex rechazó la solicitud de esta tarea: revísala antes de continuar").into(), t!(lang,
            "Check the selected model, reasoning effort and input before explicitly continuing on this account or cancelling. A listed model is not proof that this request will be accepted.",
            "Revisa el modelo, el esfuerzo de razonamiento y la entrada antes de continuar expresamente con esta cuenta o cancelar. Que un modelo figure en la lista no demuestra que esta solicitud vaya a aceptarse.").into()));
    }
    if interaction.card.why == alondra_domain_model::NATIVE_CONTEXT_EXCEEDED_WHY {
        return Some((t!(lang, "This request exceeds the Codex model's context window", "Esta solicitud supera la ventana de contexto del modelo de Codex").into(), t!(lang,
            "Compact this session or reduce the next input before explicitly continuing. Model changes use this node's supported controls on the same account.",
            "Compacta esta sesión o reduce la siguiente entrada antes de continuar expresamente. Los cambios de modelo usan los controles compatibles de este nodo con la misma cuenta.").into()));
    }
    if interaction.card.why == alondra_domain_model::NATIVE_CUT_AGAIN_WHY {
        return Some((t!(lang, "Codex cut the turn 3 times", "Codex ha cortado el turno 3 veces").into(), t!(lang,
            "Codex stopped this task's turn by itself 3 times in 10 minutes without saying why, after Alondra sent it on twice.",
            "Codex ha parado el turno de esta tarea por su cuenta 3 veces en 10 minutos sin decir por qué, después de que Alondra lo reanudara dos veces.").into()));
    }
    if interaction.card.why == alondra_domain_model::NATIVE_KEEPS_FAILING_WHY {
        return Some((t!(lang, "Codex keeps failing", "Codex sigue fallando").into(), t!(lang,
            "Codex's servers or the connection to them kept failing, after Alondra tried this task's turn again 5 times.",
            "Los servidores de Codex o la conexión con ellos han seguido fallando, después de que Alondra reintentara el turno de esta tarea 5 veces.").into()));
    }
    if interaction.card.why == alondra_domain_model::NATIVE_FAILED_WHY {
        return Some((t!(lang, "Codex's turn ended with an error: tell it how to go on", "El turno de Codex terminó con un error: dile cómo seguir").into(), t!(lang,
            "The task does not move until you answer. Write what to do next, or cancel it.",
            "La tarea no avanza hasta que respondas. Escríbele qué hacer después o cancélala.").into()));
    }
    if interaction.card.why == alondra_domain_model::FAILED_WHY {
        return Some((t!(lang, "Claude's turn ended with an error: tell it how to go on", "El turno de Claude terminó con un error: dile cómo seguir").into(), t!(lang,
            "The task does not move until you answer. Write what to do next, or cancel it.",
            "La tarea no avanza hasta que respondas. Escríbele qué hacer después o cancélala.").into()));
    }
    if interaction.card.why == alondra_domain_model::TURN_ENDED_TWICE_WHY {
        return Some((t!(lang, "Ended two turns without delivering or asking: what next?", "Acabó dos turnos sin entregar ni preguntar: ¿cómo sigue?").into(), t!(lang,
            "Alondra warned it after the first one and the next ended the same way. Tell it what to do, or cancel the task.",
            "Alondra le avisó tras el primero y el siguiente acabó igual. Dile qué hacer o cancela la tarea.").into()));
    }
    Some((t!(lang, "Stopped without delivering or asking: tell it how to go on", "Paró sin entregar ni preguntar: dile cómo seguir").into(), t!(lang,
        "Nothing says what it does next, so the task does not move until you tell it.",
        "Terminó sin decir qué hace después. La tarea no avanza hasta que decidas.").into()))
}

/// Whether the card's message already says all of it: the stored detail would say it again.
fn says_it_all(interaction: &Interaction) -> bool {
    interaction.author == Author::System
        && (matches!(&interaction.payload, InteractionPayload::Question { options, .. }
            if options.iter().any(|option| option.id == alondra_domain_model::RETAKE))
            || matches!(interaction.system_card, Some(SystemCard::StuckProblem | SystemCard::ToolsBlocked)))
}

/// The cards of a task Alondra cannot give a host by trying again: the cause, in the viewer's
/// language, and the way out each offers.
fn unretryable_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    match &interaction.system_card {
        Some(SystemCard::SessionNeverStarts { account }) => {
            let need = t!(lang, "Claude does not start even in a new session", "Claude no arranca ni en una sesión nueva").into();
            let mut why = tf!(lang, "It failed 4 times in a row on the account “{account}”, with all its context, so the task does not move.",
                "Falló 4 veces seguidas en la cuenta «{account}», con todo su contexto, así que la tarea no avanza.");
            let can_move = matches!(&interaction.payload, InteractionPayload::Question { options, .. } if options.iter().any(|option| option.id.starts_with(alondra_domain_model::MOVE_TO_PREFIX)));
            if !can_move {
                why.push(' ');
                why.push_str(t!(lang, "Sign in to another Claude account to be able to move it to it.", "Inicia sesión en otra cuenta de Claude para poder pasarla a ella."));
            }
            Some((need, why))
        }
        Some(SystemCard::NewSessionCancelled) => {
            let need = t!(lang, "A new session could not be started", "No se pudo empezar una sesión nueva").into();
            let mut why = t!(lang, "The earlier one cannot open and the new one was cancelled before it began; the technical detail says why.",
                "La anterior no se puede abrir y la nueva se canceló antes de empezar; el porqué está en el detalle técnico.").to_owned();
            let can_move = matches!(&interaction.payload, InteractionPayload::Question { options, .. } if options.iter().any(|option| option.id.starts_with(alondra_domain_model::MOVE_TO_PREFIX)));
            if !can_move {
                why.push(' ');
                why.push_str(t!(lang, "Sign in to another Claude account to be able to move it to it.", "Inicia sesión en otra cuenta de Claude para poder pasarla a ella."));
            }
            Some((need, why))
        }
        Some(SystemCard::LaunchRefusedAnew { cause }) => {
            let need = t!(lang, "It does not start even in a new session", "No arranca ni en una sesión nueva").into();
            let mut why = match cause {
                alondra_domain_model::RefusedLaunchCause::StartupDataTooLarge => t!(lang,
                    "The data it starts with is over the 256 KB limit, and starting a new session did not fix it.",
                    "Los datos con los que arranca superan el límite de 256 KB, y empezar una sesión nueva no lo arregló."),
                alondra_domain_model::RefusedLaunchCause::StartupDataEmpty => t!(lang,
                    "The data it starts with is empty, and starting a new session did not fix it.",
                    "Los datos con los que arranca están vacíos, y empezar una sesión nueva no lo arregló."),
            }.to_owned();
            let can_move = matches!(&interaction.payload, InteractionPayload::Question { options, .. } if options.iter().any(|option| option.id.starts_with(alondra_domain_model::MOVE_TO_PREFIX)));
            if !can_move {
                let provider = crate::accounts::provider_name(domain.tasks.get(task_id)?.provider);
                why.push(' ');
                why.push_str(&tf!(lang, "Sign in to another {provider} account to be able to move it to it.", "Inicia sesión en otra cuenta de {provider} para poder pasarla a ella."));
            }
            Some((need, why))
        }
        Some(SystemCard::ToolsBlocked) => {
            let need = t!(lang, "This Antigravity account does not let nodes use Alondra's tools", "Esta cuenta de Antigravity no deja a los nodos usar las herramientas de Alondra").into();
            let key = domain.task_account_key(task_id);
            let account = domain.accounts.iter().find(|account| account.provider == key.provider && account.id == key.account).map_or_else(String::new, |account| crate::accounts::name(account, lang));
            Some((need, tf!(lang, "On “{account}”, Antigravity ended a turn without starting them, so this task cannot deliver. Allow local MCP servers in your organization's settings, then try again.",
                "En «{account}», Antigravity acabó un turno sin arrancarlas, así que esta tarea no puede entregar. Permite los servidores MCP locales en los ajustes de tu organización y reinténtalo.")))
        }
        Some(SystemCard::WorktreeUnrecoverable) => {
            let need = t!(lang, "Its work folder was deleted and could not be recreated", "Su carpeta de trabajo se borró y no se pudo recrear").into();
            Some((need, t!(lang, "Without it the task cannot go on. The technical detail holds what Git answered.", "Sin esa carpeta la tarea no puede seguir. El detalle técnico dice lo que respondió Git.").into()))
        }
        _ => None,
    }
}

fn host_lost_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if let Some(text) = unretryable_text(interaction, domain, lang) {
        return Some(text);
    }
    let retake = matches!(&interaction.payload, InteractionPayload::Question { options, .. } if options.iter().any(|option| option.id == alondra_domain_model::RETAKE));
    if interaction.author != Author::System || !retake {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let task = domain.tasks.get(task_id)?;
    if matches!(interaction.system_card, Some(SystemCard::HostLost { signed_out: true })) {
        let provider = crate::accounts::provider_name(task.provider);
        return Some((tf!(lang, "Sign in to {provider} outside Alondra", "Inicia sesión en {provider} fuera de Alondra"), tf!(lang,
            "{provider} refused this task's account before taking its input: it is not signed in, or its key was refused. Sign in with the command Accounts shows for it, or set its key, then press Try again.",
            "{provider} rechazó la cuenta de esta tarea antes de recibir su entrada: no tiene la sesión iniciada o rechazó su clave. Inicia sesión con el comando que muestra Cuentas o pon su clave, y pulsa Reintentar.")));
    }
    Some((t!(lang, "Alondra could not resume its session", "Alondra no pudo retomar su sesión").into(), t!(lang,
        "Its session was cut and could not be opened again. Until you choose, the task does not move.",
        "Su sesión se cortó y no se pudo abrir otra vez. Mientras no elijas, la tarea no avanza.").into()))
}

/// The card about a message Claude will never read, in the viewer's language.
fn dropped_text(interaction: &Interaction, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System || !matches!(interaction.system_card, Some(SystemCard::Dropped)) {
        return None;
    }
    Some((t!(lang, "Claude didn't get to read your message", "Claude no llegó a leer tu mensaje").into(), t!(lang,
        "Claude Code finished or cancelled your message without reading it, so it will not act on it. Nothing is sent until you decide.",
        "Claude Code terminó o canceló tu mensaje sin leerlo, así que no hará nada con él. No se envía nada hasta que decidas.").into()))
}

/// The card of a turn the user stopped, by interrupting it or forcing it to stop.
fn interrupted_text(lang: Lang) -> (String, String) {
    (t!(lang, "You interrupted it: tell it how to go on", "La interrumpiste: dile cómo seguir").into(), t!(lang,
        "You stopped its turn, and nothing moves until you say: let it carry on, write what to do, or cancel the task.",
        "Paraste su turno y no avanza hasta que decidas: que siga, escríbele qué hacer o cancela la tarea.").into())
}

/// The cards about a task whose SDK session closed mid-way: how it goes on, and whether a message
/// it may not have read is sent again, in the viewer's language.
fn session_ended_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    if interaction.author != Author::System {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    domain.tasks.get(task_id)?;
    if matches!(interaction.system_card, Some(SystemCard::SessionEnded)) && interaction.card.why == alondra_domain_model::POST_MERGE_STOPPED_WHY {
        return Some((t!(lang, "You stopped its work after the merge: tell it how to go on", "Paraste su trabajo tras el merge: dile cómo seguir").into(), t!(lang,
            "The pull request is already merged; only what came next is left. Let it carry on with all its context, or close the task if that is done.",
            "La PR ya tiene el merge hecho y solo falta lo que venía después. Que siga con todo su contexto, o cierra la tarea si ya está hecho.").into()));
    }
    if matches!(interaction.system_card, Some(SystemCard::SessionEnded)) && interaction.card.why == alondra_domain_model::POST_MERGE_ENDED_WHY {
        return Some((t!(lang, "Its work after the merge was cut off: tell it how to go on", "El trabajo tras el merge quedó a medias: dile cómo seguir").into(), t!(lang,
            "The pull request is already merged. Its session closed while it ran what came next, and whatever ran in the background stopped.",
            "La PR ya tiene el merge hecho. Su sesión se cerró mientras hacía lo que venía después, y lo que corría en segundo plano se paró.").into()));
    }
    if matches!(interaction.system_card, Some(SystemCard::SessionEnded)) && interaction.card.why == alondra_domain_model::INTERRUPTED_WHY {
        return Some(interrupted_text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::SessionEnded)) {
        let need = t!(lang, "Interrupted when its session closed: tell it how to go on", "Se interrumpió al cerrarse su sesión: dile cómo seguir").into();
        let why = if interaction.card.why == alondra_domain_model::SESSION_ENDED_AGAIN_WHY {
            t!(lang, "Alondra reopened it and it closed again before finishing a turn. Tell it to go on and it resumes with all its context.",
                "Alondra la volvió a abrir y se cerró otra vez antes de terminar un turno. Si le dices que siga, retoma con todo su contexto.")
        } else {
            t!(lang, "It was cut mid-way, as when the Mac shuts down. It resumes with all its context; whatever ran in the background stopped.",
                "Se cortó a medias, como al apagar el Mac. Retoma con todo su contexto; lo que corría en segundo plano se paró.")
        };
        return Some((need, why.into()));
    }
    if !matches!(interaction.system_card, Some(SystemCard::HandoffDoubt)) {
        return None;
    }
    let need = t!(lang, "It may not have read your message: send it again?", "Quizá no leyó tu mensaje: ¿se lo reenvío?").into();
    let launch = matches!(&interaction.payload, InteractionPayload::Question { options, .. } if options.iter().any(|option| option.id == alondra_domain_model::CANCEL_TASK));
    let why = if launch {
        t!(lang, "Its session closed before it started on the task, right after the message was handed over. Nothing is sent until you decide.",
            "Su sesión se cerró antes de empezar la tarea, justo después de entregarle el mensaje. No se envía nada hasta que decidas.")
    } else {
        t!(lang, "Its session closed right after the message was handed over and before it showed it had read it. Nothing is sent until you decide.",
            "Su sesión se cerró justo después de entregarle el mensaje y antes de mostrar que lo leyó. No se envía nada hasta que decidas.")
    };
    Some((need, why.into()))
}

/// What Alondra's own cards about the pace of the week's usage, about the machine and about a task
/// that ended with a card unanswered say, in the viewer's language.
fn pace_text(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Option<(String, String)> {
    use alondra_core::usage::PaceCard;
    if interaction.author != Author::System {
        return None;
    }
    if let Some(SystemCard::EndedUnanswered { question }) = &interaction.system_card {
        let question = domain.interactions.get(question)?;
        let need = shown_need(question, domain, lang);
        return Some((
            t!(lang, "You no longer need to answer", "Ya no hace falta que contestes").into(),
            tf!(lang, "The work finished before you answered “{need}”.", "El trabajo terminó antes de que respondieras a «{need}».", need = need),
        ));
    }
    if let Some(card) = spec_change_card(interaction, domain, lang) {
        return Some((card.effective_title().to_owned(), card.why));
    }
    if matches!(interaction.system_card, Some(SystemCard::Machine)) {
        return alondra_core::machine_incident::MachineCard::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::LocalNetwork)) {
        return alondra_domain_model::local_network_card::LocalNetworkCard::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::ReportHeld { .. })) {
        return alondra_domain_model::report_held_card::ReportHeldCard::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::CapabilityCapacity)) {
        return alondra_domain_model::capability_capacity_card::CapabilityCapacityCard::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::BatchProblem { .. })) {
        return alondra_domain_model::orchestrator_batch::BatchProblem::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::StuckProblem)) {
        return alondra_domain_model::orchestrator_cards::StuckProblem::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::Inbox { about: InboxCard::UnsplitProblem, .. })) {
        return alondra_domain_model::orchestrator_cards::UnsplitProblem::from_body(&interaction.body).map(|card| (card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::RequestDone)) {
        return alondra_domain_model::request_outcome::DoneCard::from_body(&interaction.body).map(|card| card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::RequestTasks)) {
        return alondra_domain_model::request_outcome::TasksCard::from_body(&interaction.body).map(|card| (card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::Inbox { about: InboxCard::UnansweredProblem, .. })) {
        return alondra_domain_model::orchestrator_cards::UnansweredProblem::from_body(&interaction.body).map(|card| (card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::Inbox { about: InboxCard::PlanReviewProblem, .. })) {
        return alondra_domain_model::PlanReviewProblem::from_body(&interaction.body).map(|card| (card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::CloseProblem))
        && let Some(card) = alondra_domain_model::close_problem::CloseProblem::from_body(&interaction.body)
    {
        return Some((card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::MergedUnproven))
        && let Some(card) = alondra_domain_model::close_problem::MergedUnproven::from_body(&interaction.body)
    {
        return Some((card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::DiscardWorktrees))
        && let Some(card) = alondra_domain_model::discard_worktrees::DiscardWorktrees::from_body(&interaction.body)
    {
        return Some((card.headline(lang), card.text(lang).1));
    }
    if matches!(interaction.system_card, Some(SystemCard::OpenPrDelivery))
        && let Some(card) = alondra_domain_model::open_pr_delivery::OpenPrDelivery::from_body(&interaction.body)
    {
        return Some(card.text(lang));
    }
    if matches!(interaction.system_card, Some(SystemCard::OverPace { .. })) {
        let pace = PaceCard::from_body(&interaction.body)?;
        return Some((
            t!(lang, "Today is over its share of the weekly Claude usage", "Hoy vas por encima de tu parte del uso semanal").into(),
            pace.why(lang, CardSpec::WHY_MAX),
        ));
    }
    matches!(interaction.system_card, Some(SystemCard::PaceResume { .. })).then(|| (
        t!(lang, "Resume Claude work now?", "¿Reanudar el trabajo con Claude ahora?").into(),
        t!(lang, "Paused by you until tomorrow 00:00", "Pausado por ti hasta mañana 00:00").into(),
    ))
}

fn stopped_option_text(id: &str, lang: Lang) -> Option<(&'static str, &'static str)> {
    Some(match id {
        alondra_domain_model::STOPPED_GO_ON => (t!(lang, "Let it go on", "Que siga"),
            t!(lang, "It goes back to its step with what you write, and gets new tries", "Vuelve a su paso con lo que le escribas y empieza a contar de nuevo")),
        alondra_domain_model::STOPPED_REVIEW_AS_IS => (t!(lang, "Review the PR as it is", "Revisar la PR como está"),
            t!(lang, "The pull request comes to you marked as not validated; nobody validates it first", "La PR te llega marcada como no validada; nadie la valida antes")),
        alondra_domain_model::STOPPED_CANCEL => (t!(lang, "Cancel the task", "Cancelar la tarea"),
            t!(lang, "The task ends, and a pull request you have not seen is closed", "La tarea termina y, si tiene una PR que no has visto, se cierra")),
        _ => return None,
    })
}

/// The words of an option the system writes itself, keyed by the id and English text it was
/// built with, in the viewer's language. An option someone worded keeps its own label.
fn fixed_option_text(interaction: &Interaction, option: &QuestionOption, lang: Lang) -> (String, Option<String>) {
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::SpecChange))
        && let Some(card) = alondra_domain_model::spec_card::SpecCard::from_body(&interaction.body)
        && let Some(own) = card.options(lang).into_iter().find(|own| own.id == option.id)
    {
        return (own.label, own.description);
    }
    if interaction.author == Author::System {
        let own = match (interaction.system_card.as_ref(), option.id.as_str()) {
            (Some(SystemCard::LaunchProblem { .. }), alondra_domain_model::LAUNCH_RETRY_OPTION) => Some((
                t!(lang, "Try again", "Reintentar"), t!(lang, "Launch this schedule once more", "Arranca otra vez esta tarea programada"))),
            (Some(SystemCard::LaunchProblem { .. }), "seen") => Some((
                t!(lang, "Skip it", "Saltar esta vez"), t!(lang, "Its task is cancelled; the schedule runs again at its next time", "Se cancela esta tarea; la programación vuelve a ejecutarse en su próxima fecha"))),
            (Some(SystemCard::PostMergeProblem), alondra_domain_model::POST_MERGE_CLOSE) => Some((
                t!(lang, "Close the task", "Cerrar la tarea"), t!(lang, "The work after the merge is finished and its session closes", "El trabajo tras el merge se da por terminado y se cierra su sesión"))),
            (Some(SystemCard::PostMergeProblem), alondra_domain_model::POST_MERGE_LEAVE) => Some((
                t!(lang, "Keep waiting", "Seguir esperando"), t!(lang, "The task stays open for its remaining work", "La tarea sigue abierta para terminar el trabajo pendiente"))),
            _ => None,
        };
        if let Some((label, description)) = own { return (label.into(), Some(description.into())); }
    }
    if alondra_domain_model::is_stopped_card(interaction)
        && let Some((label, description)) = stopped_option_text(&option.id, lang)
    {
        return (label.into(), Some(description.into()));
    }
    if let Some(problem) = start_problem_of(interaction)
        && let Some(own) = alondra_domain_model::start_problem::options(&problem, lang).into_iter().find(|own| own.id == option.id)
    {
        return (own.label, own.description);
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::LocalNetwork))
        && let Some((label, description)) = alondra_domain_model::local_network_card::option_text(&option.id, &option.label, lang)
    {
        return (label.into(), Some(description.into()));
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::ReportHeld { .. }))
        && let Some(card) = alondra_domain_model::report_held_card::ReportHeldCard::from_body(&interaction.body)
        && let Some((label, description)) = card.option_text(&option.id, lang)
    {
        return (label, Some(description));
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::CapabilityCapacity))
        && let Some((label, description)) = alondra_domain_model::capability_capacity_card::option_text(&option.id, &option.label, lang)
    {
        return (label.into(), Some(description.into()));
    }
    if option.id == alondra_domain_model::MCP_GO_ON_WITHOUT
        && let Some(server) = alondra_domain_model::McpServerKey::of_card(interaction)
    {
        let name = server.name.as_str();
        return (tf!(lang, "Go on without {name}", "Seguir sin {name}"),
            Some(t!(lang, "Every task that waits for it goes on without it", "Las tareas que lo esperan siguen sin él").into()));
    }
    if let Some(wanted) = option.id.strip_prefix(alondra_domain_model::MOVE_TO_PREFIX) {
        let name = option.label.strip_prefix("Move to “").and_then(|name| name.strip_suffix('”')).unwrap_or(wanted);
        return (tf!(lang, "Move to “{name}”", "Pasar a «{name}»"),
            Some(t!(lang, "The task goes on there, keeping what it has done", "La tarea sigue en esa cuenta sin perder lo hecho").into()));
    }
    if let Some((label, description)) = alondra_domain_model::close_problem::option_text(&option.id, &option.label, lang) {
        return (label.into(), Some(description.into()));
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::DiscardWorktrees))
        && let Some((label, description)) = alondra_domain_model::discard_worktrees::option_text(&option.id, &option.label, lang)
    {
        return (label.into(), Some(description.into()));
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::MergedUnproven))
        && let Some((label, description)) = alondra_domain_model::close_problem::merged_option_text(&option.id, &option.label, lang)
    {
        return (label.into(), Some(description.into()));
    }
    if let Some((label, description)) = alondra_domain_model::orchestrator_cards::option_text(&option.id, &option.label, lang) {
        return (label.into(), Some(description.into()));
    }
    let (label, description): (&str, Option<&str>) = match (option.id.as_str(), option.label.as_str()) {
        ("pause_until_tomorrow", "Pause until tomorrow") => (
            t!(lang, "Pause until tomorrow", "Pausar hasta mañana"),
            Some(t!(lang, "Nothing starts and nodes wait until midnight, then carry on", "No arranca nada y los nodos esperan hasta medianoche; luego continúan")),
        ),
        ("keep_going", "Keep going") => (t!(lang, "Keep going", "Seguir"), None),
        (alondra_domain_model::SIGNED_IN, alondra_domain_model::SIGNED_IN_LABEL) => (
            t!(lang, "I signed in", "Ya he iniciado sesión"),
            Some(t!(lang, "One waiting task goes on; when Claude answers it, the rest go on too",
                "Sigue una de las tareas que esperan; cuando Claude le responda, siguen las demás")),
        ),
        (alondra_domain_model::TRY_NOW, alondra_domain_model::TRY_NOW_LABEL) => (
            t!(lang, "Try now", "Reintentar ahora"),
            Some(t!(lang, "One waiting task tries again now; when Claude answers it, the rest go on too",
                "Una de las tareas que esperan lo intenta ahora; cuando Claude le responda, siguen las demás")),
        ),
        (alondra_domain_model::CARRY_ON, alondra_domain_model::CARRY_ON_LABEL) => (
            t!(lang, "Carry on", "Que siga"),
            Some(t!(lang, "It goes on with its task and asks you through a card when it needs you",
                "Sigue con su tarea y te pregunta con una tarjeta cuando te necesite")),
        ),
        (alondra_domain_model::CODEX_AGAIN, alondra_domain_model::CODEX_AGAIN_LABEL) => (
            t!(lang, "Carry on", "Seguir"),
            Some(t!(lang, "Codex tries the turn once more", "Codex intenta el turno una vez más")),
        ),
        (alondra_domain_model::MOVE_TO_CLAUDE, alondra_domain_model::MOVE_TO_CLAUDE_LABEL) => (
            t!(lang, "Move to Claude", "Pasar a Claude"),
            Some(t!(lang, "The task goes on with a Claude account, from its record", "La tarea sigue con una cuenta de Claude, desde su historial")),
        ),
        (alondra_domain_model::RETAKE, alondra_domain_model::RETAKE_LABEL) => (
            t!(lang, "Try again", "Reintentar"),
            Some(t!(lang, "Alondra starts its session again where it left off", "Alondra vuelve a arrancar su sesión donde se quedó")),
        ),
        (alondra_domain_model::TRY_TOOLS_AGAIN, alondra_domain_model::TRY_TOOLS_AGAIN_LABEL) => (
            t!(lang, "Try again", "Reintentar"),
            Some(t!(lang, "Antigravity starts again in the same session, to see whether it starts the tools",
                "Antigravity vuelve a arrancar en la misma sesión para ver si arranca las herramientas")),
        ),
        (alondra_domain_model::RESEND, alondra_domain_model::RESEND_LABEL) => (
            t!(lang, "Send it again", "Reenviar"),
            Some(t!(lang, "It gets the message again; if it had read it, it sees it twice",
                "Lo recibe otra vez; si ya lo había leído, lo verá dos veces")),
        ),
        (alondra_domain_model::SEND_AGAIN, alondra_domain_model::SEND_AGAIN_LABEL) => (
            t!(lang, "Send it again", "Enviar otra vez"),
            Some(t!(lang, "It gets the same message again", "Le llega el mismo mensaje otra vez")),
        ),
        (alondra_domain_model::DISCARD, alondra_domain_model::DISCARD_LABEL) => (
            t!(lang, "Discard", "Descartar"),
            Some(t!(lang, "The message is not sent and the task goes on", "No se envía y la tarea sigue")),
        ),
        (alondra_domain_model::TAKE_AS_RECEIVED, alondra_domain_model::TAKE_AS_RECEIVED_LABEL) => (
            t!(lang, "Take it as received", "Darlo por recibido"),
            Some(t!(lang, "The message is not sent again and the task goes on", "No se reenvía y la tarea sigue")),
        ),
        (alondra_domain_model::CLOSE_TASK, alondra_domain_model::CLOSE_TASK_LABEL) => (
            t!(lang, "Close the task", "Cerrar la tarea"),
            Some(t!(lang, "Its work after the merge counts as done: the task is completed and Alondra closes its session",
                "Su trabajo tras el merge se da por terminado: la tarea se completa y Alondra cierra su sesión")),
        ),
        (alondra_domain_model::CANCEL_TASK, alondra_domain_model::CANCEL_TASK_LABEL) => (
            t!(lang, "Cancel the task", "Cancelar la tarea"),
            Some(t!(lang, "The task ends and its execution is closed", "La tarea termina y se cierra su ejecución")),
        ),
        ("fixed", "I've fixed it") => (
            t!(lang, "I've fixed it", "Ya lo he arreglado"),
            Some(t!(lang, "Alondra measures again now and wakes the nodes if the Mac is fine", "Alondra vuelve a medir ahora y despierta a los nodos si el Mac está bien")),
        ),
        ("resume_now", "Resume now") => (t!(lang, "Resume now", "Reanudar ahora"), None),
        ("stay_paused", "Stay paused") => (t!(lang, "Stay paused", "Seguir en pausa"), None),
        ("done", "Done") => (t!(lang, "Done", "Hecho"), None),
        ("cannot", "I can't do it") => (t!(lang, "I can't do it", "No puedo hacerlo"), None),
        ("works", "Works") => (t!(lang, "Works", "Funciona"), None),
        ("fails", "Doesn't work") => (t!(lang, "Doesn't work", "No funciona"), None),
        ("skip", "I can't provide it") => (t!(lang, "I can't provide it", "No puedo dárselo"), None),
        (alondra_domain_model::orchestrator_batch::BATCH_CONTINUE, alondra_domain_model::orchestrator_batch::BATCH_CONTINUE_LABEL) => (
            t!(lang, "Continue without running it again", "Seguir sin repetirlo"),
            Some(t!(lang,
                "Nothing is done twice. The orchestrator knows it stopped and picks up the requests still without a task.",
                "No se hace nada dos veces. El orquestador sabe que se cortó y retoma las peticiones que sigan sin tarea.")),
        ),
        (alondra_domain_model::orchestrator_batch::BATCH_RETRY, alondra_domain_model::orchestrator_batch::BATCH_RETRY_LABEL) => (
            t!(lang, "Run it again from the start", "Repetirlo desde el principio"),
            Some(t!(lang,
                "It handles the same messages again. Choose it only if Tasks shows none of what it did; otherwise it is done twice.",
                "Vuelve a atender los mismos mensajes. Elígelo solo si en Tareas no ves nada de lo que hizo; si no, se hará dos veces.")),
        ),
        _ => return (option.label.clone(), option.description.clone()),
    };
    (label.to_owned(), description.map(str::to_owned).or_else(|| option.description.clone()))
}

fn answer_actions(
    item: &InboxItem,
    interaction: &Interaction,
    available: Option<&AvailableAction>,
    context: &RenderContext<'_>,
) -> (Vec<Action>, Vec<Action>) {
    let lang = context.lang;
    let kind = item.card.kind;
    let hold = context.domain.holds.get(&interaction.id).copied();
    let options = match &interaction.payload {
        InteractionPayload::Question { options, .. } | InteractionPayload::ActionRequest { options, .. } => options.as_slice(),
        _ => &[],
    };
    let revision = interaction.revision;
    if hold == Some(Hold::Plan) {
        return (plan_actions(interaction, available, context), vec![]);
    }
    let mut buttons: Vec<Action> = vec![];
    let mut ordered: Vec<&QuestionOption> = options.iter().collect();
    if let Some(recommended) = interaction.card.recommended.as_deref() {
        if let Some(at) = ordered.iter().position(|option| option.id == recommended) {
            let first = ordered.remove(at);
            ordered.insert(0, first);
        }
    }
    if hold == Some(Hold::Permission)
        && let Some(at) = ordered.iter().position(|option| option.id == Hold::ALWAYS)
    {
        let always = ordered.remove(at);
        ordered.push(always);
    }
    let pace = interaction.author == Author::System && matches!(interaction.system_card, Some(SystemCard::OverPace { .. }));
    if pace && let Some(at) = ordered.iter().position(|option| option.id == alondra_core::usage::OVER_PACE_KEEP_OPTION) {
        let keep = ordered.remove(at);
        ordered.insert(0, keep);
    }
    for (index, option) in ordered.into_iter().enumerate() {
        let Some(id) = action_id(Verb::Ans, &interaction.id.0, revision, None) else { continue };
        let recommended = interaction.card.recommended.as_deref() == Some(option.id.as_str());
        let (fixed_label, fixed_description) = fixed_option_text(interaction, option, lang);
        let cut = matches!(interaction.payload, InteractionPayload::Question { .. }) && !reads_in_order(interaction, context.domain);
        let fixed_label = if cut { clip(&fixed_label, 40) } else { fixed_label };
        let label = match hold.filter(|hold| *hold != Hold::Question) {
            Some(hold) => clip(&held_option(hold, option, lang), 40),
            None if recommended => format!("★ {fixed_label}"),
            None => fixed_label,
        };
        let role = match hold {
            Some(hold) if hold.approves(&option.id) => if kind == CardKind::Authorize { Role::Risk } else { Role::Advance },
            Some(Hold::Question) | None if kind == CardKind::Provide => Role::Neutral,
            Some(Hold::Question) | None if kind == CardKind::Decide => if recommended { Role::Advance } else { Role::Neutral },
            Some(Hold::Question) | None => if index == 0 { Role::Advance } else { Role::Neutral },
            Some(_) => Role::Neutral,
        };
        let mut action = button(id.to_string(), &label, role);
        action.option_id = Some(option.id.clone());
        action.description = match hold {
            None | Some(Hold::Question) => fixed_description,
            Some(Hold::Permission) if option.id == Hold::ALWAYS => interaction.card.allow_always.as_ref()
                .and_then(|offer| super::allow_always::description(offer, lang)),
            Some(Hold::Permission) if option.id == Hold::FOR_TASK => interaction.card.allow_for_task.as_ref()
                .and_then(|offer| super::allow_for_task::description(offer, task_of(context, interaction), lang)),
            Some(Hold::Permission) if option.id == Hold::ALLOW => Some(t!(lang,
                "It runs this once; next time it asks again", "Se ejecuta esta vez; la próxima vuelve a preguntar").into()),
            Some(Hold::Permission) if option.id == Hold::DENY => Some(t!(lang,
                "It does not run; the node looks for another way", "No se ejecuta; el nodo busca otra forma").into()),
            Some(_) => None,
        };
        action.stamp = Some(t!(lang, "Answered", "Respondida").into());
        buttons.push(with_availability(action, available, lang));
    }
    if let Some(server) = alondra_domain_model::McpServerKey::of_card(interaction) {
        let name = server.name.as_str();
        let mut own = mcp_actions(interaction, context);
        let reconnect = own.pop();
        own.extend(buttons.drain(..).map(|mut button| {
            button.role = Some(Role::Neutral);
            button.stamp = Some(tf!(lang, "The tasks go on without {name}", "Las tareas siguen sin {name}"));
            button
        }));
        own.extend(reconnect);
        buttons = own;
    }
    if matches!(interaction.subject, Some(InteractionSubject::DocumentReview { .. })) {
        buttons.extend(request_changes(Verb::Changes, &interaction.id.0, revision, None, true, available, context));
    }
    (buttons, vec![])
}

fn request_changes(
    verb: Verb,
    subject: &str,
    revision: u64,
    extra: Option<String>,
    comments: bool,
    available: Option<&AvailableAction>,
    context: &RenderContext<'_>,
) -> Option<Action> {
    let lang = context.lang;
    let id = action_id(verb, subject, revision, extra)?;
    let mut action = button(id.to_string(), t!(lang, "Request changes", "Pedir cambios"), Role::Neutral);
    action.input = text_input(t!(lang, "Describe the changes", "Describe los cambios"), true);
    action.attachments = true;
    action.comments = comments.then_some(CommentSpec { kind: super::CommentKind::Blocks });
    action.stamp = Some(t!(lang, "Changes requested", "Cambios solicitados").into());
    Some(with_availability(action, available, lang))
}

/// A plan Claude Code holds: approve it, or send comments on its blocks as the changes to make.
fn plan_actions(interaction: &Interaction, available: Option<&AvailableAction>, context: &RenderContext<'_>) -> Vec<Action> {
    let lang = context.lang;
    let mut out = vec![];
    if let Some(id) = action_id(Verb::Accept, &interaction.id.0, interaction.revision, None)
        && plan_brief(interaction, None).is_some()
    {
        let mut approve = button(id.to_string(), t!(lang, "Approve", "Aprobar"), Role::Advance);
        approve.stamp = Some(t!(lang, "Approved", "Aprobado").into());
        let mut approve = with_availability(approve, available, lang);
        if let Some(block) = super::specs::plan_block(interaction, context).or_else(|| edit_block(interaction, context)) {
            approve.enabled = false;
            approve.disabled_reason = Some(block);
        }
        unsent_changes_menu(&mut approve, Take::Approve, interaction, context);
        out.push(approve);
    }
    out.extend(request_changes(Verb::Changes, &interaction.id.0, interaction.revision, None, true, available, context));
    out.extend(super::specs::edit_link(interaction, context));
    out
}

/// Why a plan cannot be approved while an edit of its task's specs waits.
fn edit_block(interaction: &Interaction, context: &RenderContext<'_>) -> Option<String> {
    edited_task(interaction, context)?;
    Some(t!(context.lang, "Your edit of the specs is not applied: apply it or discard it first", "Tu edición de las specs está sin aplicar: aplícala o descártala antes").into())
}

/// The task of `interaction` while an edit of its specs waits.
fn edited_task<'a>(interaction: &Interaction, context: &'a RenderContext<'_>) -> Option<&'a alondra_domain_model::Task> {
    let Scope::Task { task_id } = &interaction.scope else { return None };
    context.domain.tasks.get(task_id).filter(|task| task.specs.edit.is_some())
}

/// Taking a card as good asks first about what would be lost: the edit of the specs, then the
/// requested changes that were not sent.
fn asks_first(action: &mut Action, take: Take, interaction: &Interaction, context: &RenderContext<'_>) {
    let said = action.description.clone();
    unsent_changes_menu(action, take, interaction, context);
    edit_menu(action, take, said, interaction, context);
}

fn edit_menu(action: &mut Action, take: Take, said: Option<String>, interaction: &Interaction, context: &RenderContext<'_>) {
    let Some(task) = edited_task(interaction, context) else { return };
    let lang = context.lang;
    let label = match take {
        Take::Approve => t!(lang, "Approve and discard it", "Aprobar y descartarla"),
        Take::Accept => t!(lang, "Accept and discard it", "Aceptar y descartarla"),
        Take::Done => t!(lang, "Mark as done and discard it", "Darla por hecha y descartarla"),
        Take::Merge => t!(lang, "Merge and discard it", "Hacer merge y descartarla"),
    };
    let option = |id: String, label: &str, style: Style, link: Option<Link>, then: Option<Box<Followup>>| ActionOption {
        id, label: label.into(), description: None, style, input: Input::None, key: None, link, then,
    };
    let discarding = |rest: Option<&str>| rest.map_or_else(|| "discard".to_owned(), |rest| format!("discard_{rest}"));
    let unsent = unsent_changes(interaction, context);
    let (chosen, then) = if unsent > 0 {
        let mut next = std::mem::take(&mut action.options);
        for option in next.iter_mut().filter(|option| option.id != "send") {
            option.id = discarding(Some(&option.id));
        }
        let chosen = action.option_id.take();
        (chosen, Some(Box::new(Followup { title: asked(unsent, lang), options: next })))
    } else {
        (action.option_id.take(), None)
    };
    let dropped = then.as_ref().and_then(|then| then.options.iter().find(|option| option.id != "send"))
        .and_then(|option| option.id.strip_prefix("discard_drop_"));
    let discard = discarding(chosen.as_deref().or(dropped));
    let back = Link::View { key: alondra_view_model::spec_editor::preview_key(&task.id.0) };
    let waits = t!(lang, "You have an unapplied edit of the specs", "Tienes una edición de las specs sin aplicar");
    action.presentation = Presentation::Menu;
    action.description = Some(match said {
        Some(said) => format!("{waits} · {said}"),
        None => waits.into(),
    });
    action.options = vec![
        option("back".into(), t!(lang, "Back to your edit", "Volver a tu edición"), Style::Primary, Some(back), None),
        option(discard, label, Style::Destructive, None, then),
    ];
}

fn asked(unsent: usize, lang: Lang) -> String {
    if unsent == 1 {
        t!(lang, "You have 1 requested change not sent", "Tienes 1 cambio pedido sin enviar").into()
    } else {
        tf!(lang, "You have {unsent} requested changes not sent", "Tienes {unsent} cambios pedidos sin enviar")
    }
}

/// What a button does with a card, as the menu over its unsent requested changes says it.
#[derive(Clone, Copy)]
enum Take {
    Approve,
    Accept,
    Done,
    Merge,
}

/// How many changes the user asked for and did not send wait on `interaction`: a plan card, or the
/// task's final delivery.
fn unsent_changes(interaction: &Interaction, context: &RenderContext<'_>) -> usize {
    let Scope::Task { task_id } = &interaction.scope else { return 0 };
    let Some(task) = context.domain.tasks.get(task_id) else { return 0 };
    let takes_them = context.domain.holds.get(&interaction.id) == Some(&Hold::Plan) || task.final_presentation.as_ref() == Some(&interaction.id);
    if takes_them { task.specs.requested.len() } else { 0 }
}

/// Taking a card as good while changes the user asked for were not sent asks first: send them
/// instead, or go on and drop them.
fn unsent_changes_menu(action: &mut Action, take: Take, interaction: &Interaction, context: &RenderContext<'_>) {
    let lang = context.lang;
    let unsent = unsent_changes(interaction, context);
    if unsent == 0 {
        return;
    }
    let one = unsent == 1;
    let (send, drop) = match (take, one) {
        (Take::Approve, false) => (t!(lang, "Send them instead of approving", "Enviarlos en vez de aprobar"), t!(lang, "Approve and drop them", "Aprobar y descartarlos")),
        (Take::Approve, true) => (t!(lang, "Send it instead of approving", "Enviarlo en vez de aprobar"), t!(lang, "Approve and drop it", "Aprobar y descartarlo")),
        (Take::Accept, false) => (t!(lang, "Send them instead of accepting", "Enviarlos en vez de aceptar"), t!(lang, "Accept and drop them", "Aceptar y descartarlos")),
        (Take::Accept, true) => (t!(lang, "Send it instead of accepting", "Enviarlo en vez de aceptar"), t!(lang, "Accept and drop it", "Aceptar y descartarlo")),
        (Take::Done, false) => (t!(lang, "Send them instead of marking it done", "Enviarlos en vez de darla por hecha"), t!(lang, "Mark as done and drop them", "Darla por hecha y descartarlos")),
        (Take::Done, true) => (t!(lang, "Send it instead of marking it done", "Enviarlo en vez de darla por hecha"), t!(lang, "Mark as done and drop it", "Darla por hecha y descartarlo")),
        (Take::Merge, false) => (t!(lang, "Send them instead of merging", "Enviarlos en vez de hacer merge"), t!(lang, "Merge and drop them", "Hacer merge y descartarlos")),
        (Take::Merge, true) => (t!(lang, "Send it instead of merging", "Enviarlo en vez de hacer merge"), t!(lang, "Merge and drop it", "Hacer merge y descartarlo")),
    };
    let dropped = match action.option_id.take() {
        Some(method) => format!("drop_{method}"),
        None => "drop".to_owned(),
    };
    let asked = asked(unsent, lang);
    action.presentation = Presentation::Menu;
    // Only one of the two choices takes the card: a client shows the stamp before the answer comes back.
    action.stamp = None;
    action.description = Some(match action.description.take() {
        Some(said) => format!("{asked} · {said}"),
        None => asked,
    });
    let option = |id: String, label: &str, style: Style| ActionOption { id, label: label.into(), description: None, style, input: Input::None, key: None, link: None, then: None };
    action.options = vec![option("send".into(), send, Style::Primary), option(dropped, drop, Style::Destructive)];
}

fn is_document_review(interaction: &Interaction) -> bool {
    reviewed_revision(interaction).is_some()
}

fn merge_extra(head: &str, presentation_id: &str) -> String {
    format!("{}-{presentation_id}", head.chars().take(8).collect::<String>())
}

fn merge_available<'a>(item: &'a InboxItem, pr: &PullRequest, head: &str) -> Option<&'a AvailableAction> {
    item.available_actions.iter().find(|action| action.kind == "authorize_merge" && action.pr_id.as_ref() == Some(&pr.id) && action.expected_head.as_deref() == Some(head))
}

/// The merge on the card of one PR of a delivery that carries several: it names that PR as its
/// subject, so only that PR merges.
fn merge_of(item: &InboxItem, interaction: &Interaction, pr: &PullRequest, head: &str, context: &RenderContext<'_>) -> Option<Action> {
    merge_available(item, pr, head).filter(|available| available.enabled)?;
    merge_button(&pr.id.0, interaction, pr, head, context)
}

/// The merge of `pr` at `head`. While the task has not answered a message of the user, the
/// button asks first and, confirmed, merges anyway: its id is the user's word that they knew.
pub(super) fn merge_button(subject: &str, interaction: &Interaction, pr: &PullRequest, head: &str, context: &RenderContext<'_>) -> Option<Action> {
    let lang = context.lang;
    let unanswered = context.domain.pending_user_message(interaction, &FeedbackTarget::PullRequest { pr_id: pr.id.clone(), head: head.to_owned() });
    let extra = merge_extra(head, &interaction.id.0);
    let extra = if unanswered { format!("{}{extra}", super::action_id::MERGE_ANYWAY) } else { extra };
    let id = action_id(Verb::Merge, subject, interaction.revision, Some(extra))?;
    let below = context.domain.stack_below(pr);
    if below.is_some() && merge_accepted(context.domain, pr) {
        return None;
    }
    let mut merge = super::merge_method::pr_action(id.to_string(), pr, context)?;
    if let Some(below) = below {
        merge.label = tf!(lang, "Merge after #{number}", "Hacer merge después de #{number}", number = below.number);
        merge.stamp = Some(t!(lang, "Queued…", "En cola…").into());
    }
    if unanswered {
        // With unsent changes the button's choices do not all merge, so the question names neither.
        let asks = unsent_changes(interaction, context) > 0 || edited_task(interaction, context).is_some();
        merge.confirm = Some(super::Confirm {
            title: if asks {
                t!(lang, "Go on without waiting for your message?", "¿Seguir sin esperar a tu mensaje?")
            } else {
                t!(lang, "Merge without waiting for your message?", "¿Hacer merge sin esperar a tu mensaje?")
            }.into(),
            message: t!(lang, "This task got a message from you after opening the PR and is still working on it. If you merge now, the PR may not include what you asked for and another PR may be needed.",
                "Esta tarea recibió un mensaje tuyo después de abrir el PR y aún lo está atendiendo. Si haces merge, puede que no incluya lo que pediste y haga falta otro PR.").into(),
            button: if asks { t!(lang, "Go on", "Seguir") } else { t!(lang, "Merge anyway", "Hacer merge igualmente") }.into(),
            cancel: Some(t!(lang, "Wait", "Esperar").into()),
        });
    }
    asks_first(&mut merge, Take::Merge, interaction, context);
    Some(merge)
}

/// The merge of a PR GitHub does not allow yet: the button is there, disabled, and says why.
fn blocked_merge(subject: &str, item: &InboxItem, interaction: &Interaction, pr: &PullRequest, head: &str, context: &RenderContext<'_>) -> Option<Action> {
    let reason = merge_unavailable(item, context)?;
    let mut merge = merge_button(subject, interaction, pr, head, context)?;
    merge.confirm = None;
    merge.enabled = false;
    merge.disabled_reason = Some(reason);
    Some(merge)
}

/// The short line beside a merge the user can still press while the task works on a message of
/// theirs: what it is doing, and since when.
fn unanswered_message_line(item: &InboxItem, context: &RenderContext<'_>) -> Option<String> {
    let interaction = interaction_of(item, context.domain)?;
    let pr = card_pr(item, interaction, context.domain).filter(|pr| pr.state == PrState::Open)?;
    let (_, head) = pr_targets(interaction, context.domain).into_iter().find(|(target, _)| target.id == pr.id)?;
    merge_available(item, pr, head).filter(|available| available.enabled)?;
    let domain = context.domain;
    if !domain.pending_user_message(interaction, &FeedbackTarget::PullRequest { pr_id: pr.id.clone(), head: head.to_owned() })
        || waiting_reply(item, interaction, context).is_some() {
        return None;
    }
    let at = context.live.message_times.get(&interaction.id.0).map(|at| super::task_state::clock(at).to_owned());
    let lang = context.lang;
    let attends = domain.node_attends(interaction) && !matches!(&interaction.scope, Scope::Task { task_id } if domain.cannot_start(task_id));
    Some(match (attends, at) {
        (true, Some(at)) => tf!(lang, "Working on your message from {at}", "Atendiendo tu mensaje de las {at}", at = at),
        (true, None) => t!(lang, "Working on your message", "Atendiendo tu mensaje").into(),
        (false, Some(at)) => tf!(lang, "Your message from {at} waits for the task to resume", "Tu mensaje de las {at} espera a que la tarea se reanude", at = at),
        (false, None) => t!(lang, "Your message waits for the task to resume", "Tu mensaje espera a que la tarea se reanude").into(),
    })
}

/// A PR by its repository's name and number, told apart from the others of its task.
fn pr_name(pr: &PullRequest) -> String {
    format!("{}#{}", pr.repository.rsplit('/').next().unwrap_or(&pr.repository), pr.number)
}

/// The task's other PRs, with where each is: an open one the delivery carries opens its own card.
fn other_prs_section(interaction: &Interaction, shown: &PullRequest, context: &RenderContext<'_>) -> Option<super::Section> {
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let task = context.domain.tasks.get(task_id)?;
    let delivered: Vec<&PrId> = pr_targets(interaction, context.domain).into_iter().map(|(pr, _)| &pr.id).collect();
    let items: Vec<Fact> = context.domain.task_prs(task).filter(|pr| pr.id != shown.id).map(|pr| {
        let status = super::pr_status::label(super::pr_status::status(pr, live_pr(pr, context), context.domain.merge_verdicts.get(&pr.id)), context.lang);
        let key = if pr.state == PrState::Open && delivered.contains(&&pr.id) { format!("card:{}", pr.id) } else { format!("pull_request:{}", pr.id) };
        Fact { kind: None, label: pr_name(pr), value: status.text, tone: Some(status.tone), link: Some(Link::View { key }) }
    }).collect();
    (!items.is_empty()).then(|| super::common::section("pull_requests", Some(t!(context.lang, "Other PRs of this task", "Otras PRs de esta tarea").into()), vec![Item::Facts(Facts { items })]))
}

fn delivery_actions(
    item: &InboxItem,
    interaction: &Interaction,
    context: &RenderContext<'_>,
) -> (Vec<Action>, Vec<Action>) {
    let lang = context.lang;
    let domain = context.domain;
    let find = |kind: &str| item.available_actions.iter().find(|action| action.kind == kind);
    let held = blocked_reason(item, context).is_some();
    let pr = card_pr(item, interaction, domain);
    if pr.is_none() && !domain.is_merged_pr_report(interaction)
        && targets_of(interaction).iter().any(|target| matches!(target, DeliveryTarget::PullRequest { .. })) {
        return (vec![], vec![]);
    }
    let live = pr.and_then(|pr| context.live.pull_requests.iter().find(|detail| detail.id == pr.id.0));
    let document = is_document_review(interaction);
    let read_only = item.card.kind == CardKind::Know || (pr.is_none() && !document);
    let closes_task = matches!(&interaction.payload, InteractionPayload::Delivery { is_final: true, .. });
    let accept_label = if read_only && closes_task {
        t!(lang, "Mark as done", "Dar por hecha")
    } else if read_only {
        t!(lang, "Seen", "Visto")
    } else if document {
        t!(lang, "Approve", "Aprobar")
    } else {
        t!(lang, "Accept", "Aceptar")
    };
    let accepted = matches!(&interaction.payload, InteractionPayload::Delivery { acceptance: Some(acceptance), .. } if acceptance.valid);
    let accept = |role: Role, label: &str| {
        if accepted {
            return None;
        }
        let id = action_id(Verb::Accept, &interaction.id.0, interaction.revision, None)?;
        let mut action = button(id.to_string(), label, role);
        action.stamp = Some(if document {
            t!(lang, "Approved", "Aprobada")
        } else if read_only && closes_task {
            t!(lang, "Done", "Hecha")
        } else if read_only {
            t!(lang, "Seen", "Visto")
        } else {
            t!(lang, "Accepted", "Aceptada")
        }.into());
        let mut action = with_availability(action, find("accept_delivery"), lang);
        if action.enabled {
            let take = if read_only && closes_task { Take::Done } else if document { Take::Approve } else { Take::Accept };
            asks_first(&mut action, take, interaction, context);
        }
        Some(action)
    };
    let mut visible = vec![];
    let mut more = vec![];
    if pr.is_none() && proposed_plan(interaction).is_some() && item.card.kind != CardKind::Know {
        if !accepted
            && plan_brief(interaction, None).is_some()
            && let Some(id) = action_id(Verb::Accept, &interaction.id.0, interaction.revision, Some(super::action_id::APPROVE_PLAN.to_owned()))
        {
            let mut approve = button(id.to_string(), t!(lang, "Approve", "Aprobar"), Role::Advance);
            approve.stamp = Some(t!(lang, "Approved", "Aprobado").into());
            let mut approve = with_availability(approve, find("approve_plan"), lang);
            if approve.enabled {
                asks_first(&mut approve, Take::Approve, interaction, context);
            }
            visible.push(approve);
        }
        visible.extend(request_changes(
            Verb::Changes, &interaction.id.0, interaction.revision, None, true, find("submit_feedback"), context,
        ));
        return (visible, more);
    }
    let Some(pr) = pr else {
        let role = if item.card.kind == CardKind::Know { Role::Neutral } else { Role::Advance };
        visible.extend(accept(role, accept_label));
        if item.card.kind != CardKind::Know {
            visible.extend(request_changes(
                Verb::Changes, &interaction.id.0, interaction.revision, None, document, find("submit_feedback"), context,
            ));
        }
        return (visible, more);
    };
    if pr.identity.is_unresolvable() {
        return (detach_action(pr, context).into_iter().collect(), vec![]);
    }
    let open: Vec<(&PullRequest, &str)> = pr_targets(interaction, domain).into_iter()
        .filter(|(target, _)| target.state == PrState::Open && (own_pr(item).is_none() || target.id == pr.id))
        .collect();
    let conflicts = live.is_some_and(|detail| detail.conflicts);
    if held || conflicts {
        // The task shows what it waits for; the card has nothing to press until that is over.
    } else if own_pr(item).is_some() {
        visible.extend(open.first().and_then(|(pr, head)| merge_of(item, interaction, pr, head, context)
            .or_else(|| blocked_merge(&pr.id.0, item, interaction, pr, head, context))));
    } else if let Some(available) = open.first().and_then(|(pr, head)| merge_available(item, pr, head)).filter(|available| available.enabled)
        && let Some(head) = available.expected_head.as_deref()
    {
        visible.extend(merge_button(&interaction.id.0, interaction, pr, head, context));
    } else if let Some(blocked) = open.first().and_then(|(pr, head)| blocked_merge(&interaction.id.0, item, interaction, pr, head, context)) {
        visible.push(blocked);
    } else if find("authorize_merge").is_none() {
        visible.extend(accept(Role::Advance, accept_label));
    }
    let head: String = pr.head.chars().take(8).collect();
    visible.extend(request_changes(
        Verb::Changes, &pr.id.0, interaction.revision, Some(head), false, find("submit_feedback"), context,
    ));
    if let Some(action) = visible.last_mut().filter(|action| action.id.starts_with("changes:")) {
        action.comments = Some(CommentSpec { kind: super::CommentKind::DiffLines });
        action.link = Some(Link::View { key: format!("pull_request:{}", pr.id) });
    }
    if pr.state == PrState::Open && !pr.identity.is_unverified() {
        let subject = if own_pr(item).is_some() { &pr.id.0 } else { &interaction.id.0 };
        more.extend(close_unmerged_action(pr, subject, interaction.revision, context));
    }
    (visible, more)
}

/// The way out when the user does not want the PR: close it on GitHub and cancel the task.
fn close_unmerged_action(pr: &PullRequest, subject: &str, revision: u64, context: &RenderContext<'_>) -> Option<Action> {
    let lang = context.lang;
    let id = action_id(Verb::CloseUnmerged, subject, revision, None)?;
    let mut action = button(id.to_string(), t!(lang, "Close without merging", "Cerrar sin hacer merge"), Role::Risk);
    action.stamp = Some(t!(lang, "Closing…", "Cerrando…").into());
    action.key = (context.client != Client::Ios).then(|| "k".into());
    action.confirm = Some(super::Confirm { cancel: None,
        title: tf!(lang, "Close PR #{number} without merging?", "¿Cerrar la PR #{number} sin hacer merge?", number = pr.number),
        message: closing_message(pr, context).into(),
        button: t!(lang, "Close PR", "Cerrar la PR").into(),
    });
    Some(action)
}

/// What closing one PR does to its task: the others stay, the task ends with what merged, or
/// with nothing left it is cancelled.
fn closing_message(pr: &PullRequest, context: &RenderContext<'_>) -> &'static str {
    let lang = context.lang;
    let task = context.domain.tasks.get(&pr.task_id);
    let others_open = task.is_some_and(|task| context.domain.open_prs(task).any(|other| other.id != pr.id));
    if others_open {
        t!(lang, "Alondra closes this PR on GitHub. The task's other PRs stay on their own cards.",
            "Alondra cierra esta PR en GitHub. Las demás PRs de la tarea siguen en sus tarjetas.")
    } else if task.is_some_and(|task| context.domain.merged_pr(task).is_some()) {
        t!(lang, "Alondra closes this PR on GitHub, and the task ends with the PRs already merged.",
            "Alondra cierra esta PR en GitHub y la tarea termina: las demás PRs ya tienen merge.")
    } else {
        t!(lang, "Alondra closes the PR on GitHub and cancels this task. Nothing is merged.",
            "Alondra cierra la PR en GitHub y cancela esta tarea. No se hace merge de nada.")
    }
}

/// The ways out of the card besides its options: open the PR on GitHub and, in the terminal on
/// this Mac, review its local clone.
fn extra_actions(item: &InboxItem, interaction: Option<&Interaction>, context: &RenderContext<'_>) -> Vec<Action> {
    let lang = context.lang;
    let mut out = vec![];
    let Some(interaction) = interaction else { return out };
    let pr = card_pr(item, interaction, context.domain);
    let live = pr.and_then(|pr| context.live.pull_requests.iter().find(|detail| detail.id == pr.id.0));
    if let Some(url) = live.and_then(|detail| detail.url.as_ref()) {
        let mut open = button(String::new(), t!(lang, "Open on GitHub", "Abrir en GitHub"), Role::Neutral);
        open.style = Style::Plain;
        open.link = Some(Link::Url { url: url.clone() });
        open.key = (context.client != Client::Ios).then(|| "w".into());
        out.push(open);
    }
    out
}

fn local_action(label: &str, key: &str, local: LocalLink) -> Action {
    let mut action = button(String::new(), label, Role::Neutral);
    action.style = Style::Plain;
    action.key = Some(key.into());
    action.link = Some(Link::Local { local });
    action
}

/// Text to the node (or the orchestrator) the card came from; every card has it but a task's start
/// problem, which no node is behind, and a machine card, which Alondra raises itself. Under an
/// open question it is the answer to that question, the orchestrator's included, and under
/// information it goes with the card and reads it.
fn reply_action(item: &InboxItem, interaction: Option<&Interaction>, context: &RenderContext<'_>) -> Option<Action> {
    let lang = context.lang;
    let interaction = interaction.filter(|interaction| {
        start_problem_of(interaction).is_none() && !is_machine_card(interaction) && alondra_domain_model::ProviderHold::of(interaction).is_none()
            && alondra_domain_model::McpServerKey::of_card(interaction).is_none()
    })?;
    let answers = answered_by_reply(interaction)
        && (interaction.author != Author::System || matches!(interaction.scope, Scope::Task { .. }));
    let held_placeholder = match answers.then(|| context.domain.holds.get(&interaction.id).copied()).flatten() {
        Some(Hold::Permission) => Some(t!(lang, "Deny it with a reason…", "Denegar con un motivo…").to_owned()),
        Some(Hold::Plan) => Some(t!(lang, "Write what to change…", "Escribe qué cambiar…").to_owned()),
        Some(Hold::Elicitation) => Some(match &interaction.payload {
            InteractionPayload::Question { options, .. } => options.iter().find(|option| Hold::Elicitation.approves(&option.id))
                .and_then(|option| option.description.clone())
                .unwrap_or_else(|| t!(lang, "Write your answer…", "Escribe tu respuesta…").to_owned()),
            _ => t!(lang, "Write your answer…", "Escribe tu respuesta…").to_owned(),
        }),
        Some(Hold::Question) | None => None,
    };
    let (id, placeholder) = if let Some(placeholder) = held_placeholder {
        (action_id(Verb::Reply, &interaction.id.0, interaction.revision, None)?, placeholder)
    } else if answers && item.card.kind == CardKind::Provide {
        (
            action_id(Verb::Reply, &interaction.id.0, interaction.revision, None)?,
            t!(lang, "Write it here or attach the file…", "Escríbelo aquí o adjunta el archivo…").into(),
        )
    } else if interaction.author == Author::System && matches!(interaction.system_card, Some(SystemCard::HandoffDoubt)) {
        (
            action_id(Verb::Reply, &interaction.id.0, interaction.revision, None)?,
            t!(lang, "Write what to send instead…", "Escribe qué enviarle en su lugar…").into(),
        )
    } else if interaction.card.test.is_some() {
        (
            action_id(Verb::Reply, &interaction.id.0, interaction.revision, None)?,
            t!(lang, "Say what you saw…", "Cuenta qué viste…").into(),
        )
    } else if matches!(interaction.scope, Scope::Task { .. }) {
        (
            action_id(Verb::Reply, &interaction.id.0, interaction.revision, None)?,
            tf!(lang, "Reply to {node}…", "Responder a {node}…", node = node_name(item, context)),
        )
    } else if answers || matches!(interaction.payload, InteractionPayload::Information { .. }) {
        (action_id(Verb::Reply, &interaction.id.0, interaction.revision, None)?, t!(lang, "Reply…", "Responder…").into())
    } else {
        (
            action_id(Verb::Msg, "view", super::common::ANY_MOMENT, None)?,
            t!(lang, "Reply…", "Responder…").into(),
        )
    };
    let mut action = button(id.to_string(), t!(lang, "Reply", "Responder"), Role::Neutral);
    action.input = text_input(&placeholder, item.card.kind != CardKind::Provide);
    action.attachments = true;
    if let Some(destination) = interaction.card.secret_destination.as_ref().filter(|_| answers && item.card.kind == CardKind::Provide) {
        action.input = Input::Text {
            placeholder: tf!(lang, "Value of {variable}…", "Valor de {variable}…", variable = destination.variable),
            required: true, multiline: false, secret: true,
        };
        action.attachments = false;
    }
    action.stamp = Some(if answers { t!(lang, "You answered", "Respondiste") } else { t!(lang, "Sent", "Enviado") }.into());
    action.key = (context.client != Client::Ios).then(|| "r".into());
    action.enabled = !interaction.withdrawn;
    Some(action)
}

/// Words written under an open question to the user are its answer, whoever asked it, held by
/// Claude Code or not.
fn answered_by_reply(interaction: &Interaction) -> bool {
    matches!(interaction.recipient, Recipient::User)
        && matches!(interaction.payload, InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. })
}

// ---------------------------------------------------------------------------------------------
// The detail: content, context, history
// ---------------------------------------------------------------------------------------------

fn fenced(text: &str, language: &str) -> String {
    let longest_run = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest_run + 1).max(3));
    format!("{fence}{language}\n{}\n{fence}", text.trim_end())
}

fn markdown(text: String) -> Item {
    Item::Markdown(Markdown { text, truncated: false, more: None, commentable: false })
}

fn commentable_markdown(text: String) -> Item {
    Item::Markdown(Markdown { text, truncated: false, more: None, commentable: true })
}

/// Takes the raw detail Alondra wrote out of its own card's content, for the clients that fold it
/// after everything else.
fn take_technical_detail(item: &InboxItem, context: &RenderContext<'_>, content: &mut Vec<Item>) -> Option<String> {
    interaction_of(item, context.domain).filter(|interaction| interaction.author == Author::System)?;
    let (at, plain, detail) = content.iter().enumerate().find_map(|(at, item)| {
        let Item::Markdown(markdown) = item else { return None };
        alondra_domain_model::start_problem::split_technical_detail(&markdown.text, context.lang)
            .map(|(plain, detail)| (at, plain.to_owned(), detail.to_owned()))
    })?;
    if plain.is_empty() {
        content.remove(at);
    } else {
        content[at] = markdown(plain);
    }
    Some(detail)
}

fn content_items(item: &InboxItem, context: &RenderContext<'_>) -> Vec<Item> {
    let lang = context.lang;
    let domain = context.domain;
    let Some(interaction) = interaction_of(item, domain) else { return vec![] };
    let mut out = main_content_items(item, context);
    out.extend(counted_names(interaction, domain, lang).map(markdown));
    if !reads_in_order(interaction, domain)
        && domain.holds.get(&interaction.id).is_none_or(|hold| *hold == Hold::Question)
        && let InteractionPayload::Question { options, .. } = &interaction.payload
    {
        for option in options {
            let (label, description) = fixed_option_text(interaction, option, lang);
            if let Some(description) = description.filter(|text| !text.trim().is_empty()) {
                out.push(markdown(format!("{label}\n\n{description}")));
            } else if label.chars().count() > 40 {
                out.push(markdown(label));
            }
        }
    }
    out
}

fn technical_detail(said: &str, lang: Lang) -> String {
    format!("## {}\n\n{}", t!(lang, "Technical detail", "Detalle técnico"), said.trim())
}

/// The last words of a node stopped past the limit, then what it lacks, as Alondra keeps it.
fn stopped_card_detail(interaction: &Interaction, lang: Lang) -> Option<String> {
    let (lacks, said) = alondra_domain_model::stopped_card_parts(interaction)?;
    let said = said.map(|said| tf!(lang, "## The last thing it said\n\n{said}\n\n", "## Lo último que dijo\n\n{said}\n\n"));
    Some(format!("{}{}", said.unwrap_or_default(), technical_detail(lacks, lang)))
}

fn main_content_items(item: &InboxItem, context: &RenderContext<'_>) -> Vec<Item> {
    let lang = context.lang;
    let domain = context.domain;
    let Some(interaction) = interaction_of(item, domain) else { return vec![] };
    if says_it_all(interaction) { return vec![]; }
    if alondra_domain_model::is_stopped_card(interaction) {
        return stopped_card_detail(interaction, lang).into_iter().map(markdown).collect();
    }
    let mut out = vec![];
    let shown = front_content(interaction);
    let content = shown.as_deref().filter(|content| !without_included_files(&content.body).trim().is_empty());
    if reviewed_revision(interaction).is_some() {
        out.extend(content.map(|content| markdown(without_included_files(&content.body).to_owned())));
        out.extend(kept_at(interaction, lang));
        return out;
    }
    if let Some(content) = spec_change_card(interaction, domain, lang).and_then(|card| card.content) {
        out.push(markdown(content.body));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::CloseProblem))
        && let Some(card) = alondra_domain_model::close_problem::CloseProblem::from_body(&interaction.body)
    {
        out.push(markdown(card.detail(lang)));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::MergedUnproven))
        && let Some(card) = alondra_domain_model::close_problem::MergedUnproven::from_body(&interaction.body)
    {
        out.push(markdown(card.detail(lang)));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::DiscardWorktrees))
        && let Some(card) = alondra_domain_model::discard_worktrees::DiscardWorktrees::from_body(&interaction.body)
    {
        out.push(markdown(card.detail(lang)));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::OpenPrDelivery))
        && let Some(card) = alondra_domain_model::open_pr_delivery::OpenPrDelivery::from_body(&interaction.body)
    {
        out.push(markdown(card.detail(lang, &[])));
        return out;
    }
    if let Some(content) = start_problem_card(interaction, domain, lang).and_then(|card| card.content) {
        out.push(markdown(content.body));
        return out;
    }
    if interaction.author == Author::System && matches!(interaction.system_card,
        Some(SystemCard::LaunchRefusedAnew { .. } | SystemCard::NewSessionCancelled | SystemCard::WorktreeUnrecoverable))
    {
        let said = content.map_or(interaction.body.as_str(), |content| content.body.as_str());
        out.push(markdown(technical_detail(said, lang)));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::RequestDone))
        && let Some(card) = alondra_domain_model::request_outcome::DoneCard::from_body(&interaction.body)
    {
        out.extend(card.full_summary().map(|summary| markdown(summary.into())));
        let only_the_subject = matches!(card.tasks.as_slice(), [task] if !task.cancelled && !task.pending && task.absorbed_into.is_none() && names_the_subject(interaction, domain, &task.title));
        let tasks: Vec<Fact> = card.tasks.iter().map(|task| {
            let (label, mut value) = alondra_domain_model::request_outcome::DoneCard::task_line(task, lang);
            if let Some(cancelled) = context.domain.tasks.get(&alondra_domain_model::TaskId(task.id.clone())).filter(|_| task.cancelled && task.absorbed_into.is_none()) {
                value = format!("{value} — {}", super::task_state::cancel_reason(cancelled, context));
            }
            let target = task.absorbed_into.as_ref().map_or(task.id.as_str(), |task| task.id.as_str());
            Fact { kind: None, label, value, tone: (!task.cancelled && !task.pending).then_some(Tone::Success), link: Some(Link::View { key: format!("task:{target}") }) }
        }).collect();
        if !only_the_subject && !tasks.is_empty() {
            out.push(Item::Facts(Facts { items: tasks }));
        }
        let links = card.pr_links();
        if !links.is_empty() {
            out.push(markdown(links.join(" · ")));
        }
        out.extend(card.tasks.iter().filter(|task| !task.cancelled && !task.pending).filter_map(|task| task.result.as_ref()).map(|result| markdown(result.clone())));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::RequestTasks))
        && let Some(card) = alondra_domain_model::request_outcome::TasksCard::from_body(&interaction.body)
    {
        let only_the_subject = matches!(card.tasks.as_slice(), [task] if task.after.is_empty() && task.priority.is_normal() && names_the_subject(interaction, domain, &task.title));
        out.extend((!only_the_subject).then(|| Item::Facts(Facts { items: card.tasks.iter().enumerate().map(|(i, task)| {
            let (label, value) = card.task_line(i, lang);
            Fact { kind: None, label, value, tone: None, link: Some(Link::View { key: format!("task:{}", task.id) }) }
        }).collect() })));
        return out;
    }
    if interaction.author == Author::System
        && matches!(interaction.system_card, Some(SystemCard::BatchProblem { .. }))
        && let Some(card) = alondra_domain_model::orchestrator_batch::BatchProblem::from_body(&interaction.body)
    {
        out.push(markdown(card.detail(lang)));
        return out;
    }
    let plan_held = domain.holds.get(&interaction.id) == Some(&Hold::Plan);
    if let Some(command) = super::permission_card::command(interaction, domain) {
        out.push(markdown(fenced(command, "")));
    } else if let Some(content) = content {
        let body = without_included_files(&content.body);
        if plan_held {
            out.push(commentable_markdown(body.to_owned()));
            return out;
        }
        if proposed_plan(interaction).is_some() {
            out.push(commentable_markdown(body.to_owned()));
            return out;
        }
        out.push(markdown(match content.kind {
            DomainContent::Command => fenced(body, ""),
            DomainContent::Diff if summary::diff_stats(body).is_some() => fenced(body, "diff"),
            _ => body.to_owned(),
        }));
    }
    if !matches!(interaction.payload, InteractionPayload::Delivery { is_final: true, .. }) {
        out.extend(kept_at(interaction, lang));
    }
    if domain.holds.get(&interaction.id) == Some(&Hold::Permission) {
        if let Some(line) = interaction.card.allow_for_task.as_ref().and_then(|offer| super::allow_for_task::refusal(offer, lang)) {
            out.push(markdown(line));
        }
        if let Some(line) = interaction.card.allow_always.as_ref().and_then(|offer| super::allow_always::refusal(offer, lang)) {
            out.push(markdown(line));
        }
        if context.live.allow_always_missing.contains(&interaction.id.0) {
            out.push(markdown(t!(lang, "Claude Code did not save these rules, so this command will keep asking.",
                "Claude Code no guardó estas reglas, así que este comando seguirá preguntando.").into()));
        }
    }
    out
}

/// A document a card carries: its own screen, never part of the card's text.
pub(super) struct CardDocument {
    pub label: String,
    pub title: String,
    pub key: String,
    /// What the screen shows when the document lives inside the card rather than as a revision.
    pub markdown: Option<String>,
}

/// The documents of a card, in order: the revisions it delivers or asks about, the report beside
/// the plan it proposes, and the files its words cite.
pub(super) fn documents(interaction: &Interaction, domain: &DomainState, lang: Lang) -> Vec<CardDocument> {
    let mut revisions: Vec<&DocumentRevisionId> = targets_of(interaction).iter().filter_map(|target| match target {
        DeliveryTarget::DocumentRevision { revision_id, .. } => Some(revision_id),
        _ => None,
    }).collect();
    if let Some(InteractionSubject::DocumentReview { revision_id, .. }) = &interaction.subject
        && !revisions.contains(&revision_id)
    {
        revisions.push(revision_id);
    }
    let mut out: Vec<CardDocument> = revisions.into_iter().filter_map(|revision_id| {
        let revision = domain.document_revisions.get(revision_id)?;
        let document = domain.documents.get(&revision.document_id)?;
        Some(CardDocument {
            label: t!(lang, "Document", "Documento").into(),
            title: document.title.clone(),
            key: format!("document:{revision_id}"),
            markdown: None,
        })
    }).collect();
    let id = &interaction.id.0;
    let plan = proposed_plan(interaction);
    let content = interaction.shown_content();
    if plan.is_some()
        && let Some(report) = content.as_deref().map(|content| without_included_files(&content.body).trim()).filter(|report| !report.is_empty())
    {
        out.push(CardDocument {
            label: t!(lang, "Report", "Informe").into(),
            title: t!(lang, "Findings", "Conclusiones").into(),
            key: format!("document:{id}.report"),
            markdown: Some(report.to_owned()),
        });
    }
    let cited = content.iter().flat_map(|content| included_files(&content.body)).chain(plan.into_iter().flat_map(included_files));
    out.extend(cited.enumerate().map(|(n, (path, markdown))| CardDocument {
        title: first_heading(&markdown).unwrap_or_else(|| path.clone()),
        label: path,
        key: format!("document:{id}.file-{}", n + 1),
        markdown: Some(markdown),
    }));
    out
}

/// The plan a final result proposes: the card is that plan, and its report goes with it as a
/// document, so accepting a report and approving a plan are never the same button.
fn proposed_plan(interaction: &Interaction) -> Option<&str> {
    interaction.card.plan.as_deref().map(str::trim).filter(|plan| !plan.is_empty())
}

/// What the card puts in front of the user: the plan a result proposes, else its content.
fn front_content(interaction: &Interaction) -> Option<std::borrow::Cow<'_, alondra_domain_model::CardContent>> {
    match proposed_plan(interaction) {
        Some(plan) => Some(std::borrow::Cow::Owned(alondra_domain_model::CardContent { kind: DomainContent::Plan, summary: None, body: plan.to_owned() })),
        None => interaction.shown_content(),
    }
}

fn first_heading(markdown: &str) -> Option<String> {
    markdown.lines().find_map(|line| line.strip_prefix("# ")).map(str::trim).filter(|title| !title.is_empty()).map(str::to_owned)
}

fn documents_section(item: &InboxItem, context: &RenderContext<'_>) -> Option<super::Section> {
    let interaction = interaction_of(item, context.domain)?;
    let items: Vec<Fact> = documents(interaction, context.domain, context.lang).into_iter().map(|document| Fact {
        kind: None,
        label: document.label,
        value: document.title,
        tone: None,
        link: Some(Link::View { key: document.key }),
    }).collect();
    (!items.is_empty()).then(|| super::common::section(
        "documents",
        Some(t!(context.lang, "Documents", "Documentos").into()),
        vec![Item::Facts(Facts { items })],
    ))
}

/// Where Alondra keeps the whole result, which outlives the node's session.
fn kept_at(interaction: &Interaction, lang: Lang) -> Option<Item> {
    let path = interaction.card.kept_at.as_deref()?;
    Some(markdown(format!("{} `{path}`", t!(lang, "Kept in", "Guardado en"))))
}

fn live_pr<'a>(pr: &PullRequest, context: &'a RenderContext<'_>) -> Option<&'a super::LivePullRequest> {
    context.live.pull_requests.iter().find(|detail| detail.id == pr.id.0)
}

/// Task ids are internal: wherever a node wrote one, the reader sees the task's title.
fn humanize_task_ids(text: &str, domain: &DomainState) -> String {
    let is_id_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_id_char) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(|c: char| !is_id_char(c)).unwrap_or(tail.len());
        let word = &tail[..end];
        match domain.tasks.get(&word.into()) {
            Some(task) if word.starts_with("t-") => out.push_str(&task.title),
            _ => out.push_str(word),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// One line for everything the PR table used to say: repository, branches, size and checks.
fn pr_meta(pr: &PullRequest, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    let live = live_pr(pr, context);
    let branches = match live.and_then(|detail| detail.head_ref.as_deref()) {
        Some(head) => format!("{head} → {}", pr.base),
        None => format!("→ {}", pr.base),
    };
    let checks = live.and_then(|detail| super::pr_status::checks_summary(&detail.checks, lang)).map(|summary| summary.text);
    [Some(pr.repository.clone()), Some(branches), checks]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The node's report without the line that only points back at this PR.
fn without_pr_link(report: &str, pr: &PullRequest) -> String {
    let marker = format!("/pull/{}", pr.number);
    let kept = report
        .lines()
        .filter(|line| !(line.trim_start().to_ascii_lowercase().starts_with("pr:") && line.contains(&marker)))
        .collect::<Vec<_>>()
        .join("\n");
    kept.trim().to_owned()
}

/// A PR card: what failed in the checks, then the description folded away.
fn pr_sections(item: &InboxItem, context: &RenderContext<'_>) -> Option<Vec<super::Section>> {
    let lang = context.lang;
    let domain = context.domain;
    let interaction = interaction_of(item, domain)?;
    let pr = card_pr(item, interaction, domain)?;
    let (facts, checks) = pr_overview(pr, context);
    let shown = interaction.shown_content();
    let content = shown.as_deref().filter(|content| content.kind != DomainContent::Diff);
    let open_pr = (interaction.author == Author::System && matches!(interaction.system_card, Some(SystemCard::OpenPrDelivery)))
        .then(|| alondra_domain_model::open_pr_delivery::OpenPrDelivery::from_body(&interaction.body)).flatten();
    let failing = checks.filter(|checks| checks.items.iter().any(|check| check.state != CheckState::Pass));
    let named: Vec<&str> = failing.iter().flat_map(|checks| &checks.items).map(|check| check.name.as_str()).collect();
    let report = match open_pr {
        Some(card) => Some(card.detail(lang, &named)),
        None => content.map(|content| without_pr_link(&content.body, pr)),
    }.filter(|text| !text.is_empty());
    let live = live_pr(pr, context);
    let body = live.and_then(|detail| detail.body.as_deref()).unwrap_or_default();
    let images = live.map(|detail| detail.images.as_slice()).unwrap_or_default();
    let report = report.map(|report| super::pr_images::show_in(&report, body, images, lang));
    let mut sections: Vec<super::Section> = other_prs_section(interaction, pr, context).into_iter().collect();
    if let Some(failing) = failing {
        sections.push(super::common::section("checks", None, vec![Item::Checks(failing)]));
    }
    let stack: Vec<Fact> = facts.items.into_iter().filter(|fact| fact.link.is_some()).collect();
    if !stack.is_empty() {
        sections.push(super::common::section("stack", None, vec![Item::Facts(Facts { items: stack })]));
    }
    if let Some(text) = report {
        sections.push(super::common::section(
            "description",
            Some(t!(lang, "Description", "Descripción").into()),
            vec![markdown(text)],
        ));
    }
    Some(sections)
}

fn context_items(item: &InboxItem, said: &[String], context: &RenderContext<'_>) -> Vec<Item> {
    let task = item.task_id.as_ref().and_then(|id| context.domain.tasks.get(id)).map(|task| task.title.clone());
    let node = item.agent_id.as_ref().map(|_| node_name(item, context));
    let node = node.filter(|node| task.as_deref().is_none_or(|task| !task.trim().eq_ignore_ascii_case(node.trim())));
    let line = [task, node].into_iter().flatten()
        .filter(|name| !said.iter().any(|said| said.trim().eq_ignore_ascii_case(name.trim())))
        .collect::<Vec<_>>().join(" · ");
    let mut items = changed_since_accepted(item, context);
    items.extend(merge_not_applied(item, context));
    items.extend(stack_notices(item, context));
    let under_title = interaction_of(item, context.domain).is_some_and(|interaction| reads_in_order(interaction, context.domain));
    if !line.is_empty() && !under_title {
        let link = item.task_id.as_ref().map(|id| Link::View { key: format!("task:{id}") });
        items.push(Item::Facts(Facts { items: vec![Fact { kind: None, label: t!(context.lang, "Task", "Tarea").into(), value: line, tone: None, link }] }));
    }
    items
}

/// The points of the task's approved plan its final delivery marked done, each with the evidence
/// under it.
fn plan_points(item: &InboxItem, context: &RenderContext<'_>) -> Option<(String, Vec<Item>)> {
    let lang = context.lang;
    let domain = context.domain;
    let interaction = interaction_of(item, domain)?;
    let marks = domain.checklist_marks.get(&interaction.id)?;
    let Scope::Task { task_id } = &interaction.scope else { return None };
    let items = domain.checklists.get(task_id).map(|checklist| checklist.items.as_slice()).unwrap_or_default();
    let repository = card_pr(item, interaction, domain)
        .or_else(|| pr_targets(interaction, domain).into_iter().next().map(|(pr, _)| pr))
        .or_else(|| domain.tasks.get(task_id).and_then(|task| domain.main_pr(task))).map(|pr| {
        context.live.pull_requests.iter().find(|detail| detail.id == pr.id.0).and_then(|detail| detail.url.as_deref())
            .and_then(|url| url.rsplit_once("/pull/")).map(|(base, _)| base.to_owned())
            .unwrap_or_else(|| format!("https://{}/{}", pr.host, pr.repository))
    });
    let bare = |id: String, icon: Icon, title: String, subtitle: Option<String>| {
        let mut row: Row = super::common::row(&id, "", icon, title, subtitle);
        row.link = None;
        row
    };
    let mut points = marks.iter().map(|mark| {
        let text = items.iter().find(|point| point.id == mark.item).map(|point| point.text.clone())
            .unwrap_or_else(|| tf!(lang, "Point {n}", "Punto {n}", n = mark.item));
        let mut row = bare(format!("plan-{}", mark.item), Icon::Check, text, None);
        row.children = mark.evidence.iter().enumerate().map(|(n, evidence)| {
            let value = evidence.value.trim();
            let (icon, label, shown) = match evidence.kind {
                EvidenceKind::Commit => (Icon::Branch, "Commit", ""),
                EvidenceKind::Test => (Icon::Check, "Test", value),
                EvidenceKind::Command => (Icon::Action, t!(lang, "Command", "Comando"), value),
                EvidenceKind::Screenshot => (Icon::Attachment, t!(lang, "Screenshot", "Captura"),
                    interaction.attachments.iter().find(|a| a.id == value).map_or(value, |a| a.name.as_str())),
                EvidenceKind::Pr => (Icon::PullRequest, "PR", value),
                EvidenceKind::File => (Icon::Document, t!(lang, "File", "Archivo"), value),
                EvidenceKind::Link => (Icon::Notice, t!(lang, "Link", "Enlace"), value),
                EvidenceKind::Scenario => (Icon::Check, t!(lang, "Scenario", "Escenario"), value),
            };
            let detail = match evidence.kind {
                EvidenceKind::Scenario => super::spec_delivery::evidence_state(interaction, value, context).or_else(|| evidence.detail.clone()),
                _ => evidence.detail.clone(),
            };
            let title = if shown.is_empty() { label.to_owned() } else { format!("{label} · {}", clip(shown, 120)) };
            let mut child = bare(format!("plan-{}-{n}", mark.item), icon, title, detail.as_deref().map(|d| clip(d, 240)));
            child.depth = 1;
            child.link = match evidence.kind {
                EvidenceKind::Commit => repository.as_ref().map(|base| Link::Url { url: format!("{base}/commit/{value}") }),
                EvidenceKind::Link if value.starts_with("https://") || value.starts_with("http://") => Some(Link::Url { url: value.into() }),
                _ => None,
            };
            child
        }).collect();
        Item::Row(row)
    }).collect::<Vec<_>>();
    points.extend(items.iter().filter(|item| !marks.iter().any(|mark| mark.item == item.id)).map(|item| {
        Item::Row(bare(format!("plan-pending-{}", item.id), Icon::Schedule, item.text.clone(),
            Some(t!(lang, "Pending after merge", "Pendiente tras el merge").into())))
    }));
    let total = items.len().max(marks.len());
    let title = tf!(lang, "Approved plan · {done} of {total} done", "Plan aprobado · {done} de {total} hechos", done = marks.len(), total = total);
    Some((title, points))
}

fn history_rows(item: &InboxItem, context: &RenderContext<'_>) -> Vec<Item> {
    let lang = context.lang;
    let Some(interaction) = interaction_of(item, context.domain) else { return vec![] };
    let mut rows = vec![];
    let mut row = |id: String, icon: Icon, title: String, subtitle: Option<String>| {
        let mut row: Row = super::common::row(&id, "", icon, title, subtitle);
        row.link = None;
        rows.push(Item::Row(row));
    };
    if let Some(clarification) = &interaction.clarification {
        row(
            "clarification".into(),
            Icon::History,
            t!(lang, "You asked for clarification", "Pediste una aclaración").into(),
            clarification.text.as_ref().map(|text| clip(text, 240)),
        );
    }
    match &interaction.payload {
        InteractionPayload::Question { options, answer: Some(answer) }
        | InteractionPayload::ActionRequest { options, answer: Some(answer) } => {
            let label = options.iter().find(|option| option.id == answer.option_id).map(|option| fixed_option_text(interaction, option, lang).0);
            let text = answer.inputs.values().find_map(|value| match value {
                alondra_domain_model::InputValue::Text(text) => Some(clip(text, 240)),
                _ => None,
            });
            row(
                "answer".into(),
                Icon::Check,
                match label {
                    Some(label) => tf!(lang, "Answered · {option}", "Respondida · {option}", option = label),
                    None => t!(lang, "Answered", "Respondida").into(),
                },
                text,
            );
        }
        InteractionPayload::Delivery { acceptance, feedback, .. } => {
            for (index, feedback) in feedback.iter().enumerate() {
                use alondra_domain_model::Instruction;
                if let Some(failure) = &feedback.merge_failure {
                    row(format!("feedback-{index}"), Icon::History,
                        tf!(lang, "Alondra couldn't merge #{number}", "Alondra no pudo hacer merge de la #{number}", number = failure.number),
                        Some(clip(&failure.reason, 240)));
                    continue;
                }
                let title = match feedback.instruction {
                    Instruction::Changes => t!(lang, "You asked for changes", "Pediste cambios"),
                    Instruction::Question => t!(lang, "You asked a question", "Hiciste una pregunta"),
                    Instruction::Reply => t!(lang, "You replied", "Respondiste"),
                    Instruction::Conflicts => t!(lang, "Conflicts were reported", "Se comunicaron los conflictos"),
                };
                row(format!("feedback-{index}"), Icon::History, title.into(), Some(clip(&feedback.body, 240)));
            }
            if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) {
                row("acceptance".into(), Icon::Check, t!(lang, "You accepted it", "Lo aceptaste").into(), None);
            }
        }
        _ => {}
    }
    rows
}

// ---------------------------------------------------------------------------------------------
// Pull requests
// ---------------------------------------------------------------------------------------------

/// A pull request's facts and checks, for its card and for its own view.
pub(super) fn pr_overview(pr: &PullRequest, context: &RenderContext<'_>) -> (Facts, Option<Checks>) {
    let lang = context.lang;
    let live = context.live.pull_requests.iter().find(|detail| detail.id == pr.id.0);
    let fact = |label: &str, value: String| Fact { kind: None, label: label.into(), value, tone: None, link: None };
    let mut facts = vec![
        fact(t!(lang, "Repository", "Repositorio"), format!("{} #{}", pr.repository, pr.number)),
        fact(t!(lang, "Base", "Base"), pr.base.clone()),
    ];
    if let Some(head) = live.and_then(|detail| detail.head_ref.clone()) {
        facts.push(fact(t!(lang, "Head", "Rama"), head));
    }
    if let Some(stacked) = live.and_then(|detail| detail.stacked_on.as_deref()) {
        facts.push(Fact {
            kind: None,
            label: t!(lang, "Stacked on", "Depende de").into(),
            value: context
                .domain
                .pull_requests
                .get(&PrId(stacked.into()))
                .map_or_else(|| stacked.into(), |upstream| format!("#{}", upstream.number)),
            tone: Some(Tone::Warning),
            link: Some(Link::View { key: format!("pull_request:{stacked}") }),
        });
    }
    let checks = live.and_then(|detail| {
        super::pr_status::checks_summary(&detail.checks, lang).map(|summary| Checks {
            summary: Some(summary),
            items: super::pr_status::ordered(&detail.checks).into_iter().map(|check| Check { name: check.name, state: check.state }).collect(),
            link: None,
        })
    });
    (Facts { items: facts }, checks)
}

#[cfg(test)]
mod delivery_action_tests {
    use super::*;

    #[test]
    fn a_delivery_does_not_offer_merge_or_feedback_without_a_validated_action() {
        let domain = crate::domain_fixtures::two_open_prs();
        let index = alondra_domain_model::ReadIndex::build(&domain);
        let live = super::super::LiveSnapshot::default();
        let context = RenderContext { domain: &domain, index: &index, live: &live, client: Client::Tui, lang: Lang::En,
            transport: super::super::Transport::Loopback, cursor: "", rendered_at: "" };
        let mut item = index.cards()[0].clone();
        item.available_actions.clear();
        let card = from_item(&item, &context, true).unwrap();
        for action in card.actions.into_iter().chain(card.more).chain(card.reply).map(Action::from) {
            assert!(!["merge:", "changes:", "accept:"].iter().any(|prefix| action.id.starts_with(prefix)),
                "an absent guard result must not enable a button: {action:?}");
        }
    }
}

#[cfg(test)]
mod model_change_notice_tests {
    use super::*;
    #[test]
    fn a_positive_model_refusal_is_localized_information_and_cannot_be_forged_by_an_agent() {
        let mut interaction = Interaction { system_card: None,
            attachments: vec![], id: "native-model-change-selection-owned".into(), scope: Scope::Task { task_id: "task".into() },
            author: Author::System, recipient: Recipient::User, body: "native_code_cells_active".into(), blocking: false, subject: None,
            payload: InteractionPayload::Information { read_by: std::collections::BTreeSet::new() }, revision: 1, order: 1, withdrawn: false,
            card: CardSpec::derived(CardKind::Know, "The model change was not applied"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        };
        for code in ["native_code_cells_active", "native_model_control_rejected"] {
            interaction.body = code.into();
            let english = model_change_not_applied_text(&interaction, Lang::En).unwrap();
            let spanish = model_change_not_applied_text(&interaction, Lang::Es).unwrap();
            assert!(english.1.contains("requested model")); assert!(spanish.1.contains("modelo solicitado"));
            assert_ne!(english, spanish); assert!(!interaction.blocking);
        }
        interaction.author = Author::Agent { agent_id: "untrusted".into() };
        assert!(model_change_not_applied_text(&interaction, Lang::En).is_none());
    }
}
