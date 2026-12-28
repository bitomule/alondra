//! The task flow, the views suite of the component `task-flow`: what the cards of a task say of
//! who proposed and who validated its specs.
use super::*;
use alondra_domain_model::specs::SpecDirs;
use alondra_domain_model::{RunningReason, DeliveredScenario, DeliveredSpec, DeliveredValidation, Hold, SpecCheck, SpecDraft, SpecLevel, SpecMode};

const REFUNDS_PATH: &str = "specs/billing/refunds.feature";
const REFUNDS: &str = "@spec:billing.refunds\nFeature: Refunds return the money\n\n  @id:full\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 40 EUR\n";

fn shown(view: &View, section: &str) -> String {
    view.sections.iter().filter(|s| s.id == section).flat_map(|s| &s.items).map(|item| match item {
        Item::Markdown(markdown) => markdown.text.clone(),
        Item::Notice(notice) => notice.text.clone(),
        Item::SpecSheet(sheet) => serde_json::to_string(sheet).unwrap(),
        _ => String::new(),
    }).collect::<Vec<_>>().join("\n")
}

/// Task t-1, without stages unless `staged`, whose final delivery i-3 passed its validation.
fn delivered(staged: bool) -> DomainState {
    let mut state = fixture();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.stages.staged = staged;
    task.validation.delivered.push(DeliveredValidation {
        delivery: "i-3".into(), head: "0123456789abcdef0123456789abcdef01234567".into(),
        specs: vec![DeliveredSpec { id: "billing.refunds".into(), path: REFUNDS_PATH.into(), title: "Refunds return the money".into(),
            scenarios: vec![DeliveredScenario { id: "billing.refunds/full".into(), title: "Full refund".into(), steps: vec![], states: vec![("passes".into(), "valid".into())],
                tests: vec![], judged: None, verdicts: vec![] }],
            source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }],
        suites: vec![], outside: vec![], ignored: 0, sections: vec![], probata: None,
    });
    state
}

// spec: specs-without-stages/specs-without-stages/delivery-says-same-agent [unit]
#[test]
fn the_delivery_of_a_task_without_stages_says_the_agent_that_did_the_work_validated_it() {
    let state = delivered(false);
    for (lang, said) in [(Lang::En, "Validated by the same agent that did the work"), (Lang::Es, "Validado por el mismo agente que hizo el trabajo")] {
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs");
        assert!(specs.contains(said), "{lang:?} lacks «{said}»: {specs}");
        assert!(!specs.contains("separate agent") && !specs.contains("otro agente"), "{specs}");
    }
}

// spec: specs-without-stages/specs-without-stages/delivery-says-separate-agent [unit]
#[test]
fn the_delivery_of_a_task_in_stages_says_a_separate_agent_validated_it() {
    let state = delivered(true);
    for (lang, said) in [(Lang::En, "Validated by a separate agent"), (Lang::Es, "Validado por otro agente")] {
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs");
        assert!(specs.contains(said), "{lang:?} lacks «{said}»: {specs}");
        assert!(!specs.contains("same agent") && !specs.contains("mismo agente"), "{specs}");
    }
}

// spec: specs-without-stages/specs-without-stages/proposes-without-stages [unit]
#[test]
fn the_plan_of_a_task_without_stages_shows_the_specs_its_agent_proposed() {
    let mut state = fixture();
    state.holds.insert("i-1".into(), Hold::Plan);
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None, probata: false };
    let check = SpecCheck { mode: SpecMode::Committed, problems: vec![], before: [(REFUNDS_PATH.to_owned(), None)].into(), dirs, ..SpecCheck::default() };
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    assert!(!task.stages.staged);
    task.specs.draft = Some(SpecDraft { level: SpecLevel::Light, files: [(REFUNDS_PATH.to_owned(), Some(REFUNDS.into()))].into(), check, revision: 7, edited: false, summary: None });
    let view = render(&state, &LiveSnapshot::default(), Client::Tui, Lang::En, "task_specs:t-1", "");
    let section = view.sections.iter().find(|s| s.id == "specs").expect("the specs of the plan's card");
    assert_eq!(section.title.as_deref(), Some("Specs"));
    let sheets: Vec<&SpecSheet> = section.items.iter().filter_map(|item| match item { Item::SpecSheet(sheet) => Some(&**sheet), _ => None }).collect();
    let [sheet] = sheets[..] else { panic!("{view:?}") };
    assert_eq!((sheet.spec.as_str(), sheet.title.as_str()), ("billing.refunds", "Refunds return the money"), "the sheet of {REFUNDS_PATH}");
}

