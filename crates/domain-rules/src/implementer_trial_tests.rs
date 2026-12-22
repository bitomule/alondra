//! The implementer trial the options configure: which arm a task passing to its implementer takes,
//! how the domain counts them, and how a change of the options moves the trial.
use super::lifecycle_tests::{assert_aggregate_rules, exec, must, task, world};
use super::*;
use alondra_core::accounts::{AccountKey, Provider};
use alondra_core::model_selection::{ImplementerTrial, ModelKey, ModelProfile, ModelSelection, PendingTaskSelection, TaskSelection, TrialArm};
use std::collections::BTreeMap;

const TRIAL: &str = "[implementer_trial]\ntasks = 40\n\n[[implementer_trial.arms]]\nprovider = \"claude\"\nmodel = \"model-a\"\nreasoning_effort = \"high\"\n\n[[implementer_trial.arms]]\nprovider = \"claude\"\nmodel = \"model-b\"\nreasoning_effort = \"high\"\n";

fn arm(model: &str) -> TrialArm {
    TrialArm { provider: Provider::Claude, model: model.into(), reasoning_effort: "high".into() }
}
fn trial(tasks: u32, arms: &[&str]) -> ImplementerTrial {
    ImplementerTrial { tasks, arms: arms.iter().map(|model| arm(model)).collect() }
}
fn configure(s: &mut DomainState, trial: Option<ImplementerTrial>) {
    must(s, Actor::System, Command::RecordImplementerTrial { trial });
}
/// The options configure the trial of 40 tasks on "model-a" then "model-b", which has taken `taken`.
fn trial_world(taken: u32) -> DomainState {
    let mut s = world();
    configure(&mut s, Some(trial(40, &["model-a", "model-b"])));
    s.implementer_trial.as_mut().unwrap().taken = taken;
    s
}
fn taken(s: &DomainState) -> u32 {
    s.implementer_trial.as_ref().map_or(0, |trial| trial.taken)
}

#[derive(Clone, Copy)]
struct Kind {
    staged: bool,
    level: Option<SpecLevel>,
    by_hand: bool,
    provider: Provider,
}
const FULL: Kind = Kind { staged: true, level: Some(SpecLevel::Full), by_hand: false, provider: Provider::Claude };

/// A task of `kind` whose plan the user approved: in stages, it owes the change to its implementer.
fn approved_task(s: &mut DomainState, id: &str, kind: Kind) {
    task(s, id, None);
    let mut chosen = TaskSelection::automatic(ModelProfile::Implementation);
    if kind.by_hand {
        chosen.request_model(Some(ModelKey { provider: kind.provider, model: "model-c".into() }));
    }
    let selections = if kind.staged { TaskStages::role_selections(&chosen) } else { BTreeMap::new() };
    must(s, Actor::System, Command::RecordTaskStages { task_id: id.into(), staged: kind.staged, reason: "Large".into(), selections });
    let held = s.tasks.get_mut(&TaskId::from(id)).unwrap();
    held.provider = kind.provider;
    if let Some(level) = kind.level {
        held.specs.approve(&format!("plan-{id}").into(), 1, level, &Default::default(), &Default::default());
    }
    if kind.staged {
        owe_implementer(s, id);
    }
}
fn owe_implementer(s: &mut DomainState, id: &str) {
    let held = s.tasks.get_mut(&TaskId::from(id)).unwrap();
    held.pending_selection = None;
    held.stages.handover = Some(StageHandover { to: ExecutionRole::Implementer, cause: HandoverCause::PlanApproved { card: format!("plan-{id}").into() },
        transition: None, attempts: 0, refused: false });
}
fn due(s: &DomainState, id: &str) -> Option<TrialArm> {
    s.trial_arm_due(&s.tasks[&TaskId::from(id)])
}
/// Alondra starts the change to the implementer on `arm`'s model and effort, or on the profile's
/// model when the task takes no arm.
fn hand_over(s: &mut DomainState, id: &str, arm: Option<&TrialArm>) -> Result<CommandOutcome, DomainError> {
    let task = &s.tasks[&TaskId::from(id)];
    let (model, effort) = arm.map_or(("model-c".to_owned(), None), |arm| (arm.model.clone(), Some(arm.reasoning_effort.clone())));
    let pending = PendingTaskSelection { account: AccountKey::native(task.provider),
        model: ModelSelection { model: ModelKey { provider: task.provider, model }, reasoning_effort: effort, catalog_revision: "catalog".into() },
        reason: "The implementer takes the task over".into() };
    let expected_selection = s.task_selection_stamp(&id.into()).unwrap();
    exec(s, Actor::System, Command::BeginStageHandover { task_id: id.into(), expected_selection, transition: format!("stage-{id}"), pending, trial_arm: arm.cloned() })
}
/// The task passes to its implementer the way Alondra does it: on its due arm, if any.
fn pass(s: &mut DomainState, id: &str) -> Option<TrialArm> {
    let arm = due(s, id);
    hand_over(s, id, arm.as_ref()).unwrap();
    arm
}
fn arm_of(s: &DomainState, id: &str) -> Option<String> {
    s.tasks[&TaskId::from(id)].stages.trial_arm.as_ref().map(|arm| arm.model.clone())
}

