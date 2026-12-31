// implements: delivery-card
//! The section «Specs» of a delivery: each scenario the delivered work is about with the engine's
//! state of its validations, the test that declares it, the suite that ran it and its result, and
//! what the validator judged, always labelled a judgment; then the files the branch changed outside
//! the task's components and the reference prose it changed. It shows what Alondra read of the
//! delivered commit when the delivery passed the gate, never what an agent says.
use super::{ActionBar, 
    common,
    spec_sheet::{lanes, line, picture, spec_sheet, Source, Version},
    text::{t, tf},
    BuildError, Fact, Facts, Icon, Item, Link, Markdown, Notice, RenderContext, Section, SheetAnchor, SheetPart, SheetPartKind, SheetResult, SheetScenario, SheetVerdict, SpecSheet, Tone, View,
};
use alondra_domain_model::spec_card;
use alondra_domain_model::specs::{engine, StoredImage};
use alondra_domain_model::{clip, DeliveredScenario, DeliveredSpec, DeliveredValidation, DeliveredVerdict, Interaction, InteractionPayload, Scope, Task, ValidationKind, ValidationState, ValidationVerdict};

fn plain(text: String) -> Item {
    Item::Markdown(Markdown { text, truncated: false, more: None, commentable: false })
}

fn notice(text: String, tone: Tone) -> Item {
    Item::Notice(Notice { text, tone, action: None })
}

/// An engine state in plain words.
pub(super) fn state_word(state: &str, context: &RenderContext<'_>) -> &'static str {
    let lang = context.lang;
    match state {
        "valid" => t!(lang, "valid", "válido"),
        "missing" => t!(lang, "never validated", "sin validar"),
        "stale" => t!(lang, "out of date", "caducado"),
        "unmet" => t!(lang, "not met", "no se cumple"),
        "failed" => t!(lang, "failed", "falló"),
        "uncovered" => t!(lang, "no test declares it", "ningún test lo declara"),
        _ => t!(lang, "unknown", "desconocido"),
    }
}

fn verdict_word(verdict: ValidationVerdict, context: &RenderContext<'_>) -> &'static str {
    match verdict {
        ValidationVerdict::Met => t!(context.lang, "met", "se cumple"),
        ValidationVerdict::Unmet => t!(context.lang, "not met", "no se cumple"),
        ValidationVerdict::Incomplete => t!(context.lang, "could not run", "no se pudo ejecutar"),
    }
}

/// A check of a scenario in plain words, with its method when Probata names one (`check:unit`).
fn check_word(kind: &str, context: &RenderContext<'_>) -> String {
    let (kind, method) = kind.split_once(':').unwrap_or((kind, ""));
    let word = match kind {
        "passes" | "check" => t!(context.lang, "passes", "pasa"),
        "adequate" => t!(context.lang, "its test checks it", "su test lo comprueba"),
        "composition" => t!(context.lang, "its rules add up to it", "sus reglas la completan"),
        _ => t!(context.lang, "judgment", "juicio"),
    };
    if method.is_empty() { word.to_owned() } else { format!("{word} [{method}]") }
}

/// The task of a final delivery whose card this is.
fn delivery_task<'a>(interaction: &Interaction, context: &'a RenderContext<'_>) -> Option<&'a Task> {
    if !matches!(interaction.payload, InteractionPayload::Delivery { is_final: true, .. }) {
        return None;
    }
    let Scope::Task { task_id } = &interaction.scope else { return None };
    context.domain.tasks.get(task_id)
}

/// The task of a final delivery and what its validation delivered, when it delivered one.
pub(super) fn delivery_task_of<'a>(interaction: &Interaction, context: &'a RenderContext<'_>) -> Option<(&'a Task, &'a DeliveredValidation)> {
    let task = delivery_task(interaction, context)?;
    Some((task, task.validation.delivered(&interaction.id)?))
}

/// Whether every validation of a scenario is valid on the delivered commit.
fn all_valid(scenario: &DeliveredScenario) -> bool {
    scenario.states.iter().all(|(_, state)| state == "valid")
}

/// How a scenario of a delivery stands, from what needs a look first to what a test showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ScenarioState {
    Validating,
    NotValidated,
    EvidenceUnavailable,
    ByJudgment,
    Validated,
}