// spec: delivery-coverage/delivery-evidence/unreadable-delivery [unit]
#[test]
fn the_card_of_a_delivery_whose_evidence_could_not_be_kept_says_it_is_not_available() {
    let mut state = delivered(true);
    let validation = &mut state.tasks.get_mut(&"t-1".into()).unwrap().validation;
    validation.delivered.clear();
    validation.push_round(serde_json::from_value(serde_json::json!({
        "number": 1, "head": "0123456789abcdef0123456789abcdef01234567", "implemented": "0123456789abcdef0123456789abcdef01234567", "items": [], "state": "blocked",
    })).expect("a round as stored"));
    for (lang, said) in [(Lang::En, "Evidence not available: Alondra did not keep what this delivery showed of its specs."), (Lang::Es, "Evidencia no disponible: Alondra no guardó lo que esta entrega mostraba de sus specs.")] {
        assert_eq!(shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", ""), "specs"), said, "{lang:?}");
    }
}

/// Task t-1 in progress for `reason`, with no card.
fn running(reason: RunningReason) -> DomainState {
    let mut state = fixture();
    state.interactions.clear();
    let task = state.tasks.get_mut(&"t-1".into()).unwrap();
    task.final_presentation = None;
    task.state = TaskState::Running;
    task.running_reason = Some(reason);
    state
}

/// The line of t-1 as `client` reads it: the iPhone has it on the row's activity line.
fn line(state: &DomainState, client: Client, lang: Lang) -> String {
    let (_, row) = active_row(state, &LiveSnapshot::default(), client, lang, "t-1");
    match client {
        Client::Ios => row.children.iter().find(|child| child.id == "activity").map(|child| child.title.clone()),
        _ => row.subtitle,
    }.unwrap_or_default()
}

// spec: running-reason/declared-wait/working [unit]
// spec: running-reason/declared-wait/rests-on-usage-limit [unit]
// spec: running-reason/declared-wait/held-for-the-disk [unit]
// spec: running-reason/declared-wait/held-for-memory [unit]
// spec: running-reason/declared-wait/waits-for-its-turn [unit]
// spec: running-reason/declared-wait/paused-by-the-user [unit]
#[test]
fn the_line_of_a_task_in_progress_says_the_reason_it_runs_with() {
    for (reason, english, spanish) in [
        (RunningReason::Working, "Running · working", "En marcha · trabajando"),
        (RunningReason::Usage, "Queued · waits for its account's usage limit", "En cola · espera el límite de uso de su cuenta"),
        (RunningReason::Disk, "Queued · waits for room on the disk", "En cola · espera sitio en disco"),
        (RunningReason::Memory, "Queued · waits for free memory", "En cola · espera memoria libre"),
        (RunningReason::Turn, "Queued · waits for its turn", "En cola · espera su turno"),
        (RunningReason::ProviderApi, "Queued · waits for its provider's API", "En cola · espera a la API de su proveedor"),
        (RunningReason::Paused, "Queued · paused by you", "En cola · la pausaste"),
    ] {
        let state = running(reason);
        for (lang, expected) in [(Lang::En, english), (Lang::Es, spanish)] {
            let line = line(&state, Client::Tui, lang);
            assert!(line == expected || line.starts_with(&format!("{expected} · ")), "{reason:?}: {line:?}");
        }
    }
}

// spec: github-reads/delivery-wait/held-delivery-waits [unit]
#[test]
fn a_task_whose_delivery_githubs_limit_held_back_says_it_waits_for_github_and_resumes_by_itself() {
    let state = running(RunningReason::Github);
    assert_eq!(line(&state, Client::Tui, Lang::En), "Queued · waits for GitHub · resumes by itself");
    assert_eq!(line(&state, Client::Tui, Lang::Es), "En cola · espera a GitHub · se reanuda sola");
}

/// The line of the task of `command_runs_tests::running_a_command` as `client` reads it, and the
/// block of the list it sits in.
fn command_line(state: &DomainState, client: Client, lang: Lang) -> (String, String) {
    let (block, row) = active_row(state, &LiveSnapshot::default(), client, lang, "t");
    let line = match client {
        Client::Ios => active_rows(state, &LiveSnapshot::default(), client, lang).into_iter()
            .find(|(_, child)| child.id == "activity").map(|(_, child)| child.title),
        _ => row.subtitle,
    };
    (block, line.unwrap_or_default())
}

// spec: running-reason/declared-wait/rests-on-its-commands [unit]
#[test]
fn a_task_whose_host_rested_while_its_command_runs_is_working_and_its_line_names_the_command() {
    let state = command_runs_tests::running_a_command();
    let at = alondra_foundation::log::local_iso(command_runs_tests::STARTED_MS / 1000, 0)[11..16].to_owned();
    let test = command_runs_tests::TEST;
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        for (lang, expected) in [
            (Lang::En, format!("Running · running `{test}` · since {at}")),
            (Lang::Es, format!("En marcha · ejecutando `{test}` · desde las {at}")),
        ] {
            let (block, line) = command_line(&state, client, lang);
            assert_eq!((block.as_str(), line.as_str()), ("block:working", expected.as_str()), "{client:?} {lang:?}");
        }
    }
}