// spec: sdd-record/implementer-trial/alternates [unit]
#[test]
fn tasks_with_approved_specs_take_the_arms_in_turn_in_their_order() {
    let mut s = trial_world(0);
    let mut ran = vec![];
    for (id, level) in [("t1", SpecLevel::Light), ("t2", SpecLevel::Full), ("t3", SpecLevel::Full), ("t4", SpecLevel::Light)] {
        approved_task(&mut s, id, Kind { level: Some(level), ..FULL });
        let arm = pass(&mut s, id).expect("the task enters the trial");
        let pending = &s.tasks[&TaskId::from(id)].pending_selection.as_ref().unwrap().model;
        assert_eq!((pending.model.model.as_str(), pending.reasoning_effort.as_deref()), (arm.model.as_str(), Some("high")));
        ran.push(arm_of(&s, id).unwrap());
    }
    assert_eq!(ran, ["model-a", "model-b", "model-a", "model-b"]);
    assert_eq!(taken(&s), 4);
    assert_aggregate_rules(&s);
}

// spec: sdd-record/implementer-trial/only-light-and-full [unit]
#[test]
fn only_tasks_in_stages_with_light_or_full_specs_enter_the_trial() {
    let kinds = [
        Kind { level: Some(SpecLevel::None), ..FULL },
        Kind { level: None, ..FULL },
        Kind { staged: false, ..FULL },
    ];
    for kind in kinds {
        let mut s = trial_world(3);
        approved_task(&mut s, "t", kind);
        assert_eq!(due(&s, "t"), None);
        if kind.staged {
            hand_over(&mut s, "t", None).unwrap();
        }
        assert_eq!(arm_of(&s, "t"), None);
        assert_eq!(taken(&s), 3);
    }
}

// spec: sdd-record/implementer-trial/stops-at-its-size [unit]
#[test]
fn the_trial_takes_no_task_once_it_has_taken_its_number() {
    let mut s = trial_world(40);
    approved_task(&mut s, "t", FULL);
    assert_eq!(pass(&mut s, "t"), None);
    assert_eq!(arm_of(&s, "t"), None);
    assert_eq!(taken(&s), 40);
    let refused = hand_over(&mut s, "t", Some(&arm("model-a")));
    assert!(refused.is_err(), "a full trial takes no task");
}