fn state_of(scenario: &DeliveredScenario, validating: bool) -> ScenarioState {
    let unavailable = scenario.judged.as_deref() == Some("capture")
        && scenario.verdicts.iter().any(|verdict| matches!(verdict.kind, ValidationKind::Judged | ValidationKind::Person) && verdict.captures.iter().all(|capture| capture.image.is_none()));
    if validating {
        ScenarioState::Validating
    } else if !all_valid(scenario) {
        ScenarioState::NotValidated
    } else if unavailable {
        ScenarioState::EvidenceUnavailable
    } else if scenario.judged.is_some() {
        ScenarioState::ByJudgment
    } else {
        ScenarioState::Validated
    }
}

fn line_of(state: ScenarioState, lang: super::Lang) -> super::SheetLine {
    match state {
        ScenarioState::Validating => line(Icon::History, Tone::Info, t!(lang, "Validating now", "Validando ahora"), None),
        ScenarioState::NotValidated => line(Icon::Warning, Tone::Warning, t!(lang, "Not validated", "Sin validar"), None),
        ScenarioState::EvidenceUnavailable => line(Icon::Notice, Tone::Warning, t!(lang, "Evidence not available", "Evidencia no disponible"), None),
        ScenarioState::ByJudgment => line(Icon::Question, Tone::Info, t!(lang, "By judgment", "Por juicio"), None),
        ScenarioState::Validated => line(Icon::Check, Tone::Success, t!(lang, "Validated", "Validado"), None),
    }
}

/// The result of a scenario inside its sheet: its state, each check, the tests that declare it and
/// what the validator judged.
fn result(scenario: &DeliveredScenario, delivered: &DeliveredValidation, validating: bool, context: &RenderContext<'_>) -> SheetResult {
    let lang = context.lang;
    let state = line_of(state_of(scenario, validating), lang);
    let checks = scenario.states.iter().map(|(kind, state)| {
        let (icon, tone) = if state == "valid" { (Icon::Check, Tone::Success) } else { (Icon::Warning, Tone::Warning) };
        line(icon, tone, format!("{}: {}", check_word(kind, context), state_word(state, context)), None)
    }).collect();
    let tests = scenario.tests.iter().map(|test| {
        let name = test.name.as_deref().map(|name| format!(" · {name}")).unwrap_or_default();
        let ran = test.suites.iter().map(|suite| {
            let shown = delivered.suites.iter().find(|s| s.id == *suite);
            let result = shown.and_then(|s| s.verdict).map(|v| verdict_word(v, context)).unwrap_or_else(|| shown.map_or(t!(lang, "not run", "sin ejecutar"), |s| state_word(&s.state, context)));
            tf!(lang, "suite {suite}: {result}", "suite {suite}: {result}")
        }).collect::<Vec<_>>().join(" · ");
        line(Icon::Document, Tone::Neutral, format!("Test · {}:{}{name}", test.path, test.line), (!ran.is_empty()).then_some(ran))
    }).collect();
    let verdicts = scenario.verdicts.iter().map(|verdict| verdict_of(&scenario.id, verdict, context)).collect();
    SheetResult { state, checks, tests, verdicts }
}