// spec: running-reason/declared-wait/runs-several-commands [unit]
#[test]
fn a_task_whose_host_rested_while_several_commands_run_says_how_many_and_the_first() {
    let mut state = command_runs_tests::running_a_command();
    let task = state.tasks.get_mut(&"t".into()).unwrap();
    let mut second = task.command_runs[0].commands[0].clone();
    second.arguments = ["bazelisk", "build", "//crates/core"].map(str::to_owned).to_vec();
    task.command_runs[0].commands.push(second);
    let at = alondra_foundation::log::local_iso(command_runs_tests::STARTED_MS / 1000, 0)[11..16].to_owned();
    let test = command_runs_tests::TEST;
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let (block, line) = command_line(&state, client, Lang::En);
        assert_eq!((block.as_str(), line.as_str()), ("block:working", format!("Running · running 2 commands · `{test}` · since {at}").as_str()), "{client:?}");
    }
}

// spec: running-reason/declared-wait/rests-on-other-tasks [unit]
#[test]
fn the_line_of_a_task_that_waits_for_another_names_it() {
    let mut state = running(RunningReason::Tasks);
    let mut awaited = state.tasks[&"t-1".into()].clone();
    awaited.id = "t-2".into();
    awaited.title = "Fix refunds".into();
    awaited.running_reason = Some(RunningReason::Working);
    state.tasks.insert(awaited.id.clone(), awaited);
    state.tasks.get_mut(&"t-1".into()).unwrap().dependencies.insert("t-2".into());
    assert_eq!(line(&state, Client::Tui, Lang::En), "Queued · waits for «Fix refunds»");
}

// spec: running-reason/declared-wait/reason-reaches-every-screen [unit]
#[test]
fn every_client_reads_the_same_reason() {
    let state = running(RunningReason::Disk);
    for client in [Client::Tui, Client::Ios, Client::Mac] {
        let line = line(&state, client, Lang::En);
        assert!(line.starts_with("Queued · waits for room on the disk"), "{client:?}: {line:?}");
    }
}

const BILLING_PATH: &str = "specs/billing/billing.feature";
const BILLING: &str = "Feature: Billing\n\n  @unit @review\n  Scenario: Refund what is left\n    Given a paid order of 30 EUR with 18 EUR refunded\n    When the rest is refunded\n    Then the customer receives 12 EUR\n";
const METHODS_PATH: &str = "specs/probata.toml";

// spec: probata-delivery/probata-delivery/the-card-shows-the-rules [unit]
#[test]
fn the_delivery_of_a_probata_project_shows_each_rule_with_its_test_and_what_was_judged() {
    let mut state = delivered(true);
    let reasoning = "The refund screen shows what is left";
    state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0].specs = vec![DeliveredSpec { id: "billing".into(), path: BILLING_PATH.into(), title: "billing".into(),
        scenarios: vec![DeliveredScenario { id: "billing/refund-what-is-left".into(), title: "Refund what is left".into(),
            steps: ["Given a paid order of 30 EUR with 18 EUR refunded", "When the rest is refunded", "Then the customer receives 12 EUR"].map(String::from).into(),
            states: vec![("check:unit".into(), "valid".into()), ("judged:review".into(), "valid".into())],
            tests: vec![alondra_domain_model::DeclaringTest { path: "tests/refund_test.rs".into(), line: 12, name: None, suites: vec![] }], judged: Some("judged".into()),
            verdicts: vec![alondra_domain_model::DeliveredVerdict { kind: alondra_domain_model::ValidationKind::Judged, verdict: alondra_domain_model::ValidationVerdict::Met, reasoning: Some(reasoning.into()), nearest_wrong: None, evidence: vec![], captures: vec![] }] }],
        source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }];
    for lang in [Lang::En, Lang::Es] {
        let card = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", "");
        let opened = card.sections.iter().filter(|section| section.id == "specs").flat_map(|section| &section.items)
            .find_map(|item| match item { Item::Facts(facts) => facts.items.iter().find(|fact| fact.label == "billing"), _ => None });
        let Some(Link::View { key }) = opened.and_then(|fact| fact.link.clone()) else { panic!("the section Specs opens billing: {card:?}") };
        let specs = shown(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, &key, ""), "spec");
        for wanted in ["Refund what is left", "a paid order of 30 EUR with 18 EUR refunded", "the rest is refunded", "the customer receives 12 EUR", "tests/refund_test.rs", reasoning] {
            assert!(specs.contains(wanted), "{lang:?} lacks «{wanted}»: {specs}");
        }
    }
}