// spec: sdd-record/implementer-trial/out-of-trial-keeps-turn [unit]
#[test]
fn a_task_the_due_arm_cannot_run_goes_on_without_it_and_keeps_the_turn() {
    for kind in [Kind { provider: Provider::Codex, ..FULL }, Kind { by_hand: true, ..FULL }] {
        let mut s = trial_world(2);
        approved_task(&mut s, "t", kind);
        assert_eq!(due(&s, "t"), None, "another provider, or a model chosen by hand, takes no arm");
        hand_over(&mut s, "t", None).unwrap();
        assert_eq!((arm_of(&s, "t"), taken(&s)), (None, 2));
        approved_task(&mut s, "next", FULL);
        assert_eq!(pass(&mut s, "next"), Some(arm("model-a")));
    }
    let mut s = trial_world(2);
    approved_task(&mut s, "t", FULL);
    assert_eq!(due(&s, "t"), Some(arm("model-a")));
    hand_over(&mut s, "t", None).expect("no account offers the arm's model: the task goes on with its usual model");
    assert_eq!((arm_of(&s, "t"), taken(&s)), (None, 2));
    approved_task(&mut s, "next", FULL);
    assert_eq!(pass(&mut s, "next"), Some(arm("model-a")));
    assert_eq!(taken(&s), 3);
}

// spec: sdd-record/implementer-trial/returns-keep-the-model [unit]
#[test]
fn a_task_sent_back_to_its_implementer_keeps_its_arm_without_counting_again() {
    let mut s = trial_world(4);
    approved_task(&mut s, "t", FULL);
    assert_eq!(pass(&mut s, "t"), Some(arm("model-a")));
    assert_eq!(taken(&s), 5);
    owe_implementer(&mut s, "t");
    assert_eq!(due(&s, "t"), Some(arm("model-a")), "its own arm, not the trial's next one");
    assert_eq!(pass(&mut s, "t"), Some(arm("model-a")));
    assert_eq!((arm_of(&s, "t").as_deref(), taken(&s)), (Some("model-a"), 5));
    let pending = &s.tasks[&TaskId::from("t")].pending_selection.as_ref().unwrap().model;
    assert_eq!((pending.model.model.as_str(), pending.reasoning_effort.as_deref()), ("model-a", Some("high")));
}

// spec: sdd-record/implementer-trial/kept-across-restarts [unit]
#[test]
fn the_count_of_the_trial_reads_back_whole_and_picks_the_next_arm() {
    let s = trial_world(7);
    let mut s: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    approved_task(&mut s, "t", Kind { level: Some(SpecLevel::Light), ..FULL });
    assert_eq!(pass(&mut s, "t"), Some(arm("model-b")));
    assert_eq!(taken(&s), 8);
}

// spec: sdd-record/implementer-trial/two-at-once [unit]
#[test]
fn two_tasks_picked_at_the_same_count_get_different_arms() {
    let mut s = trial_world(10);
    approved_task(&mut s, "t1", FULL);
    approved_task(&mut s, "t2", FULL);
    let (first, second) = (due(&s, "t1").unwrap(), due(&s, "t2").unwrap());
    assert_eq!((first.model.as_str(), second.model.as_str()), ("model-a", "model-a"), "both picked while the trial had taken 10");
    hand_over(&mut s, "t1", Some(&first)).unwrap();
    let before = s.tasks[&TaskId::from("t2")].clone();
    let refused = hand_over(&mut s, "t2", Some(&second)).unwrap_err();
    assert_eq!(refused.code, "stale_trial");
    assert_eq!(s.tasks[&TaskId::from("t2")], before, "the stale pick changes nothing");
    assert_eq!(taken(&s), 11);
    assert_eq!(pass(&mut s, "t2"), Some(arm("model-b")));
    assert_eq!((arm_of(&s, "t1").as_deref(), arm_of(&s, "t2").as_deref(), taken(&s)), (Some("model-a"), Some("model-b"), 12));
}