fn verdict_of(id: &str, verdict: &DeliveredVerdict, context: &RenderContext<'_>) -> SheetVerdict {
    let lang = context.lang;
    let what = spec_card::kind_name(verdict.kind, lang);
    let (icon, tone) = match verdict.verdict {
        ValidationVerdict::Met => (Icon::Question, Tone::Info),
        _ => (Icon::Warning, Tone::Warning),
    };
    let nearest = verdict.nearest_wrong.as_deref().filter(|_| verdict.kind == ValidationKind::Adequate);
    let evidence = if verdict.captures.is_empty() {
        verdict.evidence.iter().map(|path| capture(id, path, None, verdict.kind, context)).collect()
    } else {
        verdict.captures.iter().map(|kept| capture(id, &kept.path, kept.image.as_ref(), verdict.kind, context)).collect()
    };
    SheetVerdict {
        line: line(icon, tone, tf!(lang, "Judgment · {what}: {result}", "Juicio · {what}: {result}", result = verdict_word(verdict.verdict, context)), None),
        reasoning: verdict.reasoning.as_deref().map(|reasoning| clip(reasoning, 1200)),
        nearest_label: nearest.map(|_| t!(lang, "Nearest wrong behaviour these tests still accept", "Lo más cercano a un error que estos tests aún aceptan").to_owned()),
        nearest_wrong: nearest.map(|nearest| clip(nearest, 1200)),
        evidence,
    }
}

fn capture(scenario: &str, path: &str, image: Option<&StoredImage>, judged: ValidationKind, context: &RenderContext<'_>) -> SheetPart {
    let lang = context.lang;
    let title = tf!(lang, "Evidence · {path}", "Evidencia · {path}");
    let id = format!("evidence:{scenario}:{path}");
    SheetPart {
        kind: SheetPartKind::Mockup,
        name: path.to_owned(),
        alt: match judged {
            ValidationKind::Person => tf!(lang, "Capture {path} you judged for {scenario}", "Captura {path} que juzgaste para {scenario}"),
            _ => tf!(lang, "Capture {path} the validator judged for {scenario}", "Captura {path} que el validador juzgó para {scenario}"),
        },
        mark: None,
        code: None,
        picture: image.map(picture),
        unavailable: image.is_none().then(|| t!(lang, "Evidence not available: Alondra keeps no image of it.", "Evidencia no disponible: Alondra no guarda su imagen.").to_owned()),
        anchor: Some(SheetAnchor { id: id.clone(), quote: format!("{scenario} · {path}") }),
        edit: None,
        title,
        id,
    }
}

/// A scenario of a delivery recorded before Alondra kept its spec files: its title and steps.
fn plain_scenario(scenario: &DeliveredScenario, context: &RenderContext<'_>) -> SheetScenario {
    let steps: Vec<engine::Step> = scenario.steps.iter().map(|step| {
        let (word, text) = step.split_once(' ').unwrap_or((step, ""));
        let keyword = [engine::Keyword::Given, engine::Keyword::When, engine::Keyword::Then, engine::Keyword::And, engine::Keyword::But]
            .into_iter().find(|keyword| keyword.as_str() == word).unwrap_or(engine::Keyword::And);
        engine::Step { keyword, text: text.to_owned(), doc: None, table: vec![] }
    }).collect();
    SheetScenario {
        id: scenario.id.clone(),
        title: scenario.title.clone(),
        kind: if scenario.judged.is_some() { t!(context.lang, "judgment", "juicio").into() } else { "test".into() },
        mark: None,
        collapsed: false,
        lanes: lanes(&steps, context.lang),
        examples: None,
        parts: vec![],
        result: None,
        anchor: Some(SheetAnchor { id: format!("scenario:{}", scenario.id), quote: format!("{} · {}", scenario.id, scenario.title) }),
        edit: None,
        add: vec![],
    }
}