#[test]
fn a_delivery_says_which_judgments_were_the_users() {
    let mut state = delivered(true);
    let scenario = |kind| DeliveredScenario { id: "billing/sheet".into(), title: "The refund sheet".into(), steps: vec![], states: vec![("judged:look".into(), "valid".into())], tests: vec![], judged: Some("capture".into()),
        verdicts: vec![alondra_domain_model::DeliveredVerdict { kind, verdict: alondra_domain_model::ValidationVerdict::Met, reasoning: None, nearest_wrong: None, evidence: vec!["captures/sheet.png".into()], captures: vec![] }] };
    for (kind, en, es) in [(alondra_domain_model::ValidationKind::Person, ["yours or a validator's", "you judged for"], ["tuyo o de un validador", "que juzgaste para"]),
        (alondra_domain_model::ValidationKind::Judged, ["is a validator's verdict", "the validator judged for"], ["es el veredicto de un validador", "que el validador juzgó para"])] {
        state.tasks.get_mut(&"t-1".into()).unwrap().validation.delivered[0].specs = vec![DeliveredSpec { id: "billing".into(), path: BILLING_PATH.into(), title: "billing".into(), scenarios: vec![scenario(kind)],
            source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }];
        for (lang, [sentence, alt]) in [(Lang::En, en), (Lang::Es, es)] {
            let card = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-3", "")).unwrap();
            assert!(card.contains(sentence), "{lang:?} {kind:?} lacks «{sentence}»: {card}");
            let sheet = serde_json::to_string(&render(&state, &LiveSnapshot::default(), Client::Tui, lang, "delivery_spec:i-3:billing", "")).unwrap();
            assert!(sheet.contains(alt), "{lang:?} {kind:?} lacks «{alt}»: {sheet}");
        }
    }
}

// spec: spec-proposals/probata-proposals/the-card-shows-the-text [unit]
#[test]
fn the_specs_of_a_probata_plan_show_what_each_file_changes_and_no_way_to_edit_it() {
    let mut state = fixture();
    super::tests::hold_plan(&mut state);
    if let InteractionPayload::Question { options, .. } = &mut state.interactions.get_mut(&"i-1".into()).unwrap().payload { *options = Hold::Plan.options_offering(false); }
    let (methods, before) = ("[method.unit]\nrunner = \"a\"\nshard = 1\nkeep = 2\nkeep = 3\n\n[method.review]\njudge = \"agent\"\n", "[method.unit]\nrunner = \"a\"\nshard = 1\nkeep = 2\nkeep = 3\n");
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None, probata: true };
    let check = SpecCheck { mode: SpecMode::Committed, before: [(BILLING_PATH.to_owned(), None), (METHODS_PATH.to_owned(), Some(before.into()))].into(), dirs, ..SpecCheck::default() };
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft = Some(SpecDraft { level: SpecLevel::Light,
        files: [(BILLING_PATH.to_owned(), Some(BILLING.into())), (METHODS_PATH.to_owned(), Some(methods.into()))].into(), check, revision: 7, edited: false, summary: None });
    for (lang, edit, approve, changes) in [(Lang::En, "Edit the specs", "Approve", "Request changes"), (Lang::Es, "Editar las specs", "Aprobar", "Pedir cambios")] {
        let view = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", "");
        let whole = serde_json::to_string(&view).unwrap();
        assert!(!whole.contains(edit), "no button edits a spec: {whole}");
        let opened = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "task_specs:t-1", "");
        let specs = shown(&opened, "specs");
        assert!(specs.contains(BILLING.trim_end()), "the new file is whole, {lang:?}: {specs}");
        assert!(specs.contains("⋯\n shard = 1\n keep = 2\n keep = 3\n+\n+[method.review]\n+judge = \"agent\""), "{lang:?}: {specs}");
        assert!(!specs.contains("runner"), "lines far from a change are left out, {lang:?}: {specs}");
        assert!(opened.sections.iter().filter(|section| section.id == "specs").flat_map(|section| &section.items).all(|item| !matches!(item, Item::Actions(_) | Item::SpecSheet(_))), "its files are only read: {opened:?}");
        assert!(whole.contains(approve) && whole.contains(changes), "{whole}");
    }
}

