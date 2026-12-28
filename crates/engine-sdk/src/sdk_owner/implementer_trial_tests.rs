//! A task in stages with approved specs passes to its implementer on the arm of the implementer
//! trial that is due, or on its usual model when no account offers that arm's model.
use super::*;
use alondra_core::model_selection::{AccountModelCatalog, CatalogModel, ImplementerTrial, ModelCandidate, ModelProfiles, RoleModelPolicy, TrialArm};

const SPEC: &str = "@spec:billing.partial\nFeature: Partial refunds\n  Part of an order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";

fn arm(model: &str) -> TrialArm {
    TrialArm { provider: Provider::Claude, model: model.into(), reasoning_effort: "high".into() }
}

/// Claude advertises "model-a", "model-b" and "model-c", each at the efforts given.
fn catalog(slice: &Slice, efforts: &[(&str, &[&str])]) {
    let models = efforts.iter().map(|(model, efforts)| CatalogModel { model: (*model).into(), display_name: (*model).into(), reasoning_efforts: efforts.iter().map(|effort| (*effort).into()).collect(),
        default_reasoning_effort: None, context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: *model == "model-c", hidden: false }).collect();
    slice.run(&system(), "trial-catalog", Command::RecordModelCatalog { catalog: AccountModelCatalog { account: AccountKey::native(Provider::Claude), revision: "trial-catalog".into(),
        measured_at: 3, native_default: Some("model-c".into()), models } });
}

/// The options configure the trial of 40 tasks on "model-a" then "model-b" at effort "high", the
/// implementation profile names "model-c", and a task in stages with full specs had its plan approved.
fn approved_with_full_specs(slice: &Slice, efforts: &[(&str, &[&str])]) {
    let mut accounts = alondra_core::accounts::AccountsConfig::fresh();
    accounts.connect(Provider::Claude);
    std::fs::write(alondra_core::options::path_in(&slice._home), accounts.to_toml()).unwrap();
    claude_ready(slice);
    catalog(slice, efforts);
    ready(slice, &slice.domain);
    let mut profiles = ModelProfiles::new();
    profiles.entry(Provider::Claude).or_default().insert(ModelProfile::Implementation, RoleModelPolicy::OrderedCandidates { candidates: vec![ModelCandidate { model: "model-c".into(), reasoning_effort: None }] });
    slice.run(&system(), "trial-profiles", Command::RecordModelProfiles { profiles, version: "trial-profiles".into() });
    slice.run(&system(), "trial", Command::RecordImplementerTrial { trial: Some(ImplementerTrial { tasks: 40, arms: vec![arm("model-a"), arm("model-b")] }) });
    let mut chosen = TaskSelection::automatic(ModelProfile::General);
    chosen.account = Some(AccountKey::native(Provider::Claude));
    slice.run(&system(), "stages", Command::RecordTaskStages { task_id: TASK.into(), staged: true, reason: "It changes refunds".into(), selections: TaskStages::role_selections(&chosen) });
    let mut driver = slice.launch_with("decide:plan # Refunds\n\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Refund part of an order\n");
    slice.run(&Actor::Agent { agent_id: driver.agent().clone() }, "specs", Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Full,
        files: vec![alondra_domain_model::SpecFile::of("specs/billing/partial.feature".into(), Some(SPEC.into()))],
        check: alondra_domain_model::SpecCheck { mode: SpecMode::Uncommitted, ..Default::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    slice.until(&mut driver, |slice| !Slice::open_decision_cards(&slice.domain).is_empty());
    let card = Slice::open_decision_cards(&slice.domain).remove(0);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    slice.domain.add_sdk_owner(Owner::spawn(driver));
}

fn starts_on(slice: &Slice) -> (String, Option<String>) {
    let state = slice.domain.state().unwrap();
    let pending = &state.tasks[&TaskId::from(TASK)].pending_selection.as_ref().expect("the change of role chose its model").model;
    (pending.model.model.clone(), pending.reasoning_effort.clone())
}

// spec: sdd-record/implementer-trial/alternates [unit]
#[tokio::test]
async fn a_task_with_approved_specs_passes_to_its_implementer_on_the_due_arm() {
    let slice = Slice::new();
    approved_with_full_specs(&slice, &[("model-a", &["high"]), ("model-b", &["high"]), ("model-c", &["high"])]);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    assert_eq!(starts_on(&slice), ("model-a".into(), Some("high".into())));
    handed_over_nth(&slice, 1).await;
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!(task.stages.role(), Some(ExecutionRole::Implementer));
    assert_eq!(task.stages.trial_arm, Some(arm("model-a")));
    assert_eq!(task.stages.runs.last().and_then(|run| run.model.as_ref()).map(|model| model.model.as_str()), Some("model-a"), "the implementer runs on the arm's model");
    assert_eq!(state.implementer_trial.as_ref().map(|trial| trial.taken), Some(1));
    slice.domain.stop_sdk_owners();
}

// spec: sdd-record/implementer-trial/out-of-trial-keeps-turn [unit]
#[tokio::test]
async fn a_task_whose_arm_no_account_offers_passes_on_its_usual_model_and_keeps_the_turn() {
    let slice = Slice::new();
    approved_with_full_specs(&slice, &[("model-a", &["low"]), ("model-b", &["high"]), ("model-c", &["high"])]);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    assert_eq!(starts_on(&slice).0, "model-c", "no account offers model-a at effort high");
    handed_over_nth(&slice, 1).await;
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].stages.trial_arm, None);
    let trial = state.implementer_trial.as_ref().unwrap();
    assert_eq!((trial.taken, trial.next_arm()), (0, Some(&arm("model-a"))), "the next task gets the arm that was due");
    slice.domain.stop_sdk_owners();
}