pub(super) fn delivered_sheet(spec: &DeliveredSpec, delivered: &DeliveredValidation, task: &Task, step_marks: bool, context: &RenderContext<'_>) -> SpecSheet {
    let lang = context.lang;
    let after = |path: &str| spec.parts.get(path).cloned();
    let before = |path: &str| spec.base_parts.get(path).cloned();
    let built = spec.source.as_deref().and_then(|source| spec_sheet(&Source {
        path: &spec.path,
        after: Some(Version { text: source, parts: &after }),
        before: spec.base.as_deref().map(|text| Version { text, parts: &before }),
        titles: &spec.decisions,
        step_marks,
    }, None, lang).ok());
    let mut sheet = built.unwrap_or_else(|| SpecSheet {
        id: format!("spec:{}", spec.id),
        spec: spec.id.clone(),
        title: spec.title.clone(),
        mark: None,
        explanation: String::new(),
        decisions: None,
        parts: vec![],
        background: None,
        scenarios: spec.scenarios.iter().map(|scenario| plain_scenario(scenario, context)).collect(),
        unchanged: None,
        empty: None,
        anchor: Some(SheetAnchor { id: format!("spec:{}", spec.id), quote: format!("{} · {}", spec.id, spec.title) }),
        edit: None,
        add: vec![],
        actions: vec![],
    });
    let running = |subject: &str| task.round_awaiting_validator()
        .is_some_and(|round| round.items.iter().any(|item| (item.subject == subject || item.subject.strip_prefix(subject).is_some_and(|method| method.starts_with(" ["))) && item.state == ValidationState::Running));
    let fill = |drawn: &mut SheetScenario| {
        let found = spec.scenarios.iter().find(|scenario| scenario.id == drawn.id);
        drawn.result = found.map(|found| result(found, delivered, running(&found.id), context));
        drawn.collapsed = true;
    };
    if let Some(folded) = sheet.unchanged.take() {
        sheet.scenarios.extend(folded.scenarios);
    }
    sheet.scenarios.iter_mut().for_each(fill);
    let rank = |scenario: &SheetScenario| {
        spec.scenarios.iter().find(|found| found.id == scenario.id).map_or(ScenarioState::NotValidated, |found| state_of(found, running(&found.id)))
    };
    sheet.scenarios.sort_by_key(|scenario| match rank(scenario) {
        ScenarioState::Validated => 2,
        ScenarioState::ByJudgment => 1,
        _ => 0,
    });
    sheet
}

/// The key of the view that opens one spec of a delivery.
fn spec_key(card: &alondra_domain_model::InteractionId, spec: &str) -> String {
    format!("{VIEW}:{}:{spec}", card.0)
}

pub(super) const VIEW: &str = "delivery_spec";

/// One spec of a delivery as a line of facts: how many of its scenarios are validated; opening it fetches them.
fn spec_fact(spec: &DeliveredSpec, card: &alondra_domain_model::InteractionId, lang: crate::Lang) -> Fact {
    let valid = spec.scenarios.iter().filter(|scenario| all_valid(scenario)).count();
    let counts = tf!(lang, "{valid} validated · {open} not validated", "{valid} validados · {open} sin validar", open = spec.scenarios.len() - valid);
    Fact { kind: None, label: spec.title.clone(), value: counts, tone: None, link: Some(Link::View { key: spec_key(card, &spec.id) }) }
}

/// The whole of one spec of a final delivery, as its row opens it: every scenario with its state and tests.
pub(super) fn spec_view(tail: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let (card, spec_id) = tail.split_once(':').ok_or(BuildError::InvalidKey)?;
    let interaction = context.domain.interactions.get(&alondra_domain_model::InteractionId(card.into())).ok_or(BuildError::NotFound)?;
    let (task, delivered) = delivery_task_of(interaction, context).ok_or(BuildError::NotFound)?;
    let spec = delivered.specs.iter().find(|spec| spec.id == spec_id).ok_or(BuildError::NotFound)?;
    let sheet = Item::SpecSheet(Box::new(delivered_sheet(spec, delivered, task, false, context)));
    Ok(common::view(VIEW, &format!("{VIEW}:{tail}"), Some(spec.title.clone()), context, vec![common::section("spec", None, vec![sheet])]))
}