/// Task t-1 in progress for `reason`, whose node was told that the checks of `numbers` failed.
fn told_its_checks_failed(numbers: &[u64], reason: RunningReason) -> DomainState {
    use alondra_domain_model::{ChecksNews, ChecksRun, ObservedChecks, PrId};
    let mut state = running(reason);
    let pr = pr_fixture().pull_requests.into_values().next().unwrap();
    for number in numbers {
        let id = PrId::from(format!("example/repo#{number}").as_str());
        let of = alondra_domain_model::PullRequest { id: id.clone(), number: *number, ..pr.clone() };
        let run = ChecksRun::Finished { failed: vec!["lint".into()], optional: vec![] };
        state.pr_checks.insert(id.clone(), ObservedChecks { head: of.head.clone(), run, news: ChecksNews::Told });
        state.pull_requests.insert(id, of);
    }
    state
}

// spec: finished-checks/finished-checks/row-says-the-failure [unit]
#[test]
fn the_row_says_that_the_checks_failed_and_who_fixes_them() {
    for (numbers, reason, spanish, english) in [
        (&[7][..], RunningReason::Working, "CI en rojo en #7 · el nodo lo arregla", "CI failing on #7 · its node is fixing it"),
        (&[7, 8], RunningReason::Working, "CI en rojo en 2 PR · el nodo lo arregla", "CI failing on 2 PRs · its node is fixing it"),
        (&[7], RunningReason::Turn, "CI en rojo en #7 · espera su turno", "CI failing on #7 · waits for its turn"),
    ] {
        let state = told_its_checks_failed(numbers, reason);
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            assert_eq!(line(&state, client, Lang::Es), spanish, "{client:?}");
            assert_eq!(line(&state, client, Lang::En), english, "{client:?}");
        }
    }
}

// spec: finished-checks/finished-checks/row-stops-saying-it [unit]
#[test]
fn the_row_stops_saying_that_the_checks_failed_once_it_is_no_longer_so() {
    use alondra_domain_model::{ChecksNews, ChecksRun};
    let seven = || alondra_domain_model::PrId::from("example/repo#7");
    let changes: [(&str, &dyn Fn(&mut DomainState)); 5] = [
        ("a push", &|state| state.pull_requests.get_mut(&seven()).unwrap().head = "5d6e7f80".into()),
        ("the checks passed again", &|state| {
            let checks = state.pr_checks.get_mut(&seven()).unwrap();
            checks.run = ChecksRun::Finished { failed: vec![], optional: vec![] };
            checks.news = ChecksNews::Told;
        }),
        ("the delivery", &|state| {
            state.interactions = fixture().interactions;
            deliver_pr(state, "example/repo#7");
            state.tasks.get_mut(&"t-1".into()).unwrap().final_presentation = Some("i-3".into());
        }),
        ("a merge", &|state| state.pull_requests.get_mut(&seven()).unwrap().state = PrState::Merged),
        ("a close", &|state| state.pull_requests.get_mut(&seven()).unwrap().state = PrState::Closed),
    ];
    for (name, change) in changes {
        let mut state = told_its_checks_failed(&[7], RunningReason::Working);
        assert_eq!(line(&state, Client::Tui, Lang::Es), "CI en rojo en #7 · el nodo lo arregla");
        change(&mut state);
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let line = active_rows(&state, &LiveSnapshot::default(), client, Lang::Es).into_iter()
                .map(|(_, row)| format!("{} {}", row.title, row.subtitle.unwrap_or_default())).collect::<Vec<_>>().join("\n");
            assert!(!line.contains("CI en rojo"), "after {name} {client:?} shows: {line}");
        }
    }
}