/// Writes the options file of `slice`: Claude connected, and `trial` as its TOML section.
fn options_with(slice: &Slice, trial: &str) {
    let mut accounts = alondra_core::accounts::AccountsConfig::fresh();
    accounts.connect(Provider::Claude);
    std::fs::write(alondra_core::options::path_in(&slice._home), format!("{}\n{trial}", accounts.to_toml())).unwrap();
}
fn trial_section(tasks: u32, models: &[&str]) -> String {
    let arms: String = models.iter().map(|model| format!("\n[[implementer_trial.arms]]\nprovider = \"claude\"\nmodel = \"{model}\"\nreasoning_effort = \"high\"\n")).collect();
    format!("[implementer_trial]\ntasks = {tasks}\n{arms}")
}
fn trial_in_force(slice: &Slice) -> Option<(u32, Vec<String>, u32, bool)> {
    let state = slice.domain.state().unwrap();
    state.implementer_trial.as_ref().map(|trial| (trial.trial.tasks, trial.trial.arms.iter().map(|arm| arm.model.clone()).collect(), trial.taken, trial.configured))
}
fn check_options(slice: &Slice) {
    alondra_daemon_engine::accounts::check_current(&*slice.domain, &slice._home);
}

// spec: sdd-record/implementer-trial/options-change [unit]
// spec: sdd-record/implementer-trial/invalid-trial [unit]
#[tokio::test]
async fn the_trial_follows_the_options_file_and_an_invalid_one_leaves_it_as_it_was() {
    let slice = Slice::new();
    approved_with_full_specs(&slice, &[("model-a", &["high"]), ("model-b", &["high"]), ("model-c", &["high"])]);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    handed_over_nth(&slice, 1).await;
    let ab = vec!["model-a".to_owned(), "model-b".to_owned()];
    options_with(&slice, &trial_section(40, &["model-a", "model-b"]));
    check_options(&slice);
    assert_eq!(trial_in_force(&slice), Some((40, ab.clone(), 1, true)), "the same trial in the options changes nothing");

    options_with(&slice, &trial_section(60, &["model-a", "model-b"]));
    check_options(&slice);
    assert_eq!(trial_in_force(&slice), Some((60, ab.clone(), 1, true)), "a larger size keeps the count");

    for wrong in [trial_section(60, &["model-a"]), trial_section(60, &["model-a", "model-a"]), trial_section(0, &["model-a", "model-b"]),
        trial_section(60, &["model-a", "model-b"]).replacen("reasoning_effort = \"high\"\n", "", 1)] {
        options_with(&slice, &wrong);
        check_options(&slice);
        assert_eq!(trial_in_force(&slice), Some((60, ab.clone(), 1, true)), "an invalid trial leaves the one in force: {wrong}");
    }

    options_with(&slice, &trial_section(60, &["model-a", "model-d"]));
    check_options(&slice);
    assert_eq!(trial_in_force(&slice), Some((60, vec!["model-a".to_owned(), "model-d".to_owned()], 0, true)), "other arms start a new trial");

    options_with(&slice, "");
    check_options(&slice);
    assert_eq!(trial_in_force(&slice), Some((60, vec!["model-a".to_owned(), "model-d".to_owned()], 0, false)), "no trial in the options ends it");
    assert_eq!(slice.domain.state().unwrap().implementer_trial.as_ref().unwrap().next_arm(), None);
    slice.domain.stop_sdk_owners();
}