#[test]
fn an_arm_the_pending_model_does_not_run_is_refused() {
    let mut s = trial_world(0);
    approved_task(&mut s, "t", FULL);
    let due = due(&s, "t").unwrap();
    let mut pending = PendingTaskSelection { account: AccountKey::native(Provider::Claude),
        model: ModelSelection { model: ModelKey { provider: Provider::Claude, model: "model-c".into() }, reasoning_effort: Some("high".into()), catalog_revision: "catalog".into() },
        reason: "The implementer takes the task over".into() };
    let expected_selection = s.task_selection_stamp(&"t".into()).unwrap();
    let wrong = exec(&mut s, Actor::System, Command::BeginStageHandover { task_id: "t".into(), expected_selection: expected_selection.clone(), transition: "stage".into(), pending: pending.clone(), trial_arm: Some(due.clone()) });
    assert_eq!(wrong.unwrap_err().code, "invalid_input");
    pending.model.model.model = "model-a".into();
    pending.model.reasoning_effort = Some("low".into());
    let wrong = exec(&mut s, Actor::System, Command::BeginStageHandover { task_id: "t".into(), expected_selection, transition: "stage".into(), pending, trial_arm: Some(due) });
    assert_eq!(wrong.unwrap_err().code, "invalid_input");
    assert_eq!(taken(&s), 0);
}

// spec: sdd-record/implementer-trial/options-change [unit]
#[test]
fn changing_the_trial_in_the_options_keeps_restarts_or_ends_its_count() {
    let mut s = trial_world(6);
    configure(&mut s, Some(trial(60, &["model-a", "model-b"])));
    assert_eq!(taken(&s), 6, "the same arms keep the count");
    approved_task(&mut s, "t1", FULL);
    assert_eq!(due(&s, "t1"), Some(arm("model-a")));

    let mut s = trial_world(6);
    configure(&mut s, Some(trial(40, &["model-a", "model-d"])));
    assert_eq!(taken(&s), 0, "other arms start a new trial");
    approved_task(&mut s, "t2", FULL);
    assert_eq!(due(&s, "t2"), Some(arm("model-a")));

    let mut s = trial_world(6);
    configure(&mut s, None);
    assert_eq!(taken(&s), 6, "an ended trial keeps its count");
    approved_task(&mut s, "t3", FULL);
    assert_eq!(due(&s, "t3"), None);
    hand_over(&mut s, "t3", None).unwrap();
    assert_eq!(arm_of(&s, "t3"), None);
}

// spec: sdd-record/implementer-trial/invalid-trial [unit]
#[test]
fn an_invalid_trial_is_refused_and_the_trial_in_force_stays() {
    assert_eq!(alondra_core::options::OptionsFile::parse(TRIAL).unwrap().implementer_trial, Some(trial(40, &["model-a", "model-b"])));
    let cases = [
        (TRIAL.split("\n\n[[implementer_trial.arms]]").take(2).collect::<Vec<_>>().join("\n\n[[implementer_trial.arms]]"), "An implementer trial has at least two arms"),
        (TRIAL.replace("model-b", "model-a"), "Each arm of the implementer trial names a different model"),
        (TRIAL.replace("tasks = 40", "tasks = 0"), "An implementer trial takes at least one task"),
        (TRIAL.replacen("reasoning_effort = \"high\"\n", "", 1), "Each arm of the implementer trial names its reasoning effort"),
    ];
    for (text, message) in &cases {
        assert_eq!(alondra_core::options::OptionsFile::parse(text).unwrap_err(), *message, "{text}");
    }
    let mut s = trial_world(6);
    let kept = s.implementer_trial.clone();
    for wrong in [trial(40, &["model-a"]), trial(40, &["model-a", "model-a"]), trial(0, &["model-a", "model-b"]), ImplementerTrial { tasks: 40, arms: vec![arm("model-a"), TrialArm { reasoning_effort: String::new(), ..arm("model-b") }] }] {
        let refused = exec(&mut s, Actor::System, Command::RecordImplementerTrial { trial: Some(wrong) }).unwrap_err();
        assert_eq!(refused.code, "invalid_input");
    }
    assert_eq!(s.implementer_trial, kept);
    assert_eq!(taken(&s), 6);
}

// spec: sdd-record/implementer-trial/no-trial [unit]
#[test]
fn without_a_trial_in_the_options_no_task_takes_an_arm() {
    let mut s = world();
    approved_task(&mut s, "t", FULL);
    assert_eq!(due(&s, "t"), None);
    hand_over(&mut s, "t", None).unwrap();
    assert_eq!((arm_of(&s, "t"), s.implementer_trial.clone()), (None, None));
}
