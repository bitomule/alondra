use super::*;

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