/// What the delivery shows of its specs, or why it shows nothing; none for a task without specs.
pub(super) fn delivery_section(interaction: &Interaction, context: &RenderContext<'_>) -> Option<Section> {
    let lang = context.lang;
    let task = delivery_task(interaction, context)?;
    let mut items = vec![];
    if let Some(problem) = &task.specs.settings {
        items.push(notice(tf!(lang, "The project's alondra.toml cannot be read: {problem}", "No se puede leer el alondra.toml del proyecto: {problem}", problem = problem.located()), Tone::Warning));
    }
    match task.validation.delivered(&interaction.id) {
        Some(delivered) => items.extend(delivered_items(delivered, &interaction.id, context.lang, task, context)),
        None if task.round_awaiting_validator().is_some() => items.push(notice(
            t!(lang, "A validator is checking this work against its specs.", "Un validador está comprobando este trabajo contra sus specs.").into(), Tone::Info)),
        None if !task.validation.rounds.is_empty() => items.push(notice(
            t!(lang, "Evidence not available: Alondra did not keep what this delivery showed of its specs.", "Evidencia no disponible: Alondra no guardó lo que esta entrega mostraba de sus specs.").into(), Tone::Info)),
        None if task.specs.approved.is_some() => items.push(plain(t!(lang, "This change touches no spec.", "Este cambio no toca ninguna spec.").into())),
        None => {}
    }
    if task.validation.delivered(&interaction.id).is_some() && task.specs.approved.is_some() {
        items.push(Item::Actions(ActionBar { actions: vec![super::specs::see_specs(task, interaction, context)] }));
    }
    if items.is_empty() {
        return None;
    }
    let delivered = task.validation.delivered(&interaction.id);
    let title = delivered.map_or_else(|| "Specs".to_owned(), |delivered| specs_title(delivered, lang));
    let needs_look = task.specs.settings.is_some() || delivered.is_none_or(needs_look);
    Some(Section { collapsed: !needs_look, ..common::section("specs", Some(title), items) })
}

fn specs_title(delivered: &DeliveredValidation, lang: super::Lang) -> String {
    let scenarios = delivered.specs.iter().map(|spec| spec.scenarios.len()).sum::<usize>();
    let valid = delivered.specs.iter().flat_map(|spec| &spec.scenarios).filter(|scenario| all_valid(scenario)).count();
    match (scenarios, scenarios - valid) {
        (0, _) => "Specs".to_owned(),
        (_, 0) => tf!(lang, "Specs · {valid} validated", "Specs · {valid} validados"),
        (_, open) => tf!(lang, "Specs · {valid} validated · {open} not validated", "Specs · {valid} validados · {open} sin validar"),
    }
}

/// Whether something the delivery shows of its specs needs the reader.
fn needs_look(delivered: &DeliveredValidation) -> bool {
    !delivered.outside.is_empty()
        || delivered.suites.iter().any(|suite| suite.state != "valid")
        || delivered.specs.iter().flat_map(|spec| &spec.scenarios)
            .any(|scenario| !matches!(state_of(scenario, false), ScenarioState::ByJudgment | ScenarioState::Validated))
}

fn delivered_items(delivered: &DeliveredValidation, card: &alondra_domain_model::InteractionId, lang: crate::Lang, task: &Task, context: &RenderContext<'_>) -> Vec<Item> {
    let mut items = vec![];
    items.push(plain(if task.stages.staged {
        t!(lang, "Validated by a separate agent.", "Validado por otro agente.").into()
    } else {
        t!(lang, "Validated by the same agent that did the work.", "Validado por el mismo agente que hizo el trabajo.").into()
    }));
    let scenarios: usize = delivered.specs.iter().map(|spec| spec.scenarios.len()).sum();
    if scenarios == 0 {
        items.push(plain(t!(lang, "This change touches no spec.", "Este cambio no toca ninguna spec.").into()));
    }
    let valid = delivered.specs.iter().flat_map(|spec| &spec.scenarios).filter(|scenario| all_valid(scenario)).count();
    if scenarios > 0 {
        let yours = delivered.specs.iter().flat_map(|spec| &spec.scenarios).flat_map(|scenario| &scenario.verdicts).any(|verdict| verdict.kind == ValidationKind::Person);
        let judgment = if yours {
            t!(lang, "A judgment is a verdict, yours or a validator's, never a fact a test showed.", "Un juicio es un veredicto, tuyo o de un validador, nunca un hecho que mostró un test.")
        } else {
            t!(lang, "A judgment is a validator's verdict, never a fact a test showed.", "Un juicio es el veredicto de un validador, nunca un hecho que mostró un test.")
        };
        items.push(plain(tf!(lang, "**{valid} of {scenarios} scenarios validated** on commit `{head}`. {judgment}", "**{valid} de {scenarios} escenarios validados** en el commit `{head}`. {judgment}",
            head = &delivered.head[..delivered.head.len().min(7)])));
    }
    if !delivered.specs.is_empty() {
        items.push(Item::Facts(Facts { items: delivered.specs.iter().map(|spec| spec_fact(spec, card, lang)).collect() }));
    }
    if !delivered.suites.is_empty() {
        let suites = delivered.suites.iter().map(|suite| {
            let result = suite.verdict.map(|v| verdict_word(v, context)).unwrap_or_else(|| state_word(&suite.state, context));
            let mark = if suite.state == "valid" { "✓" } else { "!" };
            let last = suite.output.as_deref().and_then(|output| output.lines().last()).map(|line| format!(" · `{}`", clip(line, 200).replace('`', "'"))).unwrap_or_default();
            tf!(lang, "- {mark} `{id}`: {result}{last}", "- {mark} `{id}`: {result}{last}", id = suite.id)
        }).collect::<Vec<_>>();
        items.push(plain(format!("**{}**\n\n{}", t!(lang, "Suites", "Suites"), suites.join("\n"))));
    }
    if !delivered.outside.is_empty() {
        let said = match delivered.outside.len() {
            1 => t!(lang, "1 file changed outside the components of the task's specs: no spec states what it does.",
                "1 archivo cambiado fuera de los componentes de las specs de la tarea: ninguna spec dice qué hace.").to_owned(),
            n => tf!(lang, "{n} files changed outside the components of the task's specs: no spec states what they do.",
                "{n} archivos cambiados fuera de los componentes de las specs de la tarea: ninguna spec dice qué hacen."),
        };
        items.push(notice(said, Tone::Warning));
        let files = delivered.outside.iter().map(|path| format!("- `{path}`")).collect::<Vec<_>>();
        items.push(plain(files.join("\n")));
    }
    for section in &delivered.sections {
        items.push(plain(tf!(lang, "**Reference changed** · `{path}`", "**Referencia cambiada** · `{path}`", path = section.path)));
        items.push(plain(clip(&section.text, 4000)));
    }
    if delivered.ignored > 0 {
        items.push(notice(match delivered.ignored {
            1 => t!(lang, "Also 1 file the specs ignore.", "Además, 1 archivo ignorado por las specs.").to_owned(),
            n => tf!(lang, "Also {n} files the specs ignore.", "Además, {n} archivos ignorados por las specs."),
        }, Tone::Neutral));
    }
    items
}

/// The subtitle of a scenario cited as evidence of a plan's point: how its delivery validated it.
pub(super) fn evidence_state(interaction: &Interaction, scenario: &str, context: &RenderContext<'_>) -> Option<String> {
    let task = delivery_task(interaction, context)?;
    let delivered = task.validation.delivered(&interaction.id)?;
    let named = alondra_domain_model::probata_name(scenario);
    let found = delivered.specs.iter().flat_map(|spec| &spec.scenarios).find(|s| s.id == scenario || s.id == named)?;
    let states = found.states.iter().map(|(kind, state)| format!("{}: {}", check_word(kind, context), state_word(state, context))).collect::<Vec<_>>().join(" · ");
    let test = found.tests.first().map(|test| format!(" · {}:{}", test.path, test.line)).unwrap_or_default();
    Some(format!("{}{states}{test}", if all_valid(found) { "✓ " } else { "" }))
}
